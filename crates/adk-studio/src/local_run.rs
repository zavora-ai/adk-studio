//! Local generated-target host and secret-safe runtime binding resolution.

use crate::store::{StoredExecutionSnapshot, WorkspaceScope};
use adk_studio_core::{
    BindingKind, ConcurrentTurnPolicy, ResolvedBindingRequirement, ResolvedEntrypointManifest,
    Sha256Digest, StartTargetSession, TargetCommand, TargetCommandKind, TargetEvent,
    TargetEventKind, TargetInput, TargetSteer, TargetSteerStatus, TargetToolApproval,
    TargetToolApprovalStatus, normalized_json,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, Command},
    sync::{Mutex, Notify, RwLock},
};
use uuid::Uuid;

/// Host-specific resolver. Standalone Studio reads local environment
/// references; Enterprise supplies a workspace-scoped vault implementation.
#[async_trait::async_trait]
pub trait RuntimeBindingResolver: Send + Sync {
    async fn resolve(
        &self,
        workspace: WorkspaceScope,
        user_id: &str,
        manifest: &ResolvedEntrypointManifest,
    ) -> Result<LocalRuntimeBindings, LocalRunError>;

    /// Resolve bindings for a platform Preview environment. The default keeps
    /// standalone Studio compatible; Enterprise overrides this to scope vault
    /// access to the selected environment and session purpose.
    async fn resolve_for_preview(
        &self,
        workspace: WorkspaceScope,
        user_id: &str,
        manifest: &ResolvedEntrypointManifest,
        _environment_id: Option<Uuid>,
        _required_scope: &str,
    ) -> Result<LocalRuntimeBindings, LocalRunError> {
        self.resolve(workspace, user_id, manifest).await
    }

    /// Resolve only durable, secret-free references for deployment validation.
    /// No credential value is decrypted or injected by this operation.
    async fn describe_for_deployment(
        &self,
        workspace: WorkspaceScope,
        user_id: &str,
        manifest: &ResolvedEntrypointManifest,
        _environment_id: Uuid,
    ) -> Result<RuntimeBindingSet, LocalRunError> {
        Ok(self
            .resolve(workspace, user_id, manifest)
            .await?
            .binding_set)
    }
}

/// Durable, workspace-scoped evidence adapter for run identity and ordered
/// protocol events. The standalone host uses the no-op adapter and retains its
/// active process state in memory; Enterprise supplies PostgreSQL storage.
#[async_trait::async_trait]
pub trait RunEvidenceStore: Send + Sync {
    /// Whether reads should use this adapter as the authoritative event log.
    fn durable(&self) -> bool {
        false
    }

    async fn create_run(&self, record: &LocalRunRecord) -> Result<(), LocalRunError>;
    async fn update_run(&self, record: &LocalRunRecord) -> Result<(), LocalRunError>;
    async fn append_event(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
        event: &TargetEvent,
    ) -> Result<(), LocalRunError>;
    async fn load_run(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
    ) -> Result<Option<LocalRunRecord>, LocalRunError>;
    async fn load_events(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
        after: u64,
    ) -> Result<Vec<TargetEvent>, LocalRunError>;

    /// Keep a message the person sent. Stores that keep no transcript ignore it.
    async fn append_input(
        &self,
        _workspace: WorkspaceScope,
        _run_id: Uuid,
        _input: &RunInput,
    ) -> Result<(), LocalRunError> {
        Ok(())
    }

    async fn load_inputs(
        &self,
        _workspace: WorkspaceScope,
        _run_id: Uuid,
    ) -> Result<Vec<RunInput>, LocalRunError> {
        Ok(Vec::new())
    }

    /// Every run this store keeps for the workspace, in no particular order.
    async fn list_runs(&self, _workspace: WorkspaceScope) -> Result<Vec<StoredRun>, LocalRunError> {
        Ok(Vec::new())
    }

    /// Forget a run. Clearing a finished run from the list removes its history too.
    async fn delete_run(&self, _workspace: WorkspaceScope, _run_id: Uuid) -> Result<(), LocalRunError> {
        Ok(())
    }
}

/// A message the person sent to a run. The target's event log holds what the
/// agent did; this holds what it was told, so a transcript read back later
/// (after a reload, or a restart) has both sides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunInput {
    pub id: Uuid,
    pub text: String,
    /// Sequence of the newest event when the message was sent: it goes after that.
    pub after_sequence: u64,
    pub sent_at: String,
}

/// A run as its evidence store kept it, for listing runs the host no longer holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRun {
    pub record: LocalRunRecord,
    pub last_sequence: u64,
}

/// `stop_reason` of a run that was live when the host stopped.
pub const STOP_REASON_HOST_STOPPED: &str = "host_stopped";

/// A stored run the host no longer holds cannot still be running: its worker
/// went with the host. Say so instead of showing it as live forever.
fn as_found_after_host_stopped(mut record: LocalRunRecord) -> LocalRunRecord {
    if !matches!(
        record.status,
        LocalRunStatus::Stopped | LocalRunStatus::Failed | LocalRunStatus::Cancelled
    ) {
        record.status = LocalRunStatus::Stopped;
        if record.stop_reason.is_none() {
            record.stop_reason = Some(STOP_REASON_HOST_STOPPED.into());
        }
    }
    record
}

struct TransientRunEvidenceStore;

#[async_trait::async_trait]
impl RunEvidenceStore for TransientRunEvidenceStore {
    async fn create_run(&self, _record: &LocalRunRecord) -> Result<(), LocalRunError> {
        Ok(())
    }

    async fn update_run(&self, _record: &LocalRunRecord) -> Result<(), LocalRunError> {
        Ok(())
    }

    async fn append_event(
        &self,
        _workspace: WorkspaceScope,
        _run_id: Uuid,
        _event: &TargetEvent,
    ) -> Result<(), LocalRunError> {
        Ok(())
    }

    async fn load_run(
        &self,
        _workspace: WorkspaceScope,
        _run_id: Uuid,
    ) -> Result<Option<LocalRunRecord>, LocalRunError> {
        Ok(None)
    }

    async fn load_events(
        &self,
        _workspace: WorkspaceScope,
        _run_id: Uuid,
        _after: u64,
    ) -> Result<Vec<TargetEvent>, LocalRunError> {
        Ok(Vec::new())
    }
}

/// Standalone binding resolver using the conventional provider environment.
pub struct LocalEnvironmentBindingResolver;

#[async_trait::async_trait]
impl RuntimeBindingResolver for LocalEnvironmentBindingResolver {
    async fn resolve(
        &self,
        workspace: WorkspaceScope,
        _user_id: &str,
        manifest: &ResolvedEntrypointManifest,
    ) -> Result<LocalRuntimeBindings, LocalRunError> {
        LocalRuntimeBindings::resolve_environment(workspace, manifest)
    }

    /// A Preview, or the health gate of a deployment to this machine, gets
    /// this machine's keys as handles that serve that one session, the shape
    /// the platform's vault issues. The check that a preview uses nothing
    /// broader then holds here as it does there.
    async fn resolve_for_preview(
        &self,
        workspace: WorkspaceScope,
        _user_id: &str,
        manifest: &ResolvedEntrypointManifest,
        _environment_id: Option<Uuid>,
        required_scope: &str,
    ) -> Result<LocalRuntimeBindings, LocalRunError> {
        LocalRuntimeBindings::resolve_environment_for_scope(
            workspace,
            manifest,
            required_scope,
            |variable| std::env::var(variable).ok(),
        )
    }
}

/// How long a handle to one of this machine's keys can start the session it
/// was issued for. It is checked when the session starts.
const LOCAL_HANDLE_LIFETIME_MINUTES: i64 = 10;

/// Lifecycle of one local generated-target process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalRunStatus {
    Starting,
    Ready,
    Running,
    Completed,
    Cancelled,
    Failed,
    Stopped,
}

/// Secret-free record pinned to every local session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalRunRecord {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub project_id: Uuid,
    pub project_revision: u64,
    pub snapshot_id: Uuid,
    pub snapshot_checksum: Sha256Digest,
    pub target: adk_studio_core::SnapshotTarget,
    pub build_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_artifact_checksum: Option<Sha256Digest>,
    pub entrypoint_id: Uuid,
    pub entrypoint_manifest_checksum: Sha256Digest,
    pub binding_fingerprint: Sha256Digest,
    pub effective_policy_fingerprint: Sha256Digest,
    pub isolation: String,
    pub app_name: String,
    pub user_id: String,
    pub status: LocalRunStatus,
    pub created_at: String,
    /// Tokens every model call of this run has reported so far.
    #[serde(default)]
    pub tokens_used: u64,
    /// The run's token ceiling. The host stops the run once `tokens_used`
    /// reaches it; `None` is a run with no ceiling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u64>,
    /// Why the host ended the run by itself, when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
}

/// `stop_reason` of a run the host stopped at its token ceiling.
pub const STOP_REASON_TOKEN_BUDGET: &str = "token_budget_exceeded";

/// One row of the runs list: enough to say what a run is and what it is
/// doing without replaying its events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalRunSummary {
    pub id: Uuid,
    pub project_id: Uuid,
    pub project_name: String,
    pub entrypoint_id: Uuid,
    pub entrypoint_name: String,
    pub target: adk_studio_core::SnapshotTarget,
    pub status: LocalRunStatus,
    pub started_at: String,
    /// Sequence of the newest session event, for resuming an event stream.
    pub last_sequence: u64,
    /// An interrupt was raised and nobody has answered it yet.
    pub pending_interrupt: bool,
    /// Tool calls the run is holding until a person allows or denies them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held_tool_calls: Vec<HeldToolCall>,
    pub tokens_used: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    /// Steps the current turn has started, counting a repeated step again.
    pub steps_started: u32,
    /// Agents and workflow nodes the snapshot can run: the length of one pass.
    pub steps_total: u32,
    /// The step that is running, by the name the target reports it under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_step: Option<String>,
}

/// A tool call waiting for a person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldToolCall {
    pub call_id: String,
    pub name: String,
    /// What the tool would be called with.
    pub arguments: serde_json::Value,
    /// The agent that made the call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
}

/// What became of a decision on a held tool call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDecisionReceipt {
    pub run_id: Uuid,
    pub call_id: String,
    /// `allowed` or `denied`.
    pub status: TargetToolApprovalStatus,
}

/// What became of a message sent to a running turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalSteerReceipt {
    pub run_id: Uuid,
    /// Always `accepted`: every other answer is an error.
    pub status: TargetSteerStatus,
    pub steer_id: String,
}

/// Live facts about a run, kept as its events arrive.
#[derive(Debug, Clone, Default)]
struct RunProgress {
    last_sequence: u64,
    pending_interrupt: bool,
    held_tool_calls: Vec<HeldToolCall>,
    steps_started: u32,
    current_step: Option<String>,
    /// The target reported usage per model call in this turn, so the turn's
    /// closing total would count the same tokens twice.
    usage_reported: bool,
    budget_tripped: bool,
}

impl RunProgress {
    /// Fold one event in and return the tokens it adds to the run.
    fn observe(&mut self, event: &TargetEvent) -> u64 {
        if event.session_id.is_some() {
            self.last_sequence = event.sequence;
        }
        match &event.event {
            TargetEventKind::Interrupt { .. } => {
                self.pending_interrupt = true;
                self.current_step = None;
                0
            }
            TargetEventKind::Resumed { .. } => {
                self.pending_interrupt = false;
                self.steps_started = 0;
                0
            }
            TargetEventKind::ToolApproval(approval) => {
                match approval.status {
                    TargetToolApprovalStatus::Requested => {
                        self.held_tool_calls.push(HeldToolCall {
                            call_id: approval.call_id.clone(),
                            name: approval.name.clone().unwrap_or_default(),
                            arguments: approval
                                .arguments
                                .clone()
                                .unwrap_or(serde_json::Value::Null),
                            node: approval.node.clone(),
                        });
                    }
                    TargetToolApprovalStatus::Unknown => {}
                    _ => self
                        .held_tool_calls
                        .retain(|held| held.call_id != approval.call_id),
                }
                0
            }
            TargetEventKind::Completed
            | TargetEventKind::Cancelled { .. }
            | TargetEventKind::Failure { .. } => {
                // A turn that is over holds nothing, whatever it was waiting for.
                self.held_tool_calls.clear();
                self.pending_interrupt = false;
                self.current_step = None;
                self.usage_reported = false;
                0
            }
            TargetEventKind::Trace { value } => self.observe_trace(value),
            _ => 0,
        }
    }

    fn observe_trace(&mut self, value: &serde_json::Value) -> u64 {
        let text = |key: &str| value.get(key).and_then(serde_json::Value::as_str);
        match (text("type"), text("phase")) {
            (Some("node_start"), _) => {
                self.steps_started += 1;
                self.current_step = text("node").map(str::to_owned);
                0
            }
            (_, Some("input_received")) => {
                self.steps_started = 0;
                0
            }
            (_, Some("interrupt_response")) => {
                self.pending_interrupt = false;
                0
            }
            (_, Some("usage")) => {
                self.usage_reported = true;
                value
                    .get("total_tokens")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0)
            }
            (_, Some("turn_completed")) => {
                let counted = std::mem::take(&mut self.usage_reported);
                if counted {
                    0
                } else {
                    value.get("usage").map_or(0, usage_total)
                }
            }
            _ => 0,
        }
    }
}

/// Total tokens in a usage object, whichever of the two shapes it has.
fn usage_total(usage: &serde_json::Value) -> u64 {
    let number = |key: &str| usage.get(key).and_then(serde_json::Value::as_u64);
    number("total_tokens").unwrap_or_else(|| {
        number("input_tokens").unwrap_or(0) + number("output_tokens").unwrap_or(0)
    })
}

/// The agents and workflow nodes a snapshot can run for one entrypoint: how
/// many steps one pass through it takes.
fn snapshot_step_count(snapshot: &StoredExecutionSnapshot) -> u32 {
    let source = &snapshot.content.source;
    let nodes: usize = source
        .workflows
        .values()
        .map(|workflow| match &workflow.spec {
            adk_studio_core::WorkflowSpec::Declarative(graph) => graph.nodes.len(),
            adk_studio_core::WorkflowSpec::Functional(functional) => functional.tasks.len(),
        })
        .sum();
    u32::try_from(source.agents.len() + nodes)
        .unwrap_or(u32::MAX)
        .max(1)
}

/// Cardinality of a stable runtime binding slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeBindingCardinality {
    ExactlyOne,
}

/// One immutable slot derived from a reachable manifest requirement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeBindingSlot {
    pub kind: BindingKind,
    pub key: String,
    pub cardinality: RuntimeBindingCardinality,
    pub requirement_fingerprint: Sha256Digest,
}

/// Secret-free identity of the adapter supplying a runtime binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuntimeBindingSource {
    GeneratedTarget,
    Environment {
        variable: String,
    },
    WorkspaceVault {
        workspace_id: Uuid,
        credential_id: Uuid,
        key_version: i32,
        variable: String,
    },
    ScopedHandle {
        workspace_id: Uuid,
        handle_id: String,
        expires_at: String,
        variable: String,
        #[serde(default)]
        scopes: std::collections::BTreeSet<String>,
    },
    ServiceAdapter {
        adapter: String,
        reference: String,
    },
    Fixture {
        name: String,
    },
}

/// One non-secret resolved binding source included in the binding fingerprint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeBindingDescriptor {
    pub kind: BindingKind,
    pub key: String,
    pub requirement_fingerprint: Sha256Digest,
    pub source: RuntimeBindingSource,
}

impl RuntimeBindingDescriptor {
    /// Create a descriptor locked to the canonical requirement definition.
    pub fn for_requirement(
        requirement: &ResolvedBindingRequirement,
        source: RuntimeBindingSource,
    ) -> Result<Self, LocalRunError> {
        Ok(Self {
            kind: requirement.kind,
            key: requirement.key.clone(),
            requirement_fingerprint: digest(&requirement.requirement)?,
            source,
        })
    }
}

/// Complete, normalized, secret-free runtime binding resolution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeBindingSet {
    pub workspace_id: Uuid,
    pub slots: Vec<RuntimeBindingSlot>,
    pub bindings: Vec<RuntimeBindingDescriptor>,
    pub fingerprint: Sha256Digest,
}

/// Values injected only into the child process plus their safe descriptors.
pub struct LocalRuntimeBindings {
    pub binding_set: RuntimeBindingSet,
    environment: BTreeMap<String, String>,
}

/// Controls deterministic provider fixtures without changing the snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct DeterministicRunOptions {
    pub model_delay_ms: u64,
    pub fail_model: bool,
    /// Optional deterministic model text for an evaluation case. It is part of
    /// the binding fingerprint and is injected only into the child process.
    pub scripted_reply: Option<String>,
    /// Tool steps the scripted model takes before it replies. Each is a model
    /// call, a tool result and another model call, which is where a steering
    /// message is delivered. Left out of the fingerprint when zero so existing
    /// fixtures keep theirs.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tool_steps: u32,
    /// Tokens each scripted model call reports, so a token ceiling can be
    /// exercised without a provider.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tokens_per_call: u32,
    /// One real tool call the scripted model makes before it replies, so a
    /// tool server can be exercised end to end without a provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call: Option<ScriptedToolCallOption>,
}

/// A tool call for the scripted model to make: a tool's name and its input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptedToolCallOption {
    pub name: String,
    #[serde(default)]
    pub arguments: serde_json::Value,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// Secret-free host choices that affect one Preview runtime fingerprint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewRunContext {
    pub environment_id: Option<Uuid>,
    pub required_scope: String,
    pub policy_material: serde_json::Value,
}

impl LocalRuntimeBindings {
    /// Resolve reachable requirements from local environment variables.
    pub fn resolve_environment(
        workspace: WorkspaceScope,
        manifest: &ResolvedEntrypointManifest,
    ) -> Result<Self, LocalRunError> {
        Self::resolve_environment_with(
            workspace,
            manifest,
            |variable| std::env::var(variable).ok(),
            |variable| RuntimeBindingSource::Environment {
                variable: variable.to_string(),
            },
        )
    }

    /// This machine's keys for one Preview or deployment session: each is a
    /// handle that serves only `scope` and expires shortly after it is issued.
    pub fn resolve_environment_for_scope(
        workspace: WorkspaceScope,
        manifest: &ResolvedEntrypointManifest,
        scope: &str,
        read: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, LocalRunError> {
        let expires_at = (chrono::Utc::now()
            + chrono::Duration::minutes(LOCAL_HANDLE_LIFETIME_MINUTES))
        .to_rfc3339();
        let bindings = Self::resolve_environment_with(workspace, manifest, read, |variable| {
            RuntimeBindingSource::ScopedHandle {
                workspace_id: workspace.id(),
                handle_id: format!("local-environment:{variable}"),
                expires_at: expires_at.clone(),
                variable: variable.to_string(),
                scopes: std::collections::BTreeSet::from([scope.to_string()]),
            }
        })?;
        bindings.validate_preview_scope(scope)?;
        Ok(bindings)
    }

    fn resolve_environment_with(
        workspace: WorkspaceScope,
        manifest: &ResolvedEntrypointManifest,
        read: impl Fn(&str) -> Option<String>,
        credential_source: impl Fn(&str) -> RuntimeBindingSource,
    ) -> Result<Self, LocalRunError> {
        let mut descriptors = Vec::new();
        let mut environment = BTreeMap::new();
        for binding in &manifest.bindings {
            match binding.kind {
                BindingKind::Model => descriptors.push(RuntimeBindingDescriptor::for_requirement(
                    binding,
                    RuntimeBindingSource::GeneratedTarget,
                )?),
                // The generated target starts the tool server itself; the host
                // supplies only the credentials it names.
                BindingKind::Mcp => descriptors.push(RuntimeBindingDescriptor::for_requirement(
                    binding,
                    RuntimeBindingSource::GeneratedTarget,
                )?),
                BindingKind::Credential => {
                    let variable = environment_variable_for_credential(&binding.key);
                    // A credential a tool server names is usually already in
                    // the environment under the name the server reads, such as
                    // `GITHUB_TOKEN` for the slot `github_token`.
                    let conventional = binding.key.to_ascii_uppercase().replace('-', "_");
                    let value = read(&variable)
                        .or_else(|| read(&conventional))
                        .or_else(|| {
                            credential_aliases(&binding.key)
                                .iter()
                                .find_map(|alias| read(alias))
                        })
                        .ok_or_else(|| LocalRunError::MissingBinding {
                            kind: binding.kind,
                            key: binding.key.clone(),
                            expected_source: if variable == conventional {
                                variable.clone()
                            } else {
                                format!("{conventional} (or {variable})")
                            },
                        })?;
                    if value.trim().is_empty() {
                        return Err(LocalRunError::MissingBinding {
                            kind: binding.kind,
                            key: binding.key.clone(),
                            expected_source: variable,
                        });
                    }
                    descriptors.push(RuntimeBindingDescriptor::for_requirement(
                        binding,
                        credential_source(&variable),
                    )?);
                    environment.insert(variable, value);
                }
                other => {
                    return Err(LocalRunError::MissingBinding {
                        kind: other,
                        key: binding.key.clone(),
                        expected_source: format!("local adapter for {other:?}"),
                    });
                }
            }
        }
        environment.extend(endpoint_environment(&manifest.bindings, &read)?);
        Self::from_host(workspace, manifest, descriptors, environment)
    }

    /// Construct a resolved set in a host adapter. Values remain private and
    /// only descriptors are serialized or fingerprinted.
    pub fn from_host(
        workspace: WorkspaceScope,
        manifest: &ResolvedEntrypointManifest,
        descriptors: Vec<RuntimeBindingDescriptor>,
        environment: BTreeMap<String, String>,
    ) -> Result<Self, LocalRunError> {
        let binding_set = RuntimeBindingSet::resolve(workspace, manifest, descriptors)?;
        validate_injected_environment(&binding_set, &environment)?;
        Ok(Self {
            binding_set,
            environment,
        })
    }

    /// Provider-free bindings used only by protocol conformance fixtures.
    pub fn scripted(workspace: WorkspaceScope, manifest: &ResolvedEntrypointManifest) -> Self {
        let descriptors = manifest
            .bindings
            .iter()
            .map(|binding| RuntimeBindingDescriptor {
                kind: binding.kind,
                key: binding.key.clone(),
                requirement_fingerprint: digest(&binding.requirement)
                    .expect("canonical binding requirements are serializable"),
                source: RuntimeBindingSource::Fixture {
                    name: "scripted_protocol".into(),
                },
            })
            .collect();
        Self::from_host(workspace, manifest, descriptors, BTreeMap::new())
            .expect("canonical scripted bindings match the manifest")
    }

    /// Provider-free bindings for a generated target backed by ScriptedLlm.
    pub fn native_scripted(
        workspace: WorkspaceScope,
        manifest: &ResolvedEntrypointManifest,
    ) -> Self {
        Self::native_scripted_with(workspace, manifest, DeterministicRunOptions::default())
    }

    fn native_scripted_with(
        workspace: WorkspaceScope,
        manifest: &ResolvedEntrypointManifest,
        options: DeterministicRunOptions,
    ) -> Self {
        let mut bindings = Self::scripted(workspace, manifest);
        for descriptor in &mut bindings.binding_set.bindings {
            descriptor.source = RuntimeBindingSource::Fixture {
                name: "scripted_llm".into(),
            };
        }
        bindings
            .environment
            .insert("STUDIO_SCRIPTED".into(), "1".into());
        if options.model_delay_ms > 0 {
            bindings.environment.insert(
                "STUDIO_SCRIPTED_DELAY_MS".into(),
                options.model_delay_ms.to_string(),
            );
        }
        if options.fail_model {
            bindings
                .environment
                .insert("STUDIO_SCRIPTED_FAIL".into(), "1".into());
        }
        if let Some(reply) = &options.scripted_reply {
            bindings
                .environment
                .insert("STUDIO_SCRIPTED_REPLY".into(), reply.clone());
        }
        if options.tool_steps > 0 {
            bindings.environment.insert(
                "STUDIO_SCRIPTED_TOOL_STEPS".into(),
                options.tool_steps.to_string(),
            );
        }
        if options.tokens_per_call > 0 {
            bindings.environment.insert(
                "STUDIO_SCRIPTED_TOKENS_PER_CALL".into(),
                options.tokens_per_call.to_string(),
            );
        }
        if let Some(call) = &options.tool_call {
            bindings.environment.insert(
                "STUDIO_SCRIPTED_TOOL_CALL".into(),
                serde_json::to_string(call).expect("a tool call serializes"),
            );
        }
        bindings.binding_set.fingerprint = digest(&(
            bindings.binding_set.workspace_id,
            &bindings.binding_set.slots,
            &bindings.binding_set.bindings,
            options,
        ))
        .expect("canonical deterministic bindings are serializable");
        bindings
    }

    fn fingerprint(&self) -> Result<Sha256Digest, LocalRunError> {
        Ok(self.binding_set.fingerprint.clone())
    }

    fn validate_preview_scope(&self, required_scope: &str) -> Result<(), LocalRunError> {
        for binding in &self.binding_set.bindings {
            if binding.kind != BindingKind::Credential {
                continue;
            }
            match &binding.source {
                RuntimeBindingSource::ScopedHandle { scopes, .. }
                    if scopes.contains(required_scope) => {}
                RuntimeBindingSource::Fixture { .. } => {}
                _ => {
                    return Err(LocalRunError::InvalidBindingSource {
                        key: binding.key.clone(),
                    });
                }
            }
        }
        Ok(())
    }
}

impl RuntimeBindingSet {
    /// Validate and normalize a host resolution against exactly the reachable
    /// requirements of one immutable entrypoint manifest.
    pub fn resolve(
        workspace: WorkspaceScope,
        manifest: &ResolvedEntrypointManifest,
        descriptors: Vec<RuntimeBindingDescriptor>,
    ) -> Result<Self, LocalRunError> {
        let mut slots = manifest
            .bindings
            .iter()
            .map(runtime_binding_slot)
            .collect::<Result<Vec<_>, _>>()?;
        slots.sort_by(|left, right| (&left.kind, &left.key).cmp(&(&right.kind, &right.key)));

        let mut normalized = descriptors;
        normalized.sort_by(|left, right| (&left.kind, &left.key).cmp(&(&right.kind, &right.key)));
        for pair in normalized.windows(2) {
            if pair[0].kind == pair[1].kind && pair[0].key == pair[1].key {
                return Err(LocalRunError::BindingConflict {
                    kind: pair[0].kind,
                    key: pair[0].key.clone(),
                });
            }
        }
        for descriptor in &normalized {
            let Some(slot) = slots
                .iter()
                .find(|slot| slot.kind == descriptor.kind && slot.key == descriptor.key)
            else {
                if let Some(slot) = slots.iter().find(|slot| slot.key == descriptor.key) {
                    return Err(LocalRunError::WrongBindingKind {
                        key: descriptor.key.clone(),
                        expected: slot.kind,
                        actual: descriptor.kind,
                    });
                }
                return Err(LocalRunError::UnexpectedBinding {
                    kind: descriptor.kind,
                    key: descriptor.key.clone(),
                });
            };
            if descriptor.requirement_fingerprint != slot.requirement_fingerprint {
                return Err(LocalRunError::BindingRequirementMismatch {
                    kind: descriptor.kind,
                    key: descriptor.key.clone(),
                });
            }
            validate_binding_source(workspace, descriptor)?;
        }
        for slot in &slots {
            if !normalized
                .iter()
                .any(|binding| binding.kind == slot.kind && binding.key == slot.key)
            {
                return Err(LocalRunError::MissingBinding {
                    kind: slot.kind,
                    key: slot.key.clone(),
                    expected_source: "one matching typed runtime binding".into(),
                });
            }
        }
        let fingerprint = digest(&(workspace.id(), &slots, &normalized))?;
        Ok(Self {
            workspace_id: workspace.id(),
            slots,
            bindings: normalized,
            fingerprint,
        })
    }
}

fn runtime_binding_slot(
    requirement: &ResolvedBindingRequirement,
) -> Result<RuntimeBindingSlot, LocalRunError> {
    Ok(RuntimeBindingSlot {
        kind: requirement.kind,
        key: requirement.key.clone(),
        cardinality: RuntimeBindingCardinality::ExactlyOne,
        requirement_fingerprint: digest(&requirement.requirement)?,
    })
}

fn validate_binding_source(
    workspace: WorkspaceScope,
    descriptor: &RuntimeBindingDescriptor,
) -> Result<(), LocalRunError> {
    let compatible = match descriptor.kind {
        BindingKind::Model => matches!(
            descriptor.source,
            RuntimeBindingSource::GeneratedTarget
                | RuntimeBindingSource::ServiceAdapter { .. }
                | RuntimeBindingSource::Fixture { .. }
        ),
        BindingKind::Credential => matches!(
            descriptor.source,
            RuntimeBindingSource::Environment { .. }
                | RuntimeBindingSource::WorkspaceVault { .. }
                | RuntimeBindingSource::ScopedHandle { .. }
                | RuntimeBindingSource::Fixture { .. }
        ),
        // A tool server is started by the generated target itself, or
        // supplied by a platform adapter.
        BindingKind::Mcp => matches!(
            descriptor.source,
            RuntimeBindingSource::GeneratedTarget
                | RuntimeBindingSource::ServiceAdapter { .. }
                | RuntimeBindingSource::ScopedHandle { .. }
                | RuntimeBindingSource::Fixture { .. }
        ),
        BindingKind::Config => matches!(
            descriptor.source,
            RuntimeBindingSource::Environment { .. }
                | RuntimeBindingSource::ServiceAdapter { .. }
                | RuntimeBindingSource::ScopedHandle { .. }
                | RuntimeBindingSource::Fixture { .. }
        ),
        _ => matches!(
            descriptor.source,
            RuntimeBindingSource::ServiceAdapter { .. }
                | RuntimeBindingSource::ScopedHandle { .. }
                | RuntimeBindingSource::Fixture { .. }
        ),
    };
    if !compatible {
        return Err(LocalRunError::IncompatibleBindingSource {
            kind: descriptor.kind,
            key: descriptor.key.clone(),
        });
    }
    match &descriptor.source {
        RuntimeBindingSource::WorkspaceVault { workspace_id, .. }
        | RuntimeBindingSource::ScopedHandle { workspace_id, .. }
            if *workspace_id != workspace.id() =>
        {
            Err(LocalRunError::BindingWorkspaceMismatch {
                key: descriptor.key.clone(),
            })
        }
        RuntimeBindingSource::ScopedHandle {
            handle_id,
            expires_at,
            variable,
            scopes,
            ..
        } => {
            if handle_id.trim().is_empty() {
                return Err(LocalRunError::InvalidBindingSource {
                    key: descriptor.key.clone(),
                });
            }
            let expiry = chrono::DateTime::parse_from_rfc3339(expires_at)
                .map_err(|_| LocalRunError::InvalidBindingSource {
                    key: descriptor.key.clone(),
                })?
                .with_timezone(&chrono::Utc);
            if expiry <= chrono::Utc::now() {
                return Err(LocalRunError::ExpiredBindingHandle {
                    key: descriptor.key.clone(),
                });
            }
            if scopes.is_empty() || scopes.iter().any(|scope| scope.trim().is_empty()) {
                return Err(LocalRunError::InvalidBindingSource {
                    key: descriptor.key.clone(),
                });
            }
            validate_source_text(&descriptor.key, variable)?;
            Ok(())
        }
        RuntimeBindingSource::Environment { variable } => {
            validate_source_text(&descriptor.key, variable)
        }
        RuntimeBindingSource::ServiceAdapter { adapter, reference } => {
            validate_source_text(&descriptor.key, adapter)?;
            validate_source_text(&descriptor.key, reference)
        }
        RuntimeBindingSource::Fixture { name } => validate_source_text(&descriptor.key, name),
        RuntimeBindingSource::GeneratedTarget | RuntimeBindingSource::WorkspaceVault { .. } => {
            Ok(())
        }
    }
}

fn validate_source_text(key: &str, value: &str) -> Result<(), LocalRunError> {
    if value.trim().is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        return Err(LocalRunError::InvalidBindingSource { key: key.into() });
    }
    Ok(())
}

/// The endpoint variables an entrypoint's models need: for each provider a model
/// uses, its base URL when the person set one (`OPENAI_BASE_URL`,
/// `ANTHROPIC_BASE_URL`), read with `read`. The target reads the same variable
/// the provider's SDKs do. An address is not a secret; it is checked here so a
/// mistyped one fails before a build, in words.
fn endpoint_environment(
    bindings: &[adk_studio_core::ResolvedBindingRequirement],
    read: impl Fn(&str) -> Option<String>,
) -> Result<BTreeMap<String, String>, LocalRunError> {
    let mut environment = BTreeMap::new();
    for binding in bindings {
        if binding.kind != BindingKind::Model {
            continue;
        }
        let provider = binding.requirement["provider"].as_str().unwrap_or_default();
        if let Some(variable) = crate::endpoints::base_url_variable(provider)
            && let Some(url) = crate::endpoints::base_url_from(provider, &read)
                .map_err(LocalRunError::InvalidEndpoint)?
        {
            environment.insert(variable.to_string(), url);
        }
    }
    Ok(environment)
}

fn validate_injected_environment(
    binding_set: &RuntimeBindingSet,
    environment: &BTreeMap<String, String>,
) -> Result<(), LocalRunError> {
    let allowed = binding_set
        .bindings
        .iter()
        .filter_map(|binding| match &binding.source {
            RuntimeBindingSource::Environment { variable }
            | RuntimeBindingSource::WorkspaceVault { variable, .. }
            | RuntimeBindingSource::ScopedHandle { variable, .. } => Some(variable.as_str()),
            _ => None,
        })
        .collect::<std::collections::BTreeSet<_>>();
    for (name, value) in environment {
        // A provider's endpoint is an address, not a credential: it needs no
        // binding of its own, only a model binding for that provider.
        if crate::endpoints::BASE_URL_VARIABLES.contains(&name.as_str()) {
            let serves_a_model = binding_set.bindings.iter().any(|binding| {
                binding.kind == BindingKind::Model
                    && binding.key.split(':').next().and_then(crate::endpoints::base_url_variable)
                        == Some(name.as_str())
            });
            if !serves_a_model {
                return Err(LocalRunError::UnexpectedEnvironmentVariable(name.clone()));
            }
            if value.trim().is_empty() {
                return Err(LocalRunError::InvalidEnvironmentVariable(name.clone()));
            }
            continue;
        }
        if !allowed.contains(name.as_str()) && !name.starts_with("STUDIO_SCRIPTED_") {
            return Err(LocalRunError::UnexpectedEnvironmentVariable(name.clone()));
        }
        if value.trim().is_empty() {
            return Err(LocalRunError::InvalidEnvironmentVariable(name.clone()));
        }
    }
    for name in allowed {
        if !environment.contains_key(name) {
            return Err(LocalRunError::InvalidEnvironmentVariable(name.into()));
        }
    }
    Ok(())
}

/// Failures safe to return to Studio clients.
#[derive(Debug, thiserror::Error)]
pub enum LocalRunError {
    #[error("run_entrypoint_missing: entrypoint `{0}` is not in the snapshot")]
    EntrypointMissing(Uuid),
    #[error("run_binding_missing: {kind:?} binding `{key}` needs {expected_source}")]
    MissingBinding {
        kind: BindingKind,
        key: String,
        expected_source: String,
    },
    #[error("run_binding_conflict: {kind:?} binding `{key}` resolved more than once")]
    BindingConflict { kind: BindingKind, key: String },
    #[error("run_binding_unexpected: {kind:?} binding `{key}` is not reachable")]
    UnexpectedBinding { kind: BindingKind, key: String },
    #[error("run_binding_wrong_kind: binding `{key}` expected {expected:?}, got {actual:?}")]
    WrongBindingKind {
        key: String,
        expected: BindingKind,
        actual: BindingKind,
    },
    #[error("run_binding_requirement_mismatch: {kind:?} binding `{key}` is stale")]
    BindingRequirementMismatch { kind: BindingKind, key: String },
    #[error("run_binding_workspace_mismatch: binding `{key}` belongs to another workspace")]
    BindingWorkspaceMismatch { key: String },
    #[error("run_binding_handle_expired: binding `{key}` handle has expired")]
    ExpiredBindingHandle { key: String },
    #[error("run_binding_source_invalid: binding `{key}` has an invalid source")]
    InvalidBindingSource { key: String },
    #[error("run_binding_source_incompatible: {kind:?} binding `{key}` uses the wrong adapter")]
    IncompatibleBindingSource { kind: BindingKind, key: String },
    #[error("run_binding_environment_unexpected: process variable `{0}` was not declared")]
    UnexpectedEnvironmentVariable(String),
    #[error("run_binding_environment_invalid: process variable `{0}` is missing or empty")]
    InvalidEnvironmentVariable(String),
    /// A provider's base-URL variable is set to something no client can use.
    #[error("run_endpoint_invalid: {0}")]
    InvalidEndpoint(String),
    #[error("run_not_found")]
    NotFound,
    #[error("run_workspace_mismatch")]
    WorkspaceMismatch,
    #[error("run_protocol_timeout: {0}")]
    ProtocolTimeout(&'static str),
    #[error("run_protocol_failed: {0}")]
    Protocol(String),
    #[error("run_input_invalid: {0}")]
    InvalidInput(String),
    #[error("run_concurrent_turn_rejected: this session already has an active turn")]
    ConcurrentTurnRejected,
    /// A steering message needs a turn to steer.
    #[error(
        "run_no_active_turn: no turn is running, so there is nothing to steer. Send it as the next message."
    )]
    NoActiveTurn,
    /// A decision named a tool call the run is not holding.
    #[error(
        "run_no_held_tool_call: the run is not holding tool call `{0}`. It was already decided, it expired, or the turn ended."
    )]
    NoHeldToolCall(String),
    /// The runtime refused the steering message.
    #[error("run_steer_rejected: {0}")]
    SteerRejected(String),
    /// The run reached its token ceiling and was stopped by the host.
    #[error(
        "run_token_budget_exceeded: this run used {used} of its {ceiling} tokens and was \
         stopped. Start a new run to go on."
    )]
    BudgetExceeded { used: u64, ceiling: u64 },
    #[error("run_worker_failed: {0}")]
    Worker(String),
    #[error("run_sandbox_failed: {0}")]
    Sandbox(String),
    #[error(transparent)]
    NativeTarget(#[from] crate::native_target::NativeTargetError),
    #[error("run_serialization_failed: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("run_checksum_failed: {0}")]
    Checksum(#[from] adk_studio_core::ChecksumError),
    /// Names what failed and where. A bare `io::Error` reported only the errno,
    /// which in production meant "Permission denied (os error 13)" with no way
    /// to tell which path was unwritable.
    #[error(
        "run_workspace_unwritable: could not {op} `{path}`: {source}. \
         This deployment has no writable run directory — set STUDIO_RUN_DIR to a \
         writable, exec-permitted path."
    )]
    Workspace {
        op: &'static str,
        path: String,
        source: std::io::Error,
    },
    #[error("run_io_failed: {0}")]
    Io(#[from] std::io::Error),
    /// Tenant code was not started: this host has no OS sandbox and the
    /// deployment did not opt into running it bare. The message is written
    /// for the person reading it in Studio.
    #[error(
        "run_isolation_unavailable: isolated execution is not available on this host \
         ({reason}), so the generated target was not started. Install an OS sandbox \
         (bubblewrap on Linux), or for local development only set \
         STUDIO_ALLOW_UNSANDBOXED_EXECUTION=true."
    )]
    IsolationUnavailable { reason: String },
    /// The executable handed to a run is not the one the build evidence
    /// describes. Nothing is started.
    #[error("run_artifact_mismatch: {0}")]
    ArtifactMismatch(String),
}

/// Whether this host may run tenant code outside an OS-enforced sandbox.
///
/// Everything a run launches is tenant-controlled: a native target is code the
/// tenant authored and compiled, and the interpreted worker runs `adk-managed`
/// agents whose tools can spawn shells. All of it runs as the API's own uid, so
/// without a kernel sandbox it can read the API's files and talk to its
/// network. The only safe answer on a host with no enforcer is to not start it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionIsolationPolicy {
    /// Refuse every launch that cannot be wrapped by an OS enforcer.
    RequireOsSandbox,
    /// Local development: a bare subprocess (`subprocess_only`) is accepted.
    AllowUnsandboxed,
}

impl ExecutionIsolationPolicy {
    /// Read the policy from the process environment.
    pub fn from_environment() -> Self {
        Self::resolve(
            std::env::var("APP_ENV").ok().as_deref(),
            std::env::var("STUDIO_ALLOW_UNSANDBOXED_EXECUTION")
                .ok()
                .as_deref(),
        )
    }

    /// `STUDIO_ALLOW_UNSANDBOXED_EXECUTION=true` opts into bare subprocesses.
    /// `APP_ENV=production` wins over it: production never runs tenant code
    /// bare, whatever else is set.
    pub fn resolve(app_env: Option<&str>, allow_unsandboxed: Option<&str>) -> Self {
        let production =
            app_env.is_some_and(|value| value.trim().eq_ignore_ascii_case("production"));
        let allowed =
            allow_unsandboxed.is_some_and(|value| value.trim().eq_ignore_ascii_case("true"));
        if !production && allowed {
            Self::AllowUnsandboxed
        } else {
            Self::RequireOsSandbox
        }
    }

    /// Decide what happens when no enforcer is available. The returned label
    /// is the run's recorded isolation; an error means nothing may start.
    fn without_enforcer(self, reason: String) -> Result<String, LocalRunError> {
        match self {
            Self::AllowUnsandboxed => Ok("subprocess_only".into()),
            Self::RequireOsSandbox => Err(LocalRunError::IsolationUnavailable { reason }),
        }
    }
}

/// Make the host process opaque to the children it spawns.
///
/// Targets and workers run as the API's uid. On Linux a same-uid process can
/// otherwise open `/proc/<api pid>/environ` and `/proc/<api pid>/mem`, where
/// the database URL and master key live, and can `ptrace` the API. Clearing
/// the dumpable flag makes those files root-owned and refuses same-uid ptrace.
/// It is one call, made once, before any secret is loaded; elsewhere it is a
/// no-op.
pub fn harden_host_process() {
    #[cfg(target_os = "linux")]
    // SAFETY: `prctl(PR_SET_DUMPABLE, 0)` takes integer arguments only and
    // touches no memory owned by this process.
    unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
    }
}

/// Owns local child processes; generated code never executes in the API task.
pub struct LocalRunManager {
    runs: Arc<RwLock<HashMap<Uuid, Arc<RunProcess>>>>,
    worker_executable: Option<PathBuf>,
    binding_resolver: Arc<dyn RuntimeBindingResolver>,
    evidence_store: Arc<dyn RunEvidenceStore>,
    isolation_policy: ExecutionIsolationPolicy,
}

impl Default for LocalRunManager {
    fn default() -> Self {
        Self {
            runs: Arc::new(RwLock::new(HashMap::new())),
            worker_executable: None,
            binding_resolver: Arc::new(LocalEnvironmentBindingResolver),
            evidence_store: Arc::new(TransientRunEvidenceStore),
            isolation_policy: ExecutionIsolationPolicy::from_environment(),
        }
    }
}

impl LocalRunManager {
    /// Validate ordinary Run bindings before spending build resources. Values
    /// stay inside the resolver and only the secret-free set is returned.
    pub async fn validate_run_bindings(
        &self,
        workspace: WorkspaceScope,
        user_id: &str,
        manifest: &ResolvedEntrypointManifest,
    ) -> Result<RuntimeBindingSet, LocalRunError> {
        Ok(self
            .binding_resolver
            .resolve(workspace, user_id, manifest)
            .await?
            .binding_set)
    }

    /// Validate and fingerprint durable deployment bindings without starting a
    /// process or resolving secret values.
    pub async fn deployment_bindings(
        &self,
        workspace: WorkspaceScope,
        user_id: &str,
        manifest: &ResolvedEntrypointManifest,
        environment_id: Uuid,
    ) -> Result<RuntimeBindingSet, LocalRunError> {
        self.binding_resolver
            .describe_for_deployment(workspace, user_id, manifest, environment_id)
            .await
    }

    /// Pin the worker executable, primarily for an embedded host or protocol
    /// conformance test where `current_exe` is not the Studio server binary.
    pub fn with_worker_executable(path: impl Into<PathBuf>) -> Self {
        Self {
            worker_executable: Some(path.into()),
            ..Self::default()
        }
    }

    /// Use a host-provided binding resolver while preserving the same process
    /// and protocol implementation.
    pub fn with_binding_resolver(resolver: Arc<dyn RuntimeBindingResolver>) -> Self {
        Self {
            binding_resolver: resolver,
            ..Self::default()
        }
    }

    /// Use host-provided binding and durable evidence adapters.
    pub fn with_adapters(
        resolver: Arc<dyn RuntimeBindingResolver>,
        evidence_store: Arc<dyn RunEvidenceStore>,
    ) -> Self {
        Self {
            binding_resolver: resolver,
            evidence_store,
            ..Self::default()
        }
    }

    /// Override the environment-derived isolation policy. The host reads the
    /// environment by default; this exists for tests of the policy itself.
    pub fn with_isolation_policy(mut self, policy: ExecutionIsolationPolicy) -> Self {
        self.isolation_policy = policy;
        self
    }

    /// Launch the deterministic protocol-conformance target.
    pub async fn start_scripted(
        &self,
        workspace: WorkspaceScope,
        user_id: impl Into<String>,
        snapshot: &StoredExecutionSnapshot,
        entrypoint_id: Uuid,
    ) -> Result<LocalRunRecord, LocalRunError> {
        let manifest = snapshot
            .content
            .entrypoints
            .get(&entrypoint_id)
            .ok_or(LocalRunError::EntrypointMissing(entrypoint_id))?;
        let bindings = LocalRuntimeBindings::scripted(workspace, manifest);
        self.spawn(LaunchRequest {
            workspace,
            user_id: user_id.into(),
            snapshot,
            manifest,
            bindings,
            build_id: format!("scripted:{}", &snapshot.snapshot_checksum.as_str()[..12]),
            build_artifact_checksum: None,
            policy_material: serde_json::Value::Null,
            launch: Launch::ProtocolFixture,
        })
        .await
    }

    /// Launch a target after resolving all reachable local bindings.
    pub async fn start(
        &self,
        workspace: WorkspaceScope,
        user_id: impl Into<String>,
        snapshot: &StoredExecutionSnapshot,
        entrypoint_id: Uuid,
    ) -> Result<LocalRunRecord, LocalRunError> {
        let manifest = snapshot
            .content
            .entrypoints
            .get(&entrypoint_id)
            .ok_or(LocalRunError::EntrypointMissing(entrypoint_id))?;
        let user_id = user_id.into();
        let bindings = self
            .binding_resolver
            .resolve(workspace, &user_id, manifest)
            .await?;
        let build = crate::native_target::prepare_native_target(snapshot, entrypoint_id).await?;
        self.spawn(LaunchRequest {
            workspace,
            user_id,
            snapshot,
            manifest,
            bindings,
            build_id: build.build_id,
            build_artifact_checksum: None,
            policy_material: serde_json::Value::Null,
            launch: Launch::Native(build.executable),
        })
        .await
    }

    /// Build the exact native target and exercise its real ADK primitives with
    /// deterministic ScriptedLlm responses instead of provider credentials.
    pub async fn start_deterministic(
        &self,
        workspace: WorkspaceScope,
        user_id: impl Into<String>,
        snapshot: &StoredExecutionSnapshot,
        entrypoint_id: Uuid,
    ) -> Result<LocalRunRecord, LocalRunError> {
        self.start_deterministic_with_options(
            workspace,
            user_id,
            snapshot,
            entrypoint_id,
            DeterministicRunOptions::default(),
        )
        .await
    }

    /// Start an exact generated target with deterministic fixture controls.
    pub async fn start_deterministic_with_options(
        &self,
        workspace: WorkspaceScope,
        user_id: impl Into<String>,
        snapshot: &StoredExecutionSnapshot,
        entrypoint_id: Uuid,
        options: DeterministicRunOptions,
    ) -> Result<LocalRunRecord, LocalRunError> {
        let manifest = snapshot
            .content
            .entrypoints
            .get(&entrypoint_id)
            .ok_or(LocalRunError::EntrypointMissing(entrypoint_id))?;
        let build = crate::native_target::prepare_native_target(snapshot, entrypoint_id).await?;
        self.spawn(LaunchRequest {
            workspace,
            user_id: user_id.into(),
            snapshot,
            manifest,
            bindings: LocalRuntimeBindings::native_scripted_with(workspace, manifest, options),
            build_id: format!("{}:scripted", build.build_id),
            build_artifact_checksum: None,
            policy_material: serde_json::Value::Null,
            launch: Launch::Native(build.executable),
        })
        .await
    }

    /// Start the exact snapshot selected by a successful, verified pipeline
    /// build. Managed snapshots execute through the `adk-managed` worker;
    /// native snapshots execute the build's own artifact, checked against its
    /// evidence first. Nothing is compiled here: the API never runs Cargo on
    /// tenant source.
    pub async fn start_preview(
        &self,
        workspace: WorkspaceScope,
        user_id: impl Into<String>,
        snapshot: &StoredExecutionSnapshot,
        build: &crate::pipeline::PipelineBuildRecord,
        native_binary: Option<Vec<u8>>,
        context: PreviewRunContext,
    ) -> Result<LocalRunRecord, LocalRunError> {
        if build.workspace_id != workspace.id()
            || build.snapshot_id != snapshot.id
            || build.snapshot_checksum != snapshot.snapshot_checksum
            || build.status != crate::pipeline::PipelineBuildStatus::Succeeded
        {
            return Err(LocalRunError::InvalidInput(
                "preview requires a successful build for this exact workspace snapshot".into(),
            ));
        }
        let evidence = build.evidence.as_ref().ok_or_else(|| {
            LocalRunError::InvalidInput("successful build has no verification evidence".into())
        })?;
        if !evidence.tests_passed || !evidence.protocol_smoke.passed() {
            return Err(LocalRunError::InvalidInput(
                "build verification or protocol smoke did not pass".into(),
            ));
        }
        let manifest = snapshot
            .content
            .entrypoints
            .get(&build.entrypoint_id)
            .ok_or(LocalRunError::EntrypointMissing(build.entrypoint_id))?;
        let user_id = user_id.into();
        let bindings = self
            .binding_resolver
            .resolve_for_preview(
                workspace,
                &user_id,
                manifest,
                context.environment_id,
                &context.required_scope,
            )
            .await?;
        bindings.validate_preview_scope(&context.required_scope)?;
        let launch = verified_launch(snapshot.target, evidence, native_binary)?;
        self.spawn(LaunchRequest {
            workspace,
            user_id,
            snapshot,
            manifest,
            bindings,
            build_id: build.id.to_string(),
            build_artifact_checksum: Some(evidence.output.checksum_sha256.clone()),
            policy_material: context.policy_material,
            launch,
        })
        .await
    }

    /// Start a verified pipeline artifact for an ordinary Studio Run. Unlike
    /// Preview this uses local/host bindings and has no environment scope, but
    /// it preserves the pipeline build and artifact identities in the session.
    pub async fn start_pipeline_build(
        &self,
        workspace: WorkspaceScope,
        user_id: impl Into<String>,
        snapshot: &StoredExecutionSnapshot,
        build: &crate::pipeline::PipelineBuildRecord,
        deterministic: bool,
        native_binary: Option<Vec<u8>>,
    ) -> Result<LocalRunRecord, LocalRunError> {
        self.start_pipeline_build_with_options(
            workspace,
            user_id,
            snapshot,
            build,
            deterministic.then(DeterministicRunOptions::default),
            native_binary,
        )
        .await
    }

    /// [`Self::start_pipeline_build`] with the deterministic fixture's
    /// controls. `None` is a live run on the host's bindings.
    pub async fn start_pipeline_build_with_options(
        &self,
        workspace: WorkspaceScope,
        user_id: impl Into<String>,
        snapshot: &StoredExecutionSnapshot,
        build: &crate::pipeline::PipelineBuildRecord,
        deterministic: Option<DeterministicRunOptions>,
        native_binary: Option<Vec<u8>>,
    ) -> Result<LocalRunRecord, LocalRunError> {
        if build.workspace_id != workspace.id()
            || build.snapshot_id != snapshot.id
            || build.snapshot_checksum != snapshot.snapshot_checksum
            || build.status != crate::pipeline::PipelineBuildStatus::Succeeded
        {
            return Err(LocalRunError::InvalidInput(
                "run requires a successful build for this exact workspace snapshot".into(),
            ));
        }
        let evidence = build.evidence.as_ref().ok_or_else(|| {
            LocalRunError::InvalidInput("successful build has no verification evidence".into())
        })?;
        if !evidence.tests_passed || !evidence.protocol_smoke.passed() {
            return Err(LocalRunError::InvalidInput(
                "build verification or protocol smoke did not pass".into(),
            ));
        }
        let manifest = snapshot
            .content
            .entrypoints
            .get(&build.entrypoint_id)
            .ok_or(LocalRunError::EntrypointMissing(build.entrypoint_id))?;
        let user_id = user_id.into();
        let bindings = if let Some(options) = deterministic {
            LocalRuntimeBindings::native_scripted_with(workspace, manifest, options)
        } else {
            self.binding_resolver
                .resolve(workspace, &user_id, manifest)
                .await?
        };
        let launch = verified_launch(snapshot.target, evidence, native_binary)?;
        self.spawn(LaunchRequest {
            workspace,
            user_id,
            snapshot,
            manifest,
            bindings,
            build_id: build.id.to_string(),
            build_artifact_checksum: Some(evidence.output.checksum_sha256.clone()),
            policy_material: serde_json::Value::Null,
            launch,
        })
        .await
    }

    async fn spawn(&self, request: LaunchRequest<'_>) -> Result<LocalRunRecord, LocalRunError> {
        let LaunchRequest {
            workspace,
            user_id,
            snapshot,
            manifest,
            bindings,
            build_id,
            build_artifact_checksum,
            policy_material,
            launch,
        } = request;
        let run_id = Uuid::now_v7();
        let snapshot_path = write_snapshot_artifact(workspace, snapshot).await?;
        let policy = self.isolation_policy;
        // An agent with an MCP tool server starts that server as a child
        // process, which needs more of the machine than the agent alone.
        let tool_servers = manifest
            .bindings
            .iter()
            .any(|binding| binding.kind == BindingKind::Mcp);
        let mut generated_executable = None;
        let (mut command, isolation) = match launch {
            Launch::ProtocolFixture => {
                let executable = self
                    .worker_executable
                    .clone()
                    .map(Ok)
                    .unwrap_or_else(worker_executable)?;
                sandboxed_command(
                    &executable,
                    &[
                        "--target-worker".into(),
                        snapshot_path.clone().into_os_string(),
                    ],
                    &snapshot_path,
                    false,
                    false,
                    policy,
                )?
            }
            Launch::Managed => {
                let executable = self
                    .worker_executable
                    .clone()
                    .map(Ok)
                    .unwrap_or_else(worker_executable)?;
                sandboxed_command(
                    &executable,
                    &[
                        "--target-worker".into(),
                        snapshot_path.clone().into_os_string(),
                    ],
                    &snapshot_path,
                    true,
                    false,
                    policy,
                )?
            }
            Launch::Native(executable) => {
                sandboxed_command(&executable, &[], &snapshot_path, true, tool_servers, policy)?
            }
            Launch::NativeBytes(bytes) => {
                // The build ran on the builder task; the binary comes back as
                // bytes and has to land somewhere executable before it can run.
                let root = run_root(workspace);
                ensure_run_dir(&root).await?;
                let executable = root.join(format!(
                    "adk-studio-run-target-{run_id}{}",
                    std::env::consts::EXE_SUFFIX
                ));
                tokio::fs::write(&executable, bytes)
                    .await
                    .map_err(wrote("write the run target to", &executable))?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    tokio::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))
                        .await
                        .map_err(wrote("make the run target executable at", &executable))?;
                }
                let command = sandboxed_command(
                    &executable,
                    &[],
                    &snapshot_path,
                    true,
                    tool_servers,
                    policy,
                )?;
                generated_executable = Some(executable);
                command
            }
        };
        command
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        apply_resource_limits(&mut command)?;
        // A deliberately small allowlist: inherit ordinary process context but
        // inject only resolved credential variables as explicit bindings.
        for (name, value) in &bindings.environment {
            command.env(name, value);
        }
        if tool_servers {
            // What a program needs to be found and to start: where programs
            // are, and where it may keep its files. No secret is among these.
            for name in TOOL_SERVER_ENVIRONMENT {
                if let Some(value) = std::env::var_os(name) {
                    command.env(name, value);
                }
            }
        }
        // Everything the record needs is known before the child exists, so
        // nothing between `spawn` and arming the guard below can fail and
        // leave a process with nobody responsible for it.
        let binding_fingerprint = bindings.fingerprint()?;
        let effective_policy_fingerprint =
            digest(&(manifest.invocation.clone(), &isolation, policy_material))?;
        let record = LocalRunRecord {
            id: run_id,
            workspace_id: workspace.id(),
            project_id: snapshot.project_id,
            project_revision: snapshot.project_revision,
            snapshot_id: snapshot.id,
            snapshot_checksum: snapshot.snapshot_checksum.clone(),
            target: snapshot.target,
            build_id,
            build_artifact_checksum,
            entrypoint_id: manifest.entrypoint_id,
            entrypoint_manifest_checksum: manifest.manifest_checksum.clone(),
            binding_fingerprint: binding_fingerprint.clone(),
            effective_policy_fingerprint: effective_policy_fingerprint.clone(),
            isolation,
            app_name: snapshot.content.source.name.clone(),
            user_id,
            status: LocalRunStatus::Starting,
            created_at: chrono::Utc::now().to_rfc3339(),
            tokens_used: 0,
            max_tokens: None,
            stop_reason: None,
        };
        let mut child = command.spawn()?;
        let pid = child.id();
        let (stdin, stdout) = match (child.stdin.take(), child.stdout.take()) {
            (Some(stdin), Some(stdout)) => (stdin, stdout),
            _ => {
                terminate_process_group(pid);
                return Err(LocalRunError::Worker("worker stdio was not piped".into()));
            }
        };
        let process = Arc::new(RunProcess {
            record: RwLock::new(record),
            stdin: Mutex::new(stdin),
            child: Mutex::new(child),
            pid,
            events: RwLock::new(Vec::new()),
            inputs: RwLock::new(Vec::new()),
            hidden: std::sync::atomic::AtomicBool::new(false),
            notify: Notify::new(),
            snapshot_path,
            generated_executable,
            turn_timeout: std::time::Duration::from_millis(
                manifest.invocation.turn_timeout.millis.max(1),
            ),
            concurrency: manifest.session.concurrency,
            turn_gate: Mutex::new(()),
            evidence_store: self.evidence_store.clone(),
            entrypoint_name: snapshot
                .content
                .source
                .entrypoints
                .get(&manifest.entrypoint_id)
                .map(|entrypoint| entrypoint.name.clone())
                .unwrap_or_else(|| manifest.key.to_string()),
            steps_total: snapshot_step_count(snapshot),
            progress: std::sync::Mutex::new(RunProgress::default()),
        });
        // Armed until the target is Ready. An error, a protocol timeout, or a
        // caller that stops polling this future all end the same way: the
        // process group is dead, the run is out of the table and marked
        // failed, and its files are deleted.
        let guard = LaunchGuard::arm(process.clone(), self.runs.clone());
        let initial_record = process.record.read().await.clone();
        self.evidence_store.create_run(&initial_record).await?;
        self.runs.write().await.insert(run_id, process.clone());
        read_worker_output(process.clone(), stdout);

        process
            .send(TargetCommand::new(TargetCommandKind::Handshake {
                host: "adk-studio-next".into(),
            }))
            .await?;
        process
            .wait_for("handshake", |event| {
                matches!(event.event, TargetEventKind::Handshake(_))
            })
            .await?;
        process
            .send(TargetCommand::new(TargetCommandKind::DescribeEntrypoints))
            .await?;
        process
            .wait_for("entrypoint discovery", |event| {
                matches!(event.event, TargetEventKind::Entrypoints { .. })
            })
            .await?;
        let identity = StartTargetSession {
            session_id: run_id,
            app_name: snapshot.content.source.name.clone(),
            user_id: process.record.read().await.user_id.clone(),
            entrypoint_id: manifest.entrypoint_id,
            snapshot_id: snapshot.id,
            snapshot_checksum: snapshot.snapshot_checksum.clone(),
            build_id: process.record.read().await.build_id.clone(),
            entrypoint_manifest_checksum: manifest.manifest_checksum.clone(),
            binding_fingerprint,
            effective_policy_fingerprint,
        };
        process
            .send(TargetCommand::new(TargetCommandKind::StartSession(
                identity,
            )))
            .await?;
        process
            .wait_for("session start", |event| {
                matches!(event.event, TargetEventKind::SessionStarted { .. })
            })
            .await?;
        process.set_status(LocalRunStatus::Ready).await?;
        guard.disarm();
        Ok(process.record.read().await.clone())
    }

    /// Send a text turn to the target and return once it terminates the turn.
    pub async fn input(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
        text: String,
    ) -> Result<LocalRunRecord, LocalRunError> {
        self.input_with(workspace, run_id, text, None, None).await
    }

    /// A turn that also carries a call the person asked for through a form
    /// the agent drew (see `drawn`). `text` is what the transcript shows.
    pub async fn input_with(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
        text: String,
        requested_call: Option<serde_json::Value>,
        shown: Option<String>,
    ) -> Result<LocalRunRecord, LocalRunError> {
        let process = self.get(workspace, run_id).await?;
        process.refuse_if_budget_spent().await?;
        let _turn = match process.concurrency {
            ConcurrentTurnPolicy::Reject => process
                .turn_gate
                .try_lock()
                .map_err(|_| LocalRunError::ConcurrentTurnRejected)?,
            ConcurrentTurnPolicy::Queue => process.turn_gate.lock().await,
            ConcurrentTurnPolicy::CancelPrevious => match process.turn_gate.try_lock() {
                Ok(turn) => turn,
                Err(_) => {
                    process
                        .send(TargetCommand::new(TargetCommandKind::Cancel {
                            session_id: run_id,
                            reason: Some("superseded by a newer turn".into()),
                        }))
                        .await?;
                    process.turn_gate.lock().await
                }
            },
        };
        process.set_status(LocalRunStatus::Running).await?;
        // A new turn counts its steps from one.
        {
            let mut progress = process
                .progress
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            progress.steps_started = 0;
            progress.current_step = None;
        }
        let start_sequence = process
            .events
            .read()
            .await
            .last()
            .map_or(0, |event| event.sequence);
        let sent = RunInput {
            id: Uuid::now_v7(),
            // What the transcript shows: a sent form reads as what was sent.
            text: shown.clone().unwrap_or_else(|| text.clone()),
            after_sequence: start_sequence,
            sent_at: chrono::Utc::now().to_rfc3339(),
        };
        process.inputs.write().await.push(sent.clone());
        // History is a record, not a gate: a turn is not refused because the
        // disk is full.
        let _ = process
            .evidence_store
            .append_input(workspace, run_id, &sent)
            .await;
        process
            .send(TargetCommand::new(TargetCommandKind::Input(TargetInput {
                session_id: run_id,
                turn_id: Uuid::now_v7(),
                content: serde_json::json!({"text": text}),
                requested_call: requested_call.clone(),
            })))
            .await?;
        let completion = loop {
            let waited = process
                .wait_for_timeout("turn completion", process.turn_timeout, |event| {
                    event.sequence > start_sequence
                        && matches!(
                            event.event,
                            TargetEventKind::Completed
                                | TargetEventKind::Failure { .. }
                                | TargetEventKind::Cancelled { .. }
                                | TargetEventKind::Interrupt { .. }
                        )
                })
                .await;
            // The turn timeout is for the agent's work. Time spent waiting for
            // a person to allow a tool call is not the agent being slow, so a
            // turn that is holding a call gets its time again once it is not.
            if matches!(waited, Err(LocalRunError::ProtocolTimeout(_))) && process.holding() {
                process.wait_until_not_holding().await;
                continue;
            }
            break waited;
        };
        if let Err(error @ LocalRunError::ProtocolTimeout(_)) = completion {
            process
                .send(TargetCommand::new(TargetCommandKind::Cancel {
                    session_id: run_id,
                    reason: Some("turn timeout".into()),
                }))
                .await?;
            let _ = process
                .wait_for_timeout(
                    "timeout cancellation",
                    std::time::Duration::from_secs(2),
                    |event| matches!(event.event, TargetEventKind::Cancelled { .. }),
                )
                .await;
            process.set_status(LocalRunStatus::Failed).await?;
            return Err(error);
        }
        completion?;
        let status = process.turn_outcome(start_sequence).await;
        process.set_status(status).await?;
        Ok(process.record.read().await.clone())
    }

    /// Send a message to the turn that is running now. The target queues it
    /// for the turn's next safe point; it is never started as a turn of its
    /// own, and a run with no turn in flight refuses it.
    /// Give a run the earlier turns of a conversation it continues, before
    /// its first message. Returns how many the target took.
    pub async fn remember(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
        turns: Vec<adk_studio_core::RememberedTurn>,
    ) -> Result<u64, LocalRunError> {
        let process = self.get(workspace, run_id).await?;
        let command = TargetCommand::new(TargetCommandKind::Remember { session_id: run_id, turns });
        let request_id = command.request_id;
        process.send(command).await?;
        process
            .wait_for("remembered turns", |event| event.request_id == Some(request_id))
            .await?;
        let count = process
            .events
            .read()
            .await
            .iter()
            .rev()
            .find(|event| event.request_id == Some(request_id))
            .and_then(|event| match &event.event {
                TargetEventKind::Trace { value } => value["count"].as_u64(),
                _ => None,
            })
            .unwrap_or(0);
        Ok(count)
    }

    pub async fn steer(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
        text: String,
    ) -> Result<LocalSteerReceipt, LocalRunError> {
        let process = self.get(workspace, run_id).await?;
        let text = text.trim().to_string();
        if text.is_empty() {
            return Err(LocalRunError::InvalidInput(
                "say what the running turn should take into account".into(),
            ));
        }
        // The target is the authority on whether a turn is in flight, but a
        // worker that has exited cannot be asked.
        {
            let record = process.record.read().await;
            if record.stop_reason.is_some()
                || matches!(
                    record.status,
                    LocalRunStatus::Stopped | LocalRunStatus::Failed
                )
            {
                return Err(LocalRunError::NoActiveTurn);
            }
        }
        let command = TargetCommand::new(TargetCommandKind::Steer {
            session_id: run_id,
            text,
        });
        let request_id = command.request_id;
        // A worker whose stdin is closed has exited: no turn is running there.
        process
            .send(command)
            .await
            .map_err(|_| LocalRunError::NoActiveTurn)?;
        process
            .wait_for("steer", |event| event.request_id == Some(request_id))
            .await?;
        let answer = process
            .events
            .read()
            .await
            .iter()
            .rev()
            .find(|event| event.request_id == Some(request_id))
            .map(|event| event.event.clone());
        match answer {
            Some(TargetEventKind::Steer(TargetSteer {
                status: TargetSteerStatus::Accepted,
                steer_id: Some(steer_id),
                ..
            })) => Ok(LocalSteerReceipt {
                run_id,
                status: TargetSteerStatus::Accepted,
                steer_id,
            }),
            Some(TargetEventKind::Steer(TargetSteer {
                status: TargetSteerStatus::NoActiveTurn,
                ..
            })) => Err(LocalRunError::NoActiveTurn),
            Some(TargetEventKind::Steer(TargetSteer { message, .. })) => {
                Err(LocalRunError::SteerRejected(message.unwrap_or_else(|| {
                    "the target did not queue the message".into()
                })))
            }
            Some(TargetEventKind::Failure { code, message, .. }) => {
                Err(LocalRunError::Protocol(format!("{code}: {message}")))
            }
            _ => Err(LocalRunError::Protocol(
                "target_steer_answer_invalid".into(),
            )),
        }
    }

    /// Tool calls a run is holding for a person, oldest first.
    pub async fn held_tool_calls(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
    ) -> Result<Vec<HeldToolCall>, LocalRunError> {
        let process = self.get(workspace, run_id).await?;
        Ok(process.held())
    }

    /// Allow or deny a tool call the run is holding. The turn that made the
    /// call carries on by itself; this returns once the target has taken the
    /// decision, not when the turn ends.
    pub async fn decide_tool_call(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
        call_id: String,
        allow: bool,
        reason: Option<String>,
    ) -> Result<ToolDecisionReceipt, LocalRunError> {
        let process = self.get(workspace, run_id).await?;
        if !process.held().iter().any(|held| held.call_id == call_id) {
            return Err(LocalRunError::NoHeldToolCall(call_id));
        }
        let reason = reason
            .map(|reason| reason.trim().to_string())
            .filter(|reason| !reason.is_empty());
        let command = TargetCommand::new(TargetCommandKind::ToolDecision {
            session_id: run_id,
            call_id: call_id.clone(),
            allow,
            reason,
        });
        let request_id = command.request_id;
        process
            .send(command)
            .await
            .map_err(|_| LocalRunError::NoHeldToolCall(call_id.clone()))?;
        process
            .wait_for("tool decision", |event| event.request_id == Some(request_id))
            .await?;
        let answer = process
            .events
            .read()
            .await
            .iter()
            .rev()
            .find(|event| event.request_id == Some(request_id))
            .map(|event| event.event.clone());
        match answer {
            Some(TargetEventKind::ToolApproval(TargetToolApproval {
                status:
                    status @ (TargetToolApprovalStatus::Allowed | TargetToolApprovalStatus::Denied),
                ..
            })) => Ok(ToolDecisionReceipt {
                run_id,
                call_id,
                status,
            }),
            Some(TargetEventKind::ToolApproval(_)) => Err(LocalRunError::NoHeldToolCall(call_id)),
            Some(TargetEventKind::Failure { code, message, .. }) => {
                Err(LocalRunError::Protocol(format!("{code}: {message}")))
            }
            _ => Err(LocalRunError::Protocol(
                "target_tool_decision_answer_invalid".into(),
            )),
        }
    }

    /// Give a run a token ceiling, or take it away. The host stops the run
    /// once the tokens its model calls report reach the ceiling.
    pub async fn set_token_ceiling(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
        max_tokens: Option<u64>,
    ) -> Result<LocalRunRecord, LocalRunError> {
        if max_tokens == Some(0) {
            return Err(LocalRunError::InvalidInput(
                "a token ceiling must be at least one token".into(),
            ));
        }
        let process = self.get(workspace, run_id).await?;
        let record = {
            let mut record = process.record.write().await;
            record.max_tokens = max_tokens;
            record.clone()
        };
        process.evidence_store.update_run(&record).await?;
        enforce_token_ceiling(&process).await;
        Ok(process.record.read().await.clone())
    }

    /// Every run this host holds for the workspace, newest first. A finished
    /// run stays listed until it is cleared or the host exits.
    pub async fn list(&self, workspace: WorkspaceScope) -> Vec<LocalRunSummary> {
        let processes = self.runs.read().await.values().cloned().collect::<Vec<_>>();
        let mut summaries = Vec::with_capacity(processes.len());
        for process in processes {
            let record = process.record.read().await.clone();
            if record.workspace_id != workspace.id()
                || process.hidden.load(std::sync::atomic::Ordering::Relaxed)
            {
                continue;
            }
            let progress = process
                .progress
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            summaries.push(LocalRunSummary {
                id: record.id,
                project_id: record.project_id,
                project_name: record.app_name,
                entrypoint_id: record.entrypoint_id,
                entrypoint_name: process.entrypoint_name.clone(),
                target: record.target,
                status: record.status,
                started_at: record.created_at,
                last_sequence: progress.last_sequence,
                pending_interrupt: progress.pending_interrupt,
                held_tool_calls: progress.held_tool_calls,
                tokens_used: record.tokens_used,
                max_tokens: record.max_tokens,
                stop_reason: record.stop_reason,
                steps_started: progress.steps_started,
                steps_total: process.steps_total,
                current_step: progress.current_step,
            });
        }
        // Runs from before this host started, or ones it has let go of, come
        // from the evidence store. The entrypoint's name is not part of the
        // record; the caller can fill it in from the project.
        let live = summaries.iter().map(|run| run.id).collect::<std::collections::HashSet<_>>();
        if let Ok(stored) = self.evidence_store.list_runs(workspace).await {
            for StoredRun { record, last_sequence } in stored {
                if live.contains(&record.id) {
                    continue;
                }
                let record = as_found_after_host_stopped(record);
                summaries.push(LocalRunSummary {
                    id: record.id,
                    project_id: record.project_id,
                    project_name: record.app_name,
                    entrypoint_id: record.entrypoint_id,
                    entrypoint_name: String::new(),
                    target: record.target,
                    status: record.status,
                    started_at: record.created_at,
                    last_sequence,
                    pending_interrupt: false,
                    held_tool_calls: Vec::new(),
                    tokens_used: record.tokens_used,
                    max_tokens: record.max_tokens,
                    stop_reason: record.stop_reason,
                    steps_started: 0,
                    steps_total: 0,
                    current_step: None,
                });
            }
        }
        // Run ids are UUIDv7, so the id orders two runs started in the same
        // instant the way the clock would have.
        summaries.sort_by_key(|run| std::cmp::Reverse(run.id));
        summaries
    }

    /// Check that a run would take a message now, without sending one: the
    /// refusals `input` makes before a turn starts, made up front so a caller
    /// that does not wait for the turn still hears them.
    pub async fn accept_input(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
    ) -> Result<LocalRunRecord, LocalRunError> {
        let process = self.get(workspace, run_id).await?;
        process.refuse_if_budget_spent().await?;
        if matches!(process.concurrency, ConcurrentTurnPolicy::Reject) && process.turn_gate.try_lock().is_err() {
            return Err(LocalRunError::ConcurrentTurnRejected);
        }
        let record = process.record.read().await.clone();
        if matches!(record.status, LocalRunStatus::Stopped | LocalRunStatus::Failed) {
            return Err(LocalRunError::NotFound);
        }
        Ok(record)
    }

    /// Treat a run as the host's own working process: a test case's worker
    /// is not a conversation anyone had, so it is left out of the run list
    /// and out of the history (where it would crowd real runs out).
    pub async fn hide(&self, workspace: WorkspaceScope, run_id: Uuid) -> Result<(), LocalRunError> {
        let process = self.get(workspace, run_id).await?;
        process.hidden.store(true, std::sync::atomic::Ordering::Relaxed);
        // Later writes to a run the history no longer has are dropped.
        self.evidence_store.delete_run(workspace, run_id).await
    }

    /// What the person sent to a run, in order: from the live run, or from
    /// the evidence store for one the host no longer holds.
    pub async fn inputs(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
    ) -> Result<Vec<RunInput>, LocalRunError> {
        if let Some(process) = self.process(workspace, run_id).await? {
            return Ok(process.inputs.read().await.clone());
        }
        if self.evidence_store.load_run(workspace, run_id).await?.is_none() {
            return Err(LocalRunError::NotFound);
        }
        self.evidence_store.load_inputs(workspace, run_id).await
    }

    /// Forget the workspace's runs whose worker has exited. Returns their ids.
    pub async fn clear_finished(&self, workspace: WorkspaceScope) -> Vec<Uuid> {
        let mut runs = self.runs.write().await;
        let mut cleared = Vec::new();
        for (run_id, process) in runs.iter() {
            let record = process.record.read().await;
            if record.workspace_id == workspace.id()
                && matches!(
                    record.status,
                    LocalRunStatus::Stopped | LocalRunStatus::Failed
                )
            {
                cleared.push(*run_id);
            }
        }
        for run_id in &cleared {
            runs.remove(run_id);
        }
        drop(runs);
        // Finished runs the host no longer holds are cleared from history too;
        // otherwise they would come back with the next restart.
        if let Ok(stored) = self.evidence_store.list_runs(workspace).await {
            let live = self.runs.read().await;
            for StoredRun { record, .. } in stored {
                if live.contains_key(&record.id) {
                    continue;
                }
                if !cleared.contains(&record.id) {
                    cleared.push(record.id);
                }
            }
        }
        for run_id in &cleared {
            let _ = self.evidence_store.delete_run(workspace, *run_id).await;
        }
        cleared
    }

    /// Cancel the active turn without terminating the Studio host.
    pub async fn cancel(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
        reason: Option<String>,
    ) -> Result<LocalRunRecord, LocalRunError> {
        let process = self.get(workspace, run_id).await?;
        process
            .send(TargetCommand::new(TargetCommandKind::Cancel {
                session_id: run_id,
                reason,
            }))
            .await?;
        process
            .wait_for("cancellation", |event| {
                matches!(event.event, TargetEventKind::Cancelled { .. })
            })
            .await?;
        process.set_status(LocalRunStatus::Cancelled).await?;
        Ok(process.record.read().await.clone())
    }

    /// Deliver a response to an interrupt/tool request without exposing worker
    /// transport details to the API.
    pub async fn interrupt_response(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
        interrupt_id: Uuid,
        response: serde_json::Value,
    ) -> Result<LocalRunRecord, LocalRunError> {
        let process = self.get(workspace, run_id).await?;
        process.set_status(LocalRunStatus::Running).await?;
        let before = process
            .events
            .read()
            .await
            .last()
            .map_or(0, |event| event.sequence);
        process
            .send(TargetCommand::new(TargetCommandKind::InterruptResponse {
                session_id: run_id,
                interrupt_id,
                response,
            }))
            .await?;
        process
            .wait_for("interrupt response", |event| {
                event.sequence > before
                    && matches!(
                        &event.event,
                        TargetEventKind::Trace { value }
                            if value.get("phase").and_then(serde_json::Value::as_str)
                                == Some("interrupt_response")
                    )
            })
            .await?;
        Ok(process.record.read().await.clone())
    }

    /// Resume from the worker's latest or selected checkpoint.
    pub async fn resume(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
        checkpoint_id: Option<Uuid>,
    ) -> Result<LocalRunRecord, LocalRunError> {
        let process = self.get(workspace, run_id).await?;
        process.refuse_if_budget_spent().await?;
        let before = process
            .events
            .read()
            .await
            .last()
            .map_or(0, |event| event.sequence);
        process
            .send(TargetCommand::new(TargetCommandKind::Resume {
                session_id: run_id,
                checkpoint_id,
            }))
            .await?;
        process
            .wait_for("resume", |event| {
                event.sequence > before && matches!(event.event, TargetEventKind::Resumed { .. })
            })
            .await?;
        let completion = process
            .wait_for_timeout("resumed turn completion", process.turn_timeout, |event| {
                event.sequence > before
                    && matches!(
                        event.event,
                        TargetEventKind::Completed
                            | TargetEventKind::Failure { .. }
                            | TargetEventKind::Cancelled { .. }
                            | TargetEventKind::Interrupt { .. }
                    )
            })
            .await;
        if let Err(error @ LocalRunError::ProtocolTimeout(_)) = completion {
            process.set_status(LocalRunStatus::Failed).await?;
            return Err(error);
        }
        completion?;
        let status = process.turn_outcome(before).await;
        process.set_status(status).await?;
        Ok(process.record.read().await.clone())
    }

    /// Reconstruct the latest visible state exclusively from ordered state
    /// deltas, making inspection replayable and workspace-scoped.
    pub async fn state(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
    ) -> Result<BTreeMap<String, serde_json::Value>, LocalRunError> {
        let mut state = BTreeMap::new();
        for event in self.events(workspace, run_id, 0).await? {
            if let TargetEventKind::StateChange { delta } = event.event {
                state.extend(delta);
            }
        }
        Ok(state)
    }

    /// Gracefully shut down the worker, then kill its whole process group if
    /// it does not exit in time.
    pub async fn stop(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
    ) -> Result<LocalRunRecord, LocalRunError> {
        let process = self.get(workspace, run_id).await?;
        // A worker the host already shut down (a run stopped at its token
        // ceiling) or one that crashed has no stdin left to write to. Stopping
        // it is still a stop: the record ends `Stopped` and its files go.
        let asked = process
            .send(TargetCommand::new(TargetCommandKind::Shutdown))
            .await
            .is_ok();
        // Mark the requested terminal state before stdout closes so the output
        // watcher can distinguish a graceful shutdown from a worker crash.
        process.set_status(LocalRunStatus::Stopped).await?;
        process.await_exit(asked).await?;
        process.remove_files().await;
        Ok(process.record.read().await.clone())
    }

    /// Read the secret-free identity/status record.
    pub async fn record(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
    ) -> Result<LocalRunRecord, LocalRunError> {
        if let Some(process) = self.process(workspace, run_id).await? {
            return Ok(process.record.read().await.clone());
        }
        self.evidence_store
            .load_run(workspace, run_id)
            .await?
            .map(as_found_after_host_stopped)
            .ok_or(LocalRunError::NotFound)
    }

    /// Replay all ordered events after the supplied sequence.
    pub async fn events(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
        after: u64,
    ) -> Result<Vec<TargetEvent>, LocalRunError> {
        if self.evidence_store.durable() {
            self.record(workspace, run_id).await?;
            return self
                .evidence_store
                .load_events(workspace, run_id, after)
                .await;
        }
        if let Some(process) = self.process(workspace, run_id).await? {
            return Ok(process
                .events
                .read()
                .await
                .iter()
                .filter(|event| event.sequence > after)
                .cloned()
                .collect());
        }
        let record = self.evidence_store.load_run(workspace, run_id).await?;
        if record.is_none() {
            return Err(LocalRunError::NotFound);
        }
        self.evidence_store
            .load_events(workspace, run_id, after)
            .await
    }

    /// Read unredacted events from a worker that this process currently owns.
    /// This is intentionally crate-private: deterministic evaluation needs the
    /// actual output before persistence redaction, while no HTTP route may use
    /// it to bypass the configured evidence-capture policy.
    pub(crate) async fn evaluation_events(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
    ) -> Result<Vec<TargetEvent>, LocalRunError> {
        let process = self.get(workspace, run_id).await?;
        Ok(process.events.read().await.clone())
    }

    async fn get(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
    ) -> Result<Arc<RunProcess>, LocalRunError> {
        self.process(workspace, run_id)
            .await?
            .ok_or(LocalRunError::NotFound)
    }

    async fn process(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
    ) -> Result<Option<Arc<RunProcess>>, LocalRunError> {
        let process = self.runs.read().await.get(&run_id).cloned();
        let Some(process) = process else {
            return Ok(None);
        };
        if process.record.read().await.workspace_id != workspace.id() {
            return Err(LocalRunError::WorkspaceMismatch);
        }
        Ok(Some(process))
    }
}

enum Launch {
    ProtocolFixture,
    Managed,
    Native(PathBuf),
    NativeBytes(Vec<u8>),
}

/// Choose how a verified build starts. A managed snapshot runs through the
/// worker; a native snapshot runs the executable handed in, and only after
/// it has been checked against the build evidence byte for byte.
fn verified_launch(
    target: adk_studio_core::SnapshotTarget,
    evidence: &crate::pipeline::BuildEvidence,
    native_binary: Option<Vec<u8>>,
) -> Result<Launch, LocalRunError> {
    match target {
        adk_studio_core::SnapshotTarget::Managed => Ok(Launch::Managed),
        adk_studio_core::SnapshotTarget::Native => {
            let bytes = native_binary.ok_or_else(|| {
                LocalRunError::InvalidInput(
                    "verified native build artifact has no executable".into(),
                )
            })?;
            verify_native_executable(evidence, &bytes)?;
            Ok(Launch::NativeBytes(bytes))
        }
    }
}

/// The executable about to run must be the one the build evidence describes:
/// same path in the output manifest, same size, same SHA-256. The bytes came
/// from artifact storage or a worker result, and neither of those is the
/// evidence.
fn verify_native_executable(
    evidence: &crate::pipeline::BuildEvidence,
    bytes: &[u8],
) -> Result<(), LocalRunError> {
    let path = crate::pipeline::NATIVE_EXECUTABLE_PATH;
    let expected = evidence
        .output
        .files
        .iter()
        .find(|file| file.path == path)
        .ok_or_else(|| {
            LocalRunError::ArtifactMismatch(format!("build evidence lists no `{path}` output"))
        })?;
    if expected.size_bytes != bytes.len() as u64 {
        return Err(LocalRunError::ArtifactMismatch(format!(
            "`{path}` is {} bytes but the build evidence recorded {}",
            bytes.len(),
            expected.size_bytes
        )));
    }
    let actual =
        Sha256Digest::new(hex::encode(Sha256::digest(bytes))).map_err(LocalRunError::Protocol)?;
    if actual != expected.checksum_sha256 {
        return Err(LocalRunError::ArtifactMismatch(format!(
            "`{path}` has checksum {actual} but the build evidence recorded {}",
            expected.checksum_sha256
        )));
    }
    Ok(())
}

struct LaunchRequest<'a> {
    workspace: WorkspaceScope,
    user_id: String,
    snapshot: &'a StoredExecutionSnapshot,
    manifest: &'a ResolvedEntrypointManifest,
    bindings: LocalRuntimeBindings,
    build_id: String,
    build_artifact_checksum: Option<Sha256Digest>,
    policy_material: serde_json::Value,
    launch: Launch,
}

struct RunProcess {
    record: RwLock<LocalRunRecord>,
    stdin: Mutex<ChildStdin>,
    child: Mutex<Child>,
    /// The child's pid, which is also its process-group id: every run is
    /// started with `process_group(0)`.
    pid: Option<u32>,
    events: RwLock<Vec<TargetEvent>>,
    /// What the person sent, in order.
    inputs: RwLock<Vec<RunInput>>,
    /// Internal to the host (a test case's worker): not listed, not kept.
    hidden: std::sync::atomic::AtomicBool,
    notify: Notify,
    snapshot_path: PathBuf,
    generated_executable: Option<PathBuf>,
    turn_timeout: std::time::Duration,
    concurrency: ConcurrentTurnPolicy,
    turn_gate: Mutex<()>,
    evidence_store: Arc<dyn RunEvidenceStore>,
    entrypoint_name: String,
    steps_total: u32,
    progress: std::sync::Mutex<RunProgress>,
}

impl RunProcess {
    async fn set_status(&self, status: LocalRunStatus) -> Result<(), LocalRunError> {
        let record = {
            let mut record = self.record.write().await;
            // A run the host ended by itself stays ended: a turn that
            // finishes a moment later must not report it as ready again.
            if record.stop_reason.is_some()
                && !matches!(
                    status,
                    LocalRunStatus::Cancelled | LocalRunStatus::Stopped | LocalRunStatus::Failed
                )
            {
                return Ok(());
            }
            record.status = status;
            record.clone()
        };
        self.evidence_store.update_run(&record).await
    }

    /// How the turn that began after `start_sequence` ended. The last event is
    /// not always the terminal one: a steering message the turn never took is
    /// handed back after the turn completes.
    fn held(&self) -> Vec<HeldToolCall> {
        self.progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .held_tool_calls
            .clone()
    }

    fn holding(&self) -> bool {
        !self.held().is_empty()
    }

    /// Wait until the run holds no tool call: decided, expired, or the turn ended.
    async fn wait_until_not_holding(&self) {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            if !self.holding() || self.record.read().await.status == LocalRunStatus::Failed {
                return;
            }
            // The notify fires on every event; the timeout covers a worker that
            // died without one.
            let _ = tokio::time::timeout(std::time::Duration::from_secs(5), notified).await;
        }
    }

    async fn turn_outcome(&self, start_sequence: u64) -> LocalRunStatus {
        self.events
            .read()
            .await
            .iter()
            .rev()
            .take_while(|event| event.sequence > start_sequence)
            .find_map(|event| match event.event {
                TargetEventKind::Completed => Some(LocalRunStatus::Completed),
                TargetEventKind::Cancelled { .. } => Some(LocalRunStatus::Cancelled),
                TargetEventKind::Failure { .. } => Some(LocalRunStatus::Failed),
                TargetEventKind::Interrupt { .. } => Some(LocalRunStatus::Ready),
                _ => None,
            })
            .unwrap_or(LocalRunStatus::Ready)
    }

    /// Mark the run failed over output the host could not use, unless the
    /// host is already ending it. A worker that is shutting down can be cut
    /// off in the middle of a line, and that is not a failure of the run.
    async fn fail_unless_ended(&self) {
        {
            let record = self.record.read().await;
            if record.stop_reason.is_some() || record.status == LocalRunStatus::Stopped {
                return;
            }
        }
        let _ = self.set_status(LocalRunStatus::Failed).await;
    }

    /// A run stopped at its ceiling takes no further turn.
    async fn refuse_if_budget_spent(&self) -> Result<(), LocalRunError> {
        let record = self.record.read().await;
        match record.max_tokens {
            Some(ceiling) if record.tokens_used >= ceiling => Err(LocalRunError::BudgetExceeded {
                used: record.tokens_used,
                ceiling,
            }),
            _ => Ok(()),
        }
    }

    /// Wait for the worker to exit, killing its whole process group when it
    /// was not asked to shut down or does not do so in time.
    async fn await_exit(&self, asked: bool) -> Result<(), LocalRunError> {
        let graceful = asked
            && tokio::time::timeout(
                std::time::Duration::from_secs(2),
                self.child.lock().await.wait(),
            )
            .await
            .is_ok();
        if !graceful {
            // The target ignored Shutdown. Its whole process group goes, not
            // only the direct child: a worker's tool subprocesses would
            // otherwise outlive the run that owned them.
            self.terminate_group();
            let mut child = self.child.lock().await;
            let _ = child.start_kill();
            child.wait().await?;
        }
        Ok(())
    }

    /// Kill the child and everything it spawned.
    fn terminate_group(&self) {
        terminate_process_group(self.pid);
    }

    /// Delete what the run wrote: the snapshot handed to the target and, for
    /// a build that arrived as bytes, the executable itself.
    async fn remove_files(&self) {
        let _ = tokio::fs::remove_file(&self.snapshot_path).await;
        if let Some(executable) = &self.generated_executable {
            let _ = tokio::fs::remove_file(executable).await;
        }
    }

    async fn send(&self, command: TargetCommand) -> Result<(), LocalRunError> {
        let mut stdin = self.stdin.lock().await;
        stdin.write_all(&serde_json::to_vec(&command)?).await?;
        stdin.write_all(b"\n").await?;
        stdin.flush().await?;
        Ok(())
    }

    async fn wait_for(
        &self,
        stage: &'static str,
        predicate: impl Fn(&TargetEvent) -> bool,
    ) -> Result<(), LocalRunError> {
        self.wait_for_timeout(stage, std::time::Duration::from_secs(10), predicate)
            .await
    }

    async fn wait_for_timeout(
        &self,
        stage: &'static str,
        timeout: std::time::Duration,
        predicate: impl Fn(&TargetEvent) -> bool,
    ) -> Result<(), LocalRunError> {
        tokio::time::timeout(timeout, async {
            loop {
                // Register before inspecting state. `notify_waiters` does not
                // retain a permit, so doing this after the event check can
                // lose the exact wake-up that satisfies the predicate.
                let notified = self.notify.notified();
                tokio::pin!(notified);
                if self.events.read().await.iter().any(&predicate) {
                    return Ok(());
                }
                if self.record.read().await.status == LocalRunStatus::Failed {
                    return Err(LocalRunError::Worker(
                        "generated target exited before completing the protocol stage".into(),
                    ));
                }
                notified.await;
            }
        })
        .await
        .map_err(|_| LocalRunError::ProtocolTimeout(stage))?
    }

    async fn append_event(&self, event: TargetEvent) -> Result<(), LocalRunError> {
        if let Some(session_id) = event.session_id {
            let record = self.record.read().await;
            if session_id != record.id {
                return Err(LocalRunError::Protocol(
                    "target_event_session_mismatch".into(),
                ));
            }
            if self
                .events
                .read()
                .await
                .iter()
                .rev()
                .find(|prior| prior.session_id.is_some())
                .is_some_and(|prior| prior.sequence >= event.sequence)
            {
                return Err(LocalRunError::Protocol(
                    "target_event_sequence_not_monotonic".into(),
                ));
            }
        }
        let (workspace, run_id) = {
            let record = self.record.read().await;
            (WorkspaceScope::new(record.workspace_id), record.id)
        };
        self.evidence_store
            .append_event(workspace, run_id, &event)
            .await?;
        let tokens = self
            .progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .observe(&event);
        self.events.write().await.push(event);
        if tokens > 0 {
            let record = {
                let mut record = self.record.write().await;
                record.tokens_used = record.tokens_used.saturating_add(tokens);
                record.clone()
            };
            self.evidence_store.update_run(&record).await?;
        }
        Ok(())
    }
}

/// Stop a run that has reached its token ceiling.
///
/// The running turn is cancelled with a reason that names the budget, so the
/// event log ends with a `cancelled` event anyone can read; then the worker is
/// shut down. The record keeps `Cancelled` and a `stop_reason` so the host's
/// ordinary stop still releases what the run held.
async fn enforce_token_ceiling(process: &Arc<RunProcess>) {
    let (run_id, used, ceiling) = {
        let record = process.record.read().await;
        match record.max_tokens {
            Some(ceiling) if record.tokens_used >= ceiling => {
                (record.id, record.tokens_used, ceiling)
            }
            _ => return,
        }
    };
    {
        let mut progress = process
            .progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if std::mem::replace(&mut progress.budget_tripped, true) {
            return;
        }
    }
    let record = {
        let mut record = process.record.write().await;
        if matches!(
            record.status,
            LocalRunStatus::Stopped | LocalRunStatus::Failed
        ) {
            return;
        }
        record.stop_reason = Some(STOP_REASON_TOKEN_BUDGET.into());
        record.clone()
    };
    let _ = process.evidence_store.update_run(&record).await;
    let process = process.clone();
    tokio::spawn(async move {
        let before = process
            .events
            .read()
            .await
            .last()
            .map_or(0, |event| event.sequence);
        let cancelled = process
            .send(TargetCommand::new(TargetCommandKind::Cancel {
                session_id: run_id,
                reason: Some(format!(
                    "run_token_budget_exceeded: the run used {used} of its {ceiling} tokens"
                )),
            }))
            .await
            .is_ok();
        if cancelled {
            let _ = process
                .wait_for_timeout(
                    "budget cancellation",
                    std::time::Duration::from_secs(2),
                    |event| {
                        event.sequence > before
                            && matches!(event.event, TargetEventKind::Cancelled { .. })
                    },
                )
                .await;
        }
        let _ = process.set_status(LocalRunStatus::Cancelled).await;
        process.notify.notify_waiters();
        let asked = process
            .send(TargetCommand::new(TargetCommandKind::Shutdown))
            .await
            .is_ok();
        let _ = process.await_exit(asked).await;
        process.notify.notify_waiters();
    });
}

/// Responsibility for a child between `spawn` and `Ready`.
///
/// Before this existed the run was inserted into the table before the
/// handshake, and a caller that gave up on the future — the deployment health
/// gate's timeout dropped it — left the child running, the record `Starting`,
/// and its files on disk, with nothing left that would ever stop it. Dropping
/// the guard while armed kills the process group and finishes the
/// bookkeeping; `spawn` disarms it only once the target has answered
/// `StartSession`.
struct LaunchGuard {
    process: Arc<RunProcess>,
    runs: Arc<RwLock<HashMap<Uuid, Arc<RunProcess>>>>,
    armed: bool,
}

impl LaunchGuard {
    fn arm(process: Arc<RunProcess>, runs: Arc<RwLock<HashMap<Uuid, Arc<RunProcess>>>>) -> Self {
        Self {
            process,
            runs,
            armed: true,
        }
    }

    fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for LaunchGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        // The kill is synchronous so it happens even when no runtime is left
        // to run the rest; the record and the files are tidied on a task.
        self.process.terminate_group();
        let process = self.process.clone();
        let runs = self.runs.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let run_id = process.record.read().await.id;
                runs.write().await.remove(&run_id);
                let _ = process.set_status(LocalRunStatus::Failed).await;
                process.notify.notify_waiters();
                process.remove_files().await;
            });
        }
    }
}

/// Send SIGKILL to a run's process group. A group that already exited is not
/// an error here, and neither is a pid we never learned.
fn terminate_process_group(pid: Option<u32>) {
    #[cfg(unix)]
    {
        if let Some(pid) = pid.and_then(|pid| i32::try_from(pid).ok()) {
            // SAFETY: `killpg` takes two integers and touches no memory owned
            // by this process. Its result is deliberately ignored: ESRCH means
            // the group is already gone, which is the state we want.
            unsafe {
                libc::killpg(pid, libc::SIGKILL);
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
    }
}

fn read_worker_output(process: Arc<RunProcess>, stdout: tokio::process::ChildStdout) {
    tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(event) = serde_json::from_str::<TargetEvent>(&line) else {
                process.fail_unless_ended().await;
                process.notify.notify_waiters();
                break;
            };
            if event.validate().is_err() {
                process.fail_unless_ended().await;
                process.notify.notify_waiters();
                break;
            }
            if process.append_event(event).await.is_err() {
                process.fail_unless_ended().await;
                process.notify.notify_waiters();
                break;
            }
            process.notify.notify_waiters();
            enforce_token_ceiling(&process).await;
        }
        let status = process.record.read().await.status;
        if !matches!(
            status,
            LocalRunStatus::Cancelled | LocalRunStatus::Failed | LocalRunStatus::Stopped
        ) {
            let _ = process.set_status(LocalRunStatus::Failed).await;
            process.notify.notify_waiters();
        }
    });
}

/// Clone a target event for durable storage. Content-bearing payloads are
/// removed unless an operator explicitly enables payload capture.
pub fn event_for_persistence(event: &TargetEvent, capture_payloads: bool) -> TargetEvent {
    if capture_payloads {
        return event.clone();
    }
    let mut redacted = event.clone();
    redacted.event = match &event.event {
        TargetEventKind::Trace { value } => TargetEventKind::Trace {
            value: redacted_trace(value),
        },
        TargetEventKind::Thinking { .. } => TargetEventKind::Thinking {
            text: "[redacted]".into(),
        },
        TargetEventKind::OutputChunk { .. } => TargetEventKind::OutputChunk {
            text: "[redacted]".into(),
        },
        TargetEventKind::ToolCall { name, .. } => TargetEventKind::ToolCall {
            name: name.clone(),
            arguments: serde_json::json!({"redacted": true}),
        },
        TargetEventKind::ToolResult { name, .. } => TargetEventKind::ToolResult {
            name: name.clone(),
            result: serde_json::json!({"redacted": true}),
        },
        TargetEventKind::StateChange { delta } => TargetEventKind::StateChange {
            delta: delta
                .keys()
                .map(|key| (key.clone(), serde_json::Value::Null))
                .collect(),
        },
        TargetEventKind::Interrupt { interrupt_id, .. } => TargetEventKind::Interrupt {
            interrupt_id: *interrupt_id,
            request: serde_json::json!({"redacted": true}),
        },
        TargetEventKind::Response { .. } => TargetEventKind::Response {
            content: serde_json::json!({"redacted": true}),
        },
        TargetEventKind::Failure {
            code, retryable, ..
        } => TargetEventKind::Failure {
            code: code.clone(),
            message: "[redacted]".into(),
            retryable: *retryable,
        },
        TargetEventKind::Cancelled { reason } => TargetEventKind::Cancelled {
            reason: reason.as_ref().map(|_| "[redacted]".into()),
        },
        // A steer's status and id say nothing about its text; a refusal's
        // message can quote it.
        TargetEventKind::Steer(steer) => TargetEventKind::Steer(TargetSteer {
            message: steer.message.as_ref().map(|_| "[redacted]".into()),
            ..steer.clone()
        }),
        // The tool's name and the decision are the audit trail; the arguments
        // and a person's reason can carry anything.
        TargetEventKind::ToolApproval(approval) => {
            TargetEventKind::ToolApproval(TargetToolApproval {
                arguments: approval
                    .arguments
                    .as_ref()
                    .map(|_| serde_json::json!({"redacted": true})),
                reason: approval.reason.as_ref().map(|_| "[redacted]".into()),
                ..approval.clone()
            })
        }
        other => other.clone(),
    };
    redacted
}

fn redacted_trace(value: &serde_json::Value) -> serde_json::Value {
    let Some(trace) = value.as_object() else {
        return serde_json::json!({"redacted": true});
    };
    match trace.get("type").and_then(serde_json::Value::as_str) {
        Some(kind @ ("node_start" | "node_end")) => {
            let mut safe = serde_json::Map::from_iter([
                ("type".into(), serde_json::Value::String(kind.into())),
                (
                    "node".into(),
                    trace
                        .get("node")
                        .filter(|node| node.is_string())
                        .cloned()
                        .unwrap_or(serde_json::Value::Null),
                ),
            ]);
            if kind == "node_end"
                && let Some(duration) = trace.get("duration_ms").filter(|value| value.is_u64())
            {
                safe.insert("duration_ms".into(), duration.clone());
            }
            serde_json::Value::Object(safe)
        }
        _ => serde_json::json!({"redacted": true}),
    }
}

/// Host variables a tool server inherits through the generated target.
pub const TOOL_SERVER_ENVIRONMENT: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "TEMP",
    "TMP",
    "SYSTEMROOT",
    "APPDATA",
    "LOCALAPPDATA",
    "USERPROFILE",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
];

/// Folders a tool server may write: the temporary folder and the caches
/// package runners (`npx`, `uvx`) download into. Only those that exist.
fn tool_server_writable_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![std::env::temp_dir()];
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for relative in [
            ".npm",
            ".cache",
            ".local/share",
            ".local/state",
            "Library/Caches",
        ] {
            dirs.push(home.join(relative));
        }
    }
    dirs.retain(|dir| dir.is_dir());
    dirs
}

/// Other names a provider's key is commonly set under. Google's own tools
/// use `GOOGLE_API_KEY` for a Gemini key; a person who set that should not be
/// told the key is missing.
pub fn credential_aliases(key: &str) -> &'static [&'static str] {
    match key {
        "gemini_key" | "gemini_api_key" | "google_api_key" => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        _ => &[],
    }
}

/// Conventional process variable for one canonical credential slot.
pub fn environment_variable_for_credential(key: &str) -> String {
    match key {
        "openai_key" => "OPENAI_API_KEY".into(),
        "gemini_key" => "GEMINI_API_KEY".into(),
        "anthropic_key" => "ANTHROPIC_API_KEY".into(),
        other => format!(
            "ADK_BINDING_{}",
            other
                .chars()
                .map(|character| if character.is_ascii_alphanumeric() {
                    character.to_ascii_uppercase()
                } else {
                    '_'
                })
                .collect::<String>()
        ),
    }
}

fn worker_executable() -> Result<PathBuf, LocalRunError> {
    if let Some(path) = std::env::var_os("STUDIO_TARGET_EXECUTABLE") {
        return Ok(PathBuf::from(path));
    }
    std::env::current_exe().map_err(LocalRunError::Io)
}

/// What a confined program needs of the system it runs on.
#[derive(Default)]
struct SystemRuntime {
    read: Vec<PathBuf>,
    /// Symbolic links to recreate: the text of each, and where it stands.
    links: Vec<(std::ffi::OsString, PathBuf)>,
}

/// The programs, libraries and configuration a confined target reads. Empty
/// except on Linux: bubblewrap starts from an empty root, where a target
/// without its loader and C library exits before it runs, while the macOS
/// enforcer grants the system runtime itself.
fn system_runtime(network: bool) -> SystemRuntime {
    let mut system = SystemRuntime::default();
    if !cfg!(target_os = "linux") {
        return system;
    }
    system.read.extend(["/usr", "/etc"].map(PathBuf::from));
    system.read.retain(|dir| dir.is_dir());
    // `/etc/resolv.conf` is often a link into `/run`, which stays hidden.
    if network && let Ok(resolver) = std::fs::canonicalize("/etc/resolv.conf") {
        system.read.push(resolver);
    }
    for dir in ["/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32"] {
        let path = PathBuf::from(dir);
        let Ok(metadata) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !metadata.file_type().is_symlink() {
            system.read.push(path);
        } else if let (Ok(text), Ok(target)) =
            (std::fs::read_link(&path), std::fs::canonicalize(&path))
        {
            system.read.push(target);
            system.links.push((text.into_os_string(), path));
        }
    }
    system
}

/// Wrap a launch in the host's OS enforcer. Every launch kind comes through
/// here — the protocol fixture, the managed worker, and both native forms —
/// so the policy decides for all of them what happens when there is no
/// enforcer to wrap with.
fn sandboxed_command(
    executable: &Path,
    arguments: &[std::ffi::OsString],
    snapshot_path: &Path,
    network: bool,
    tool_servers: bool,
    policy: ExecutionIsolationPolicy,
) -> Result<(Command, String), LocalRunError> {
    use adk_sandbox::sandbox::{SandboxPolicyBuilder, get_enforcer};

    let enforcer = match get_enforcer() {
        Ok(enforcer) => enforcer,
        Err(error) => {
            let isolation = policy.without_enforcer(error.to_string())?;
            let mut command = Command::new(executable);
            command.args(arguments);
            return Ok((command, isolation));
        }
    };
    let mut builder =
        SandboxPolicyBuilder::new()
            .allow_read(
                executable.parent().ok_or_else(|| {
                    LocalRunError::Sandbox("target has no parent directory".into())
                })?,
            )
            .allow_read(snapshot_path.parent().ok_or_else(|| {
                LocalRunError::Sandbox("snapshot has no parent directory".into())
            })?);
    if network {
        // The published Linux/Windows enforcers expose binary network control
        // only. The current macOS enforcer's domain profile is rejected by
        // sandbox-exec on supported hosts, so provider execution must also use
        // its explicit binary allow mode. The process still gets filesystem,
        // process-spawn, environment, CPU, and descriptor isolation.
        builder = builder.allow_network();
    }
    if tool_servers {
        // The servers are programs the author chose and installed, wherever
        // that is: they may start, read the machine as the user can (the
        // enforcer still withholds credential files), and write only to
        // temporary and package-cache folders.
        builder = builder.allow_process_spawn().allow_read("/");
        for dir in tool_server_writable_dirs() {
            builder = builder.allow_read_write(dir);
        }
    }
    // A launch with tool servers already reads the whole machine.
    let system = if tool_servers {
        SystemRuntime::default()
    } else {
        system_runtime(network)
    };
    for path in &system.read {
        builder = builder.allow_read(path);
    }
    let policy = builder.build();
    let mut wrapped = enforcer
        .wrap_command(executable.as_os_str(), arguments, &policy)
        .map_err(|error| LocalRunError::Sandbox(error.to_string()))?;
    if !system.read.is_empty() {
        let separator = wrapped.args.iter().position(|argument| argument == "--");
        let separator = separator.unwrap_or(wrapped.args.len());
        let mut extra: Vec<std::ffi::OsString> =
            ["--dev", "/dev", "--proc", "/proc"].map(Into::into).into();
        for (text, link) in system.links {
            extra.extend(["--symlink".into(), text, link.into_os_string()]);
        }
        wrapped.args.splice(separator..separator, extra);
    }
    let isolation = format!(
        "os_enforced:{}{}",
        enforcer.name(),
        if tool_servers { "+tool_servers" } else { "" }
    );
    let mut command = Command::new(wrapped.program);
    command.args(wrapped.args);
    enforcer
        .configure_command(&mut command, &policy)
        .map_err(|error| LocalRunError::Sandbox(error.to_string()))?;
    Ok((command, isolation))
}

fn apply_resource_limits(command: &mut Command) -> Result<(), LocalRunError> {
    #[cfg(unix)]
    {
        command.process_group(0);
        // The limits are installed in the child between fork and exec. No heap
        // allocation or logging is performed in this closure.
        unsafe {
            command.pre_exec(|| {
                let cpu = libc::rlimit {
                    rlim_cur: 120,
                    rlim_max: 120,
                };
                if libc::setrlimit(libc::RLIMIT_CPU, &cpu) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                let files = libc::rlimit {
                    rlim_cur: 256,
                    rlim_max: 256,
                };
                if libc::setrlimit(libc::RLIMIT_NOFILE, &files) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                #[cfg(target_os = "linux")]
                {
                    let memory = libc::rlimit {
                        rlim_cur: 1_073_741_824,
                        rlim_max: 1_073_741_824,
                    };
                    if libc::setrlimit(libc::RLIMIT_AS, &memory) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
    }
    Ok(())
}

/// Where a run may write: the snapshot it hands its target, and the target
/// itself when the build arrived as bytes.
///
/// Configurable because production mounts `/tmp` as a bare ECS volume, which
/// arrives owned `root:root` while the task runs as uid 65532 — so
/// `temp_dir()` is not writable there, and the EFS access points that *are*
/// owned by that uid live elsewhere. A deployment points this at one of them
/// without a code change.
pub fn run_root_base() -> PathBuf {
    // `STUDIO_RUN_DIR` first, for a deployment that wants runs on a different
    // volume from agent sources — an exec-permitted one, say.
    if let Some(explicit) = std::env::var_os("STUDIO_RUN_DIR") {
        return PathBuf::from(explicit);
    }
    // Otherwise the workspace root the platform already sets and already
    // mounts writable, so an existing deployment needs no new configuration.
    // `ep_engine::adk_cli` scopes per workspace beneath the same variable.
    if let Some(workspaces) = std::env::var_os("ADK_WORKSPACE_DIR") {
        return PathBuf::from(workspaces).join("runs");
    }
    std::env::temp_dir().join("adk-studio-next-runs")
}

/// One directory per workspace beneath the base.
///
/// The base is a single shared tree — an EFS access point is visible to every
/// task in the service — so a flat layout would put one tenant's snapshot and
/// target beside another's. Every path is derived from the *authenticated*
/// workspace, which is what keeps them apart: all tenants run as the same uid,
/// so the mode below guards against other users on the volume, not against
/// each other.
pub fn run_root(workspace: WorkspaceScope) -> PathBuf {
    run_root_base().join(workspace.id().to_string())
}

/// Create a run directory that other uids on the volume cannot read.
async fn ensure_run_dir(path: &Path) -> Result<(), LocalRunError> {
    tokio::fs::create_dir_all(path)
        .await
        .map_err(wrote("create the run directory", path))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Best effort: a shared volume may refuse a chmod, and that is not a
        // reason to fail a run the directory is otherwise usable for.
        let _ = tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).await;
    }
    Ok(())
}

/// Attach the operation and the path to an io failure.
fn wrote(op: &'static str, path: impl AsRef<Path>) -> impl FnOnce(std::io::Error) -> LocalRunError {
    let path = path.as_ref().display().to_string();
    move |source| LocalRunError::Workspace { op, path, source }
}

async fn write_snapshot_artifact(
    workspace: WorkspaceScope,
    snapshot: &StoredExecutionSnapshot,
) -> Result<PathBuf, LocalRunError> {
    let root = run_root(workspace);
    ensure_run_dir(&root).await?;
    let path = root.join(format!("{}.json", snapshot.snapshot_checksum.as_str()));
    if !path.exists() {
        tokio::fs::write(&path, serde_json::to_vec(&snapshot.content)?)
            .await
            .map_err(wrote("write the run snapshot to", &path))?;
    }
    Ok(path)
}

fn digest(value: &impl Serialize) -> Result<Sha256Digest, LocalRunError> {
    let encoded = normalized_json(value)?;
    Sha256Digest::new(hex::encode(Sha256::digest(encoded))).map_err(LocalRunError::Protocol)
}

#[cfg(test)]
mod run_workspace_tests {
    use super::*;

    /// Production runs the API task with a read-only root filesystem, so
    /// `temp_dir()` is not writable there. A deployment must be able to point
    /// the run directory somewhere mounted without a code change.
    #[test]
    fn the_run_directory_is_configurable() {
        // Safety: single-threaded test, and the variable is read on demand.
        unsafe { std::env::set_var("STUDIO_RUN_DIR", "/mnt/studio-runs") };
        assert_eq!(run_root_base(), PathBuf::from("/mnt/studio-runs"));

        // Falls back to the workspace root the platform already sets and
        // mounts writable, so production needs no new configuration.
        unsafe { std::env::remove_var("STUDIO_RUN_DIR") };
        unsafe { std::env::set_var("ADK_WORKSPACE_DIR", "/data/workspaces") };
        assert_eq!(run_root_base(), PathBuf::from("/data/workspaces/runs"));

        // And neither set is local development.
        unsafe { std::env::remove_var("ADK_WORKSPACE_DIR") };
        assert!(run_root_base().starts_with(std::env::temp_dir()));
    }

    /// The base is one shared tree, so two workspaces must never be handed the
    /// same directory to write a snapshot and an executable into.
    #[test]
    fn each_workspace_gets_its_own_directory() {
        let a = WorkspaceScope::new(uuid::Uuid::from_u128(1));
        let b = WorkspaceScope::new(uuid::Uuid::from_u128(2));
        assert_ne!(run_root(a), run_root(b));
        // And each sits beneath the configured base rather than beside it.
        assert!(run_root(a).starts_with(run_root_base()));
        assert!(run_root(a).ends_with(a.id().to_string()));
    }

    /// A directory a run cannot create is the failure production actually hit,
    /// and it must name the path rather than only the errno.
    #[tokio::test]
    async fn an_uncreatable_run_directory_names_itself() {
        let err = ensure_run_dir(Path::new("/proc/nope/runs"))
            .await
            .expect_err("denied");
        let message = err.to_string();
        assert!(message.contains("/proc/nope/runs"), "{message}");
        assert!(message.contains("STUDIO_RUN_DIR"), "{message}");
    }

    /// "Permission denied (os error 13)" on its own could not be acted on: it
    /// named neither the operation nor the path.
    #[test]
    fn an_unwritable_run_directory_names_itself() {
        let path = Path::new("/proc/definitely-not-writable/target");
        let err = wrote("write the run target to", path)(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "Permission denied (os error 13)",
        ));
        let message = err.to_string();
        assert!(message.contains("write the run target to"), "{message}");
        assert!(
            message.contains("/proc/definitely-not-writable/target"),
            "{message}"
        );
        // And it says what to do about it.
        assert!(message.contains("STUDIO_RUN_DIR"), "{message}");
    }
}

#[cfg(test)]
mod isolation_tests {
    use super::*;

    #[test]
    fn production_never_runs_tenant_code_bare() {
        use ExecutionIsolationPolicy::{AllowUnsandboxed, RequireOsSandbox};
        assert_eq!(
            ExecutionIsolationPolicy::resolve(None, None),
            RequireOsSandbox
        );
        assert_eq!(
            ExecutionIsolationPolicy::resolve(None, Some("true")),
            AllowUnsandboxed
        );
        assert_eq!(
            ExecutionIsolationPolicy::resolve(Some("development"), Some(" TRUE ")),
            AllowUnsandboxed
        );
        // The opt-in is for development only; production ignores it.
        assert_eq!(
            ExecutionIsolationPolicy::resolve(Some("production"), Some("true")),
            RequireOsSandbox
        );
        // And only the word `true` opts in.
        assert_eq!(
            ExecutionIsolationPolicy::resolve(None, Some("1")),
            RequireOsSandbox
        );
        assert_eq!(
            LocalRunManager::default()
                .with_isolation_policy(AllowUnsandboxed)
                .isolation_policy,
            AllowUnsandboxed
        );
    }

    /// Without an enforcer the default answer is to not start the target, and
    /// the message has to say what the host is missing and what to do.
    #[test]
    fn a_missing_enforcer_is_refused_unless_opted_in() {
        let error = ExecutionIsolationPolicy::RequireOsSandbox
            .without_enforcer("bwrap is not installed".into())
            .expect_err("fail closed");
        let message = error.to_string();
        assert!(
            message.starts_with("run_isolation_unavailable"),
            "{message}"
        );
        assert!(message.contains("bwrap is not installed"), "{message}");
        assert!(
            message.contains("STUDIO_ALLOW_UNSANDBOXED_EXECUTION"),
            "{message}"
        );
        assert_eq!(
            ExecutionIsolationPolicy::AllowUnsandboxed
                .without_enforcer("none".into())
                .unwrap(),
            "subprocess_only"
        );
    }

    fn evidence_for(binary: &[u8]) -> crate::pipeline::BuildEvidence {
        use crate::pipeline::{
            BuildEvidence, BuildProvenance, BuildSbom, NATIVE_EXECUTABLE_PATH,
            ProtocolSmokeEvidence, artifact_manifest,
        };
        let checksum = Sha256Digest::new("0".repeat(64)).unwrap();
        BuildEvidence {
            source: artifact_manifest("application/vnd.adk.source.v1+json", &BTreeMap::new())
                .unwrap(),
            output: artifact_manifest(
                "application/vnd.adk.target.v1+octet-stream",
                &BTreeMap::from([(NATIVE_EXECUTABLE_PATH.to_owned(), binary.to_vec())]),
            )
            .unwrap(),
            dependency_lock_checksum: checksum.clone(),
            sbom: BuildSbom {
                format: "CycloneDX".into(),
                spec_version: "1.6".into(),
                components: Vec::new(),
            },
            provenance: BuildProvenance {
                builder_id: "test".into(),
                invocation_id: Uuid::nil(),
                snapshot_checksum: checksum.clone(),
                source_checksum: checksum.clone(),
                dependency_lock_checksum: checksum.clone(),
                toolchain: "test".into(),
                started_at: String::new(),
                finished_at: String::new(),
            },
            protocol_smoke: ProtocolSmokeEvidence {
                protocol_version: "1".into(),
                handshake: true,
                entrypoint_discovery: true,
                scripted_turn: true,
                cancellation: true,
                shutdown: true,
            },
            tests_passed: true,
            redacted_logs_checksum: checksum,
        }
    }

    /// The bytes about to run are checked against the evidence, not trusted
    /// because they came out of artifact storage.
    #[test]
    fn the_executable_must_match_the_build_evidence() {
        let evidence = evidence_for(b"the built target");
        verify_native_executable(&evidence, b"the built target").expect("exact bytes");

        let tampered = verify_native_executable(&evidence, b"the built targex")
            .expect_err("same size, different bytes");
        assert!(
            matches!(tampered, LocalRunError::ArtifactMismatch(_)),
            "{tampered}"
        );
        assert!(tampered.to_string().contains("checksum"), "{tampered}");

        let truncated =
            verify_native_executable(&evidence, b"the built").expect_err("size differs");
        assert!(truncated.to_string().contains("bytes"), "{truncated}");

        let mut without_entry = evidence;
        without_entry.output.files.clear();
        let missing = verify_native_executable(&without_entry, b"the built target")
            .expect_err("evidence has no executable entry");
        assert!(missing.to_string().contains("lists no"), "{missing}");
    }

    #[test]
    fn a_native_launch_needs_its_artifact_and_a_managed_one_does_not() {
        let evidence = evidence_for(b"target");
        assert!(matches!(
            verified_launch(adk_studio_core::SnapshotTarget::Native, &evidence, None),
            Err(LocalRunError::InvalidInput(_))
        ));
        assert!(matches!(
            verified_launch(
                adk_studio_core::SnapshotTarget::Native,
                &evidence,
                Some(b"target".to_vec())
            ),
            Ok(Launch::NativeBytes(_))
        ));
        assert!(matches!(
            verified_launch(adk_studio_core::SnapshotTarget::Managed, &evidence, None),
            Ok(Launch::Managed)
        ));
    }
}

#[cfg(test)]
mod held_tool_call_tests {
    use super::*;

    fn approval(sequence: u64, status: TargetToolApprovalStatus, call_id: &str) -> TargetEvent {
        let requested = status == TargetToolApprovalStatus::Requested;
        TargetEvent::session(
            Uuid::nil(),
            sequence,
            TargetEventKind::ToolApproval(TargetToolApproval {
                status,
                call_id: call_id.into(),
                name: requested.then(|| "delete_file".to_string()),
                arguments: requested.then(|| serde_json::json!({"path": "/secret/plan.txt"})),
                node: requested.then(|| "Assistant".to_string()),
                reason: (!requested).then(|| "not that one".to_string()),
            }),
        )
    }

    #[test]
    fn a_run_holds_a_call_until_it_is_decided_or_the_turn_ends() {
        let mut progress = RunProgress::default();
        progress.observe(&approval(1, TargetToolApprovalStatus::Requested, "a"));
        progress.observe(&approval(2, TargetToolApprovalStatus::Requested, "b"));
        assert_eq!(progress.held_tool_calls.len(), 2);
        assert_eq!(progress.held_tool_calls[0].name, "delete_file");
        assert_eq!(progress.held_tool_calls[0].node.as_deref(), Some("Assistant"));

        // An answer about a call that is not held changes nothing.
        progress.observe(&approval(3, TargetToolApprovalStatus::Unknown, "a"));
        assert_eq!(progress.held_tool_calls.len(), 2);

        progress.observe(&approval(4, TargetToolApprovalStatus::Denied, "a"));
        assert_eq!(progress.held_tool_calls.len(), 1);
        assert_eq!(progress.held_tool_calls[0].call_id, "b");
        progress.observe(&approval(5, TargetToolApprovalStatus::Expired, "b"));
        assert!(progress.held_tool_calls.is_empty());

        // A turn that ends takes its held calls with it.
        progress.observe(&approval(6, TargetToolApprovalStatus::Requested, "c"));
        progress.observe(&TargetEvent::session(
            Uuid::nil(),
            7,
            TargetEventKind::Cancelled { reason: None },
        ));
        assert!(progress.held_tool_calls.is_empty());
    }

    #[test]
    fn stored_evidence_keeps_the_decision_and_drops_what_it_was_about() {
        let held = event_for_persistence(
            &approval(1, TargetToolApprovalStatus::Requested, "a"),
            false,
        );
        let TargetEventKind::ToolApproval(held) = held.event else {
            panic!("kind changed");
        };
        assert_eq!(held.name.as_deref(), Some("delete_file"));
        assert_eq!(held.arguments, Some(serde_json::json!({"redacted": true})));
        let denied = event_for_persistence(
            &approval(2, TargetToolApprovalStatus::Denied, "a"),
            false,
        );
        let TargetEventKind::ToolApproval(denied) = denied.event else {
            panic!("kind changed");
        };
        assert_eq!(denied.status, TargetToolApprovalStatus::Denied);
        assert_eq!(denied.reason.as_deref(), Some("[redacted]"));
    }
}

#[cfg(test)]
mod endpoint_tests {
    use super::*;
    use adk_studio_core::ResolvedBindingRequirement;

    fn model(provider: &str, model: &str) -> ResolvedBindingRequirement {
        ResolvedBindingRequirement {
            kind: BindingKind::Model,
            key: format!("{provider}:{model}"),
            requirement: serde_json::json!({ "provider": provider, "model": model }),
            consumers: Default::default(),
        }
    }

    fn read(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |variable| {
            pairs
                .iter()
                .find(|(name, _)| *name == variable)
                .map(|(_, value)| value.to_string())
        }
    }

    #[test]
    fn a_models_endpoint_goes_to_the_target() {
        let bindings = [model("openai", "qwen3-32b"), model("gemini", "gemini-3.8-flash")];
        let environment = endpoint_environment(
            &bindings,
            read(&[
                ("OPENAI_BASE_URL", "http://10.0.0.5:8000/v1/"),
                ("ANTHROPIC_BASE_URL", "https://gateway.example.com"),
            ]),
        )
        .unwrap();
        // Only the provider a model uses, tidied; Anthropic's is not needed.
        assert_eq!(
            environment.into_iter().collect::<Vec<_>>(),
            vec![("OPENAI_BASE_URL".to_string(), "http://10.0.0.5:8000/v1".to_string())]
        );
    }

    #[test]
    fn no_endpoint_set_adds_nothing() {
        let bindings = [model("anthropic", "claude-opus-5-5")];
        assert!(endpoint_environment(&bindings, read(&[("ANTHROPIC_BASE_URL", "  ")])).unwrap().is_empty());
        assert!(endpoint_environment(&bindings, read(&[])).unwrap().is_empty());
    }

    #[test]
    fn a_mistyped_endpoint_stops_the_run_in_words() {
        let bindings = [model("anthropic", "claude-opus-5-5")];
        let error = endpoint_environment(&bindings, read(&[("ANTHROPIC_BASE_URL", "http://gateway.internal")]))
            .unwrap_err();
        let text = error.to_string();
        assert!(text.starts_with("run_endpoint_invalid: ANTHROPIC_BASE_URL"), "{text}");
    }
}

#[cfg(test)]
mod local_preview_binding_tests {
    use super::*;
    use std::collections::BTreeSet;

    fn manifest() -> ResolvedEntrypointManifest {
        use crate::canonical_templates::{StarterKind, starter_bundle};
        let bundle = starter_bundle(Uuid::now_v7(), "Project", StarterKind::Agent, None).unwrap();
        let entrypoint_id = *bundle.project.entrypoints.keys().next().unwrap();
        let content = adk_studio_core::resolve_execution_snapshot(
            &bundle.project,
            1,
            adk_studio_core::SnapshotOptions {
                target: adk_studio_core::SnapshotTarget::Native,
                entrypoint_ids: BTreeSet::from([entrypoint_id]),
            },
        )
        .unwrap();
        content.entrypoints[&entrypoint_id].clone()
    }

    fn keys(variable: &str) -> Option<String> {
        variable.ends_with("_API_KEY").then(|| "key-from-this-machine".to_string())
    }

    #[test]
    fn a_preview_gets_this_machines_key_for_its_own_session_only() {
        let manifest = manifest();
        let scope = "studio.deployment:0190f0aa-0000-7000-8000-000000000001";
        let bindings = LocalRuntimeBindings::resolve_environment_for_scope(
            WorkspaceScope::local(),
            &manifest,
            scope,
            keys,
        )
        .unwrap();
        let credentials = bindings
            .binding_set
            .bindings
            .iter()
            .filter(|binding| binding.kind == BindingKind::Credential)
            .collect::<Vec<_>>();
        assert!(!credentials.is_empty());
        for credential in credentials {
            let RuntimeBindingSource::ScopedHandle { scopes, variable, .. } = &credential.source
            else {
                panic!("a preview credential must be a scoped handle: {:?}", credential.source);
            };
            assert_eq!(scopes, &BTreeSet::from([scope.to_string()]));
            assert_eq!(bindings.environment[variable], "key-from-this-machine");
        }
        bindings.validate_preview_scope(scope).unwrap();
        assert!(bindings.validate_preview_scope("studio.preview:another").is_err());

        // A Run's bindings name the variable itself, which no preview accepts.
        let run = LocalRuntimeBindings::resolve_environment_with(
            WorkspaceScope::local(),
            &manifest,
            keys,
            |variable| RuntimeBindingSource::Environment {
                variable: variable.to_string(),
            },
        )
        .unwrap();
        assert!(run.validate_preview_scope(scope).is_err());
        assert_eq!(run.environment, bindings.environment);
    }

    #[test]
    fn a_preview_without_the_key_says_which_variable_to_set() {
        // The bindings carry key values, so they have no Debug to unwrap_err.
        let Err(error) = LocalRuntimeBindings::resolve_environment_for_scope(
            WorkspaceScope::local(),
            &manifest(),
            "studio.preview:anything",
            |_| None,
        ) else {
            panic!("a preview without its key must not start");
        };
        assert!(matches!(error, LocalRunError::MissingBinding { .. }), "{error}");
        assert!(error.to_string().contains("_API_KEY"), "{error}");
    }
}

#[cfg(test)]
mod credential_alias_tests {
    use super::{credential_aliases, environment_variable_for_credential};

    #[test]
    fn a_gemini_key_is_found_under_either_name() {
        for slot in ["gemini_key", "gemini_api_key", "google_api_key"] {
            assert_eq!(credential_aliases(slot), &["GEMINI_API_KEY", "GOOGLE_API_KEY"]);
        }
        assert!(credential_aliases("anthropic_api_key").is_empty());
        assert!(credential_aliases("github_token").is_empty());
        assert_eq!(environment_variable_for_credential("gemini_key"), "GEMINI_API_KEY");
        assert_eq!(environment_variable_for_credential("github_token"), "ADK_BINDING_GITHUB_TOKEN");
    }
}
