//! Enterprise Preview admission and lifecycle over verified snapshot builds.
//!
//! Preview deliberately owns no release, registry, version, or deployment
//! dependency. It pins a successful build to a short-lived runtime session and
//! delegates execution to the same generated-target protocol used by local Run.

use crate::{
    local_run::{LocalRunError, LocalRunManager, LocalRunRecord, LocalRunStatus},
    pipeline::{
        PipelineBuildRecord, PipelineBuildStatus, PipelineBuildStore, load_verified_native_binary,
    },
    store::{StoredExecutionSnapshot, WorkspaceScope},
};
use adk_studio_core::{CapabilityResolution, Sha256Digest, TargetEvent, TargetEventKind};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};
use tokio::sync::{Mutex, RwLock};
use uuid::Uuid;

/// Optional Enterprise environment selected without embedding any variable or
/// credential value in the request or persisted record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct PreviewEnvironmentProfile {
    pub environment_id: Option<Uuid>,
}

/// Requested bounded runtime policy. Enterprise may lower these limits but
/// never raises them beyond tenant policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewLimits {
    pub expires_in_seconds: u64,
    pub max_turns: u32,
    pub max_cost_micros: u64,
}

impl Default for PreviewLimits {
    fn default() -> Self {
        Self {
            expires_in_seconds: 1_800,
            max_turns: 20,
            max_cost_micros: 1_000_000,
        }
    }
}

impl PreviewLimits {
    /// Limits for a deployment health gate. The session exists only to prove
    /// the artifact starts and answers the protocol; the deployment then
    /// adopts the run and the session is handed over. One hour bounds the
    /// gate, not the deployment.
    pub fn deployment_health() -> Self {
        Self {
            expires_in_seconds: 3_600,
            max_turns: 1,
            max_cost_micros: 1_000_000,
        }
    }

    fn validate(&self) -> Result<(), PreviewError> {
        if !(60..=3_600).contains(&self.expires_in_seconds) {
            return Err(PreviewError::Policy(
                "Preview expiry must be between 60 and 3600 seconds".into(),
            ));
        }
        if !(1..=100).contains(&self.max_turns) {
            return Err(PreviewError::Policy(
                "Preview max_turns must be between 1 and 100".into(),
            ));
        }
        if self.max_cost_micros == 0 {
            return Err(PreviewError::Policy(
                "Preview cost ceiling must be greater than zero".into(),
            ));
        }
        Ok(())
    }
}

/// Preview lifecycle including expiry as a real terminal state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewStatus {
    Starting,
    Ready,
    Running,
    Completed,
    Cancelled,
    Failed,
    Stopped,
    Expired,
}

impl PreviewStatus {
    pub fn terminal(self) -> bool {
        matches!(
            self,
            Self::Cancelled | Self::Failed | Self::Stopped | Self::Expired
        )
    }
}

/// Secret-free, durable identity for an ephemeral Preview session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewSessionRecord {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub project_id: Uuid,
    pub project_revision: u64,
    pub snapshot_id: Uuid,
    pub snapshot_checksum: Sha256Digest,
    pub build_id: Uuid,
    pub build_artifact_checksum: Sha256Digest,
    pub entrypoint_id: Uuid,
    pub entrypoint_manifest_checksum: Sha256Digest,
    pub target: adk_studio_core::SnapshotTarget,
    pub environment: PreviewEnvironmentProfile,
    pub limits: PreviewLimits,
    pub binding_fingerprint: Option<Sha256Digest>,
    pub effective_policy_fingerprint: Option<Sha256Digest>,
    pub isolation: Option<String>,
    pub runtime_session_id: Option<Uuid>,
    pub status: PreviewStatus,
    pub turn_count: u32,
    pub spent_cost_micros: u64,
    pub created_by: Uuid,
    pub created_at: String,
    pub expires_at: String,
    pub finished_at: Option<String>,
    pub failure: Option<String>,
    pub snapshot_pin_released: bool,
}

/// Host persistence boundary. Every lookup is explicitly workspace-scoped.
#[async_trait::async_trait]
pub trait PreviewSessionStore: Send + Sync {
    async fn create(&self, record: PreviewSessionRecord) -> Result<(), PreviewError>;
    async fn replace(&self, record: PreviewSessionRecord) -> Result<(), PreviewError>;
    async fn get(
        &self,
        workspace_id: Uuid,
        session_id: Uuid,
    ) -> Result<PreviewSessionRecord, PreviewError>;
    async fn expired(
        &self,
        workspace_id: Uuid,
        now: &str,
    ) -> Result<Vec<PreviewSessionRecord>, PreviewError>;
}

/// Standalone workspace-scoped Preview evidence.
#[derive(Default)]
pub struct MemoryPreviewSessionStore {
    records: RwLock<HashMap<(Uuid, Uuid), PreviewSessionRecord>>,
}

#[async_trait::async_trait]
impl PreviewSessionStore for MemoryPreviewSessionStore {
    async fn create(&self, record: PreviewSessionRecord) -> Result<(), PreviewError> {
        self.records
            .write()
            .await
            .insert((record.workspace_id, record.id), record);
        Ok(())
    }

    async fn replace(&self, record: PreviewSessionRecord) -> Result<(), PreviewError> {
        let mut records = self.records.write().await;
        let slot = records
            .get_mut(&(record.workspace_id, record.id))
            .ok_or(PreviewError::NotFound)?;
        *slot = record;
        Ok(())
    }

    async fn get(
        &self,
        workspace_id: Uuid,
        session_id: Uuid,
    ) -> Result<PreviewSessionRecord, PreviewError> {
        self.records
            .read()
            .await
            .get(&(workspace_id, session_id))
            .cloned()
            .ok_or(PreviewError::NotFound)
    }

    async fn expired(
        &self,
        workspace_id: Uuid,
        now: &str,
    ) -> Result<Vec<PreviewSessionRecord>, PreviewError> {
        let now = parse_time(now)?;
        Ok(self
            .records
            .read()
            .await
            .values()
            .filter(|record| record.workspace_id == workspace_id && !record.status.terminal())
            .filter(|record| parse_time(&record.expires_at).is_ok_and(|expiry| expiry <= now))
            .cloned()
            .collect())
    }
}

/// Why a Preview session exists.
///
/// A developer opens an interactive session from Studio. A deployment borrows
/// the same admission — tenant quota, plan capability, bounded lifetime,
/// verified artifact, recorded failure — to prove an artifact starts before
/// the deployment adopts its run, so a deployment never holds a process that
/// an interactive Preview would have been refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PreviewPurpose {
    Interactive,
    DeploymentHealth {
        deployment_id: Uuid,
        /// The secret-free binding set the deployment was validated with. It
        /// becomes the run's policy material, so the fingerprint pins it.
        binding_set: serde_json::Value,
    },
}

impl PreviewPurpose {
    fn required_scope(&self, entrypoint_id: Uuid) -> String {
        match self {
            Self::Interactive => format!("studio.preview:{entrypoint_id}"),
            Self::DeploymentHealth { deployment_id, .. } => {
                format!("studio.deployment:{deployment_id}")
            }
        }
    }

    fn policy_material(&self, record: &PreviewSessionRecord, scope: &str) -> serde_json::Value {
        match self {
            Self::Interactive => serde_json::json!({
                "environment_id": record.environment.environment_id,
                "limits": record.limits,
                "scope": scope,
            }),
            Self::DeploymentHealth { binding_set, .. } => binding_set.clone(),
        }
    }
}

/// Everything `start` needs beyond the caller's identity.
#[derive(Debug, Clone)]
pub struct PreviewStartRequest<'a> {
    pub snapshot: &'a StoredExecutionSnapshot,
    pub build: &'a PipelineBuildRecord,
    pub environment: PreviewEnvironmentProfile,
    pub limits: PreviewLimits,
    pub purpose: PreviewPurpose,
}

/// Admission and lifecycle facade shared by standalone and Enterprise hosts.
pub struct PreviewSessionManager {
    runs: Arc<LocalRunManager>,
    store: Arc<dyn PreviewSessionStore>,
    builds: Arc<dyn PipelineBuildStore>,
    active_runs: RwLock<HashMap<(Uuid, Uuid), Uuid>>,
    mutations: Mutex<()>,
}

/// Ownership of a `Starting` record while its target is launched.
///
/// A caller that stops polling `start` — the deployment health gate's timeout
/// drops the future — used to leave the record `Starting` with no process
/// behind it and nothing that would ever change it. Dropping this while
/// armed writes the failure instead.
struct AdmissionGuard {
    store: Arc<dyn PreviewSessionStore>,
    record: PreviewSessionRecord,
    armed: bool,
}

impl AdmissionGuard {
    fn arm(store: Arc<dyn PreviewSessionStore>, record: PreviewSessionRecord) -> Self {
        Self {
            store,
            record,
            armed: true,
        }
    }

    fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for AdmissionGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let store = self.store.clone();
        let mut record = self.record.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                record.status = PreviewStatus::Failed;
                record.finished_at = Some(chrono::Utc::now().to_rfc3339());
                record.failure =
                    Some("preview admission was abandoned before the target was ready".into());
                let _ = store.replace(record).await;
            });
        }
    }
}

impl PreviewSessionManager {
    pub fn new(
        runs: Arc<LocalRunManager>,
        store: Arc<dyn PreviewSessionStore>,
        builds: Arc<dyn PipelineBuildStore>,
    ) -> Self {
        Self {
            runs,
            store,
            builds,
            active_runs: RwLock::new(HashMap::new()),
            mutations: Mutex::new(()),
        }
    }

    /// The run manager this starts its agents in.
    pub fn runs(&self) -> &Arc<LocalRunManager> {
        &self.runs
    }

    /// Start a short-lived session from an exact successful build.
    ///
    /// Admission is the store's `create`: the Enterprise store serialises it
    /// per workspace and applies the tenant's quota and plan capabilities
    /// there, which is why a deployment health gate comes through here too.
    pub async fn start(
        &self,
        workspace: WorkspaceScope,
        actor_id: Uuid,
        request: PreviewStartRequest<'_>,
    ) -> Result<PreviewSessionRecord, PreviewError> {
        let PreviewStartRequest {
            snapshot,
            build,
            environment,
            limits,
            purpose,
        } = request;
        limits.validate()?;
        validate_build(workspace, snapshot, build)?;
        let manifest = snapshot
            .content
            .entrypoints
            .get(&build.entrypoint_id)
            .ok_or(PreviewError::InvalidBuild("entrypoint is absent".into()))?;
        if let Some((capability, reason)) = manifest.capabilities.iter().find_map(|(key, value)| {
            if let CapabilityResolution::Unsupported { reason } = value {
                Some((key, reason))
            } else {
                None
            }
        }) {
            return Err(PreviewError::TargetCapability(format!(
                "{capability}: {reason}"
            )));
        }
        // The artifact is read and checked before the session exists, so a
        // build whose output is missing or does not match its evidence costs
        // the tenant no admission.
        let native_binary = load_verified_native_binary(
            self.builds.as_ref(),
            workspace.id(),
            build,
            snapshot.target,
        )
        .await
        .map_err(|error| PreviewError::InvalidBuild(error.to_string()))?;
        let now = chrono::Utc::now();
        let evidence = build
            .evidence
            .as_ref()
            .expect("validated successful build evidence");
        let expires_in_seconds = limits.expires_in_seconds;
        let mut record = PreviewSessionRecord {
            id: Uuid::now_v7(),
            workspace_id: workspace.id(),
            project_id: snapshot.project_id,
            project_revision: snapshot.project_revision,
            snapshot_id: snapshot.id,
            snapshot_checksum: snapshot.snapshot_checksum.clone(),
            build_id: build.id,
            build_artifact_checksum: evidence.output.checksum_sha256.clone(),
            entrypoint_id: build.entrypoint_id,
            entrypoint_manifest_checksum: manifest.manifest_checksum.clone(),
            target: snapshot.target,
            environment,
            limits,
            binding_fingerprint: None,
            effective_policy_fingerprint: None,
            isolation: None,
            runtime_session_id: None,
            status: PreviewStatus::Starting,
            turn_count: 0,
            spent_cost_micros: 0,
            created_by: actor_id,
            created_at: now.to_rfc3339(),
            expires_at: (now
                + chrono::Duration::seconds(
                    i64::try_from(expires_in_seconds).expect("bounded preview expiry"),
                ))
            .to_rfc3339(),
            finished_at: None,
            failure: None,
            snapshot_pin_released: false,
        };
        self.store.create(record.clone()).await?;
        // From here until the outcome is written back this admission owns the
        // record; see `AdmissionGuard`.
        let admission = AdmissionGuard::arm(self.store.clone(), record.clone());
        let scope = purpose.required_scope(record.entrypoint_id);
        let policy_material = purpose.policy_material(&record, &scope);
        match self
            .runs
            .start_preview(
                workspace,
                actor_id.to_string(),
                snapshot,
                build,
                native_binary,
                crate::local_run::PreviewRunContext {
                    environment_id: record.environment.environment_id,
                    required_scope: scope,
                    policy_material,
                },
            )
            .await
        {
            Ok(run) => {
                // Preview owns the public id; the underlying protocol session
                // uses a separate id and is never accepted from a request.
                record.binding_fingerprint = Some(run.binding_fingerprint);
                record.effective_policy_fingerprint = Some(run.effective_policy_fingerprint);
                record.isolation = Some(run.isolation);
                record.runtime_session_id = Some(run.id);
                record.status = PreviewStatus::Ready;
                self.active_runs
                    .write()
                    .await
                    .insert((workspace.id(), record.id), run.id);
            }
            Err(error) => {
                record.status = PreviewStatus::Failed;
                record.finished_at = Some(chrono::Utc::now().to_rfc3339());
                record.failure = Some(error.to_string());
            }
        }
        admission.disarm();
        self.store.replace(record.clone()).await?;
        Ok(record)
    }

    /// Release a Ready session's run to the deployment that gated on it.
    ///
    /// The session proved what it was asked to and is complete. It no longer
    /// owns a run, so expiry and cleanup leave the deployment's process alone.
    pub async fn hand_over_run(
        &self,
        workspace: WorkspaceScope,
        session_id: Uuid,
    ) -> Result<Uuid, PreviewError> {
        let _mutation = self.mutations.lock().await;
        let mut record = self.store.get(workspace.id(), session_id).await?;
        if record.status != PreviewStatus::Ready {
            return Err(PreviewError::Policy(format!(
                "a {:?} session has no run to hand over",
                record.status
            )));
        }
        let run_id = self.live_run(workspace, session_id).await?;
        record.runtime_session_id = None;
        record.status = PreviewStatus::Completed;
        record.finished_at = Some(chrono::Utc::now().to_rfc3339());
        self.store.replace(record).await?;
        self.active_runs
            .write()
            .await
            .remove(&(workspace.id(), session_id));
        Ok(run_id)
    }

    pub async fn record(
        &self,
        workspace: WorkspaceScope,
        session_id: Uuid,
    ) -> Result<PreviewSessionRecord, PreviewError> {
        self.store.get(workspace.id(), session_id).await
    }

    pub async fn turn(
        &self,
        workspace: WorkspaceScope,
        session_id: Uuid,
        text: String,
    ) -> Result<PreviewSessionRecord, PreviewError> {
        if text.trim().is_empty() {
            return Err(PreviewError::Input("enter a message".into()));
        }
        let _mutation = self.mutations.lock().await;
        let record = self.record(workspace, session_id).await?;
        let mut record = self.expire_if_needed(workspace, record).await?;
        if record.status.terminal() {
            return Err(PreviewError::Terminal(record.status));
        }
        if record.turn_count >= record.limits.max_turns {
            return Err(PreviewError::Quota("Preview turn limit reached".into()));
        }
        if record.spent_cost_micros >= record.limits.max_cost_micros {
            return Err(PreviewError::Quota("Preview cost ceiling reached".into()));
        }
        let run_id = self.live_run(workspace, session_id).await?;
        record.status = PreviewStatus::Running;
        self.store.replace(record.clone()).await?;
        let result = self.runs.input(workspace, run_id, text).await;
        record.turn_count += 1;
        record.spent_cost_micros = estimate_spent_micros(
            &self
                .runs
                .evaluation_events(workspace, run_id)
                .await
                .unwrap_or_default(),
        );
        match result {
            Ok(run) => record.status = map_status(run.status),
            Err(error) => {
                record.status = PreviewStatus::Failed;
                record.failure = Some(error.to_string());
                record.finished_at = Some(chrono::Utc::now().to_rfc3339());
            }
        }
        if record.spent_cost_micros >= record.limits.max_cost_micros && !record.status.terminal() {
            let _ = self.runs.stop(workspace, run_id).await;
            record.status = PreviewStatus::Cancelled;
            record.failure = Some("Preview cost ceiling reached".into());
            record.finished_at = Some(chrono::Utc::now().to_rfc3339());
        }
        self.store.replace(record.clone()).await?;
        Ok(record)
    }

    pub async fn cancel(
        &self,
        workspace: WorkspaceScope,
        session_id: Uuid,
        reason: Option<String>,
    ) -> Result<PreviewSessionRecord, PreviewError> {
        let _mutation = self.mutations.lock().await;
        let record = self.record(workspace, session_id).await?;
        let mut record = self.expire_if_needed(workspace, record).await?;
        if record.status == PreviewStatus::Expired {
            return Err(PreviewError::Terminal(record.status));
        }
        let run_id = self.live_run(workspace, session_id).await?;
        self.runs.cancel(workspace, run_id, reason).await?;
        self.runs.stop(workspace, run_id).await?;
        record.status = PreviewStatus::Cancelled;
        record.finished_at = Some(chrono::Utc::now().to_rfc3339());
        self.store.replace(record.clone()).await?;
        Ok(record)
    }

    pub async fn stop(
        &self,
        workspace: WorkspaceScope,
        session_id: Uuid,
    ) -> Result<PreviewSessionRecord, PreviewError> {
        self.mutate_run(workspace, session_id, |runs, run_id| async move {
            runs.stop(workspace, run_id).await
        })
        .await
    }

    pub async fn interrupt_response(
        &self,
        workspace: WorkspaceScope,
        session_id: Uuid,
        interrupt_id: Uuid,
        response: serde_json::Value,
    ) -> Result<PreviewSessionRecord, PreviewError> {
        self.mutate_run(workspace, session_id, |runs, run_id| async move {
            runs.interrupt_response(workspace, run_id, interrupt_id, response)
                .await
        })
        .await
    }

    pub async fn resume(
        &self,
        workspace: WorkspaceScope,
        session_id: Uuid,
        checkpoint_id: Option<Uuid>,
    ) -> Result<PreviewSessionRecord, PreviewError> {
        self.mutate_run(workspace, session_id, |runs, run_id| async move {
            runs.resume(workspace, run_id, checkpoint_id).await
        })
        .await
    }

    pub async fn state(
        &self,
        workspace: WorkspaceScope,
        session_id: Uuid,
    ) -> Result<BTreeMap<String, serde_json::Value>, PreviewError> {
        self.record(workspace, session_id).await?;
        let run_id = self.active_run(workspace, session_id).await?;
        Ok(self.runs.state(workspace, run_id).await?)
    }

    pub async fn events(
        &self,
        workspace: WorkspaceScope,
        session_id: Uuid,
        after: u64,
    ) -> Result<Vec<TargetEvent>, PreviewError> {
        self.record(workspace, session_id).await?;
        let run_id = self.active_run(workspace, session_id).await?;
        Ok(self.runs.events(workspace, run_id, after).await?)
    }

    pub async fn cleanup_expired(
        &self,
        workspace: WorkspaceScope,
        now: &str,
    ) -> Result<Vec<Uuid>, PreviewError> {
        parse_time(now)?;
        let mut cleaned = Vec::new();
        for mut record in self.store.expired(workspace.id(), now).await? {
            if let Ok(run_id) = self.active_run(workspace, record.id).await {
                let _ = self.runs.stop(workspace, run_id).await;
            }
            record.status = PreviewStatus::Expired;
            record.finished_at = Some(now.into());
            self.store.replace(record.clone()).await?;
            cleaned.push(record.id);
        }
        Ok(cleaned)
    }

    /// Idempotently claim responsibility for releasing the snapshot pin. The
    /// API performs the actual snapshot-store decrement after this succeeds.
    pub async fn release_snapshot_pin(
        &self,
        workspace: WorkspaceScope,
        session_id: Uuid,
    ) -> Result<bool, PreviewError> {
        let _mutation = self.mutations.lock().await;
        let mut record = self.store.get(workspace.id(), session_id).await?;
        if record.snapshot_pin_released {
            return Ok(false);
        }
        record.snapshot_pin_released = true;
        self.store.replace(record).await?;
        Ok(true)
    }

    async fn mutate_run<F, Fut>(
        &self,
        workspace: WorkspaceScope,
        session_id: Uuid,
        action: F,
    ) -> Result<PreviewSessionRecord, PreviewError>
    where
        F: FnOnce(Arc<LocalRunManager>, Uuid) -> Fut,
        Fut: std::future::Future<Output = Result<LocalRunRecord, LocalRunError>>,
    {
        let _mutation = self.mutations.lock().await;
        let record = self.record(workspace, session_id).await?;
        let mut record = self.expire_if_needed(workspace, record).await?;
        if record.status == PreviewStatus::Expired {
            return Err(PreviewError::Terminal(record.status));
        }
        let run_id = self.live_run(workspace, session_id).await?;
        let run = action(self.runs.clone(), run_id).await?;
        record.status = map_status(run.status);
        if record.status.terminal() {
            record.finished_at = Some(chrono::Utc::now().to_rfc3339());
        }
        self.store.replace(record.clone()).await?;
        Ok(record)
    }

    async fn expire_if_needed(
        &self,
        workspace: WorkspaceScope,
        mut record: PreviewSessionRecord,
    ) -> Result<PreviewSessionRecord, PreviewError> {
        if !record.status.terminal() && parse_time(&record.expires_at)? <= chrono::Utc::now() {
            if let Ok(run_id) = self.active_run(workspace, record.id).await {
                let _ = self.runs.stop(workspace, run_id).await;
            }
            record.status = PreviewStatus::Expired;
            record.finished_at = Some(chrono::Utc::now().to_rfc3339());
            self.store.replace(record.clone()).await?;
        }
        Ok(record)
    }

    async fn active_run(
        &self,
        workspace: WorkspaceScope,
        session_id: Uuid,
    ) -> Result<Uuid, PreviewError> {
        if let Some(run_id) = self
            .active_runs
            .read()
            .await
            .get(&(workspace.id(), session_id))
            .copied()
        {
            return Ok(run_id);
        }
        self.store
            .get(workspace.id(), session_id)
            .await?
            .runtime_session_id
            .ok_or(PreviewError::WorkerUnavailable)
    }

    async fn live_run(
        &self,
        workspace: WorkspaceScope,
        session_id: Uuid,
    ) -> Result<Uuid, PreviewError> {
        self.record(workspace, session_id).await?;
        self.active_runs
            .read()
            .await
            .get(&(workspace.id(), session_id))
            .copied()
            .ok_or(PreviewError::WorkerUnavailable)
    }
}

fn validate_build(
    workspace: WorkspaceScope,
    snapshot: &StoredExecutionSnapshot,
    build: &PipelineBuildRecord,
) -> Result<(), PreviewError> {
    if build.workspace_id != workspace.id()
        || snapshot.workspace_id != workspace.id()
        || build.snapshot_id != snapshot.id
        || build.snapshot_checksum != snapshot.snapshot_checksum
    {
        return Err(PreviewError::NotFound);
    }
    let evidence = build
        .evidence
        .as_ref()
        .ok_or_else(|| PreviewError::InvalidBuild("build has no evidence".into()))?;
    if build.status != PipelineBuildStatus::Succeeded
        || !evidence.tests_passed
        || !evidence.protocol_smoke.passed()
    {
        return Err(PreviewError::InvalidBuild(
            "Preview requires a successful conformant build".into(),
        ));
    }
    Ok(())
}

fn map_status(status: LocalRunStatus) -> PreviewStatus {
    match status {
        LocalRunStatus::Starting => PreviewStatus::Starting,
        LocalRunStatus::Ready => PreviewStatus::Ready,
        LocalRunStatus::Running => PreviewStatus::Running,
        LocalRunStatus::Completed => PreviewStatus::Completed,
        LocalRunStatus::Cancelled => PreviewStatus::Cancelled,
        LocalRunStatus::Failed => PreviewStatus::Failed,
        LocalRunStatus::Stopped => PreviewStatus::Stopped,
    }
}

fn estimate_spent_micros(events: &[TargetEvent]) -> u64 {
    events
        .iter()
        .filter_map(|event| match &event.event {
            TargetEventKind::Trace { value }
                if value.get("phase")?.as_str()? == "turn_completed" =>
            {
                value.get("usage")?.get("total_tokens")?.as_u64()
            }
            _ => None,
        })
        // Conservative ceiling of $20 / million tokens until Sprint 18's
        // provider price catalog supplies exact model-specific accounting.
        .sum::<u64>()
        .saturating_mul(20)
}

fn parse_time(value: &str) -> Result<chrono::DateTime<chrono::Utc>, PreviewError> {
    chrono::DateTime::parse_from_rfc3339(value)
        .map(|time| time.with_timezone(&chrono::Utc))
        .map_err(|_| PreviewError::Policy("timestamp must be RFC 3339".into()))
}

/// Stable Preview failures safe for the API to classify.
#[derive(Debug, thiserror::Error)]
pub enum PreviewError {
    #[error("preview_not_found")]
    NotFound,
    #[error("preview_build_invalid: {0}")]
    InvalidBuild(String),
    #[error("preview_target_capability_unsupported: {0}")]
    TargetCapability(String),
    #[error("preview_policy_invalid: {0}")]
    Policy(String),
    #[error("preview_quota_exceeded: {0}")]
    Quota(String),
    #[error("preview_entitlement_required: {0}")]
    Entitlement(String),
    #[error("preview_input_invalid: {0}")]
    Input(String),
    #[error("preview_session_terminal: {0:?}")]
    Terminal(PreviewStatus),
    #[error("preview_worker_unavailable")]
    WorkerUnavailable,
    #[error(transparent)]
    Run(#[from] LocalRunError),
    #[error("preview_store_failed: {0}")]
    Store(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_are_bounded() {
        assert!(PreviewLimits::default().validate().is_ok());
        assert!(PreviewLimits::deployment_health().validate().is_ok());
        assert!(
            PreviewLimits {
                max_turns: 0,
                ..PreviewLimits::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            PreviewLimits {
                expires_in_seconds: 3_601,
                ..PreviewLimits::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            PreviewLimits {
                max_cost_micros: 0,
                ..PreviewLimits::default()
            }
            .validate()
            .is_err()
        );
    }

    /// A deployment's gate is scoped to the deployment, an interactive
    /// session to its entrypoint; the vault resolver sees the difference.
    #[test]
    fn purpose_decides_the_scope_a_run_is_resolved_under() {
        let entrypoint_id = Uuid::now_v7();
        let deployment_id = Uuid::now_v7();
        assert_eq!(
            PreviewPurpose::Interactive.required_scope(entrypoint_id),
            format!("studio.preview:{entrypoint_id}")
        );
        assert_eq!(
            PreviewPurpose::DeploymentHealth {
                deployment_id,
                binding_set: serde_json::json!({"fingerprint": "abc"}),
            }
            .required_scope(entrypoint_id),
            format!("studio.deployment:{deployment_id}")
        );
    }

    #[test]
    fn cost_estimate_uses_normalized_private_usage() {
        let session_id = Uuid::now_v7();
        let events = [125_u64, 75]
            .into_iter()
            .enumerate()
            .map(|(index, total_tokens)| {
                TargetEvent::session(
                    session_id,
                    index as u64 + 1,
                    TargetEventKind::Trace {
                        value: serde_json::json!({
                            "phase": "turn_completed",
                            "usage": {"total_tokens": total_tokens}
                        }),
                    },
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(estimate_spent_micros(&events), 4_000);
    }

    #[tokio::test]
    async fn memory_store_hides_cross_workspace_records() {
        let store = MemoryPreviewSessionStore::default();
        let workspace = Uuid::now_v7();
        let other = Uuid::now_v7();
        let checksum = Sha256Digest::new("a".repeat(64)).unwrap();
        let record = PreviewSessionRecord {
            id: Uuid::now_v7(),
            workspace_id: workspace,
            project_id: Uuid::now_v7(),
            project_revision: 1,
            snapshot_id: Uuid::now_v7(),
            snapshot_checksum: checksum.clone(),
            build_id: Uuid::now_v7(),
            build_artifact_checksum: checksum.clone(),
            entrypoint_id: Uuid::now_v7(),
            entrypoint_manifest_checksum: checksum,
            target: adk_studio_core::SnapshotTarget::Native,
            environment: PreviewEnvironmentProfile::default(),
            limits: PreviewLimits::default(),
            binding_fingerprint: None,
            effective_policy_fingerprint: None,
            isolation: None,
            runtime_session_id: None,
            status: PreviewStatus::Starting,
            turn_count: 0,
            spent_cost_micros: 0,
            created_by: Uuid::now_v7(),
            created_at: chrono::Utc::now().to_rfc3339(),
            expires_at: (chrono::Utc::now() + chrono::Duration::minutes(5)).to_rfc3339(),
            finished_at: None,
            failure: None,
            snapshot_pin_released: false,
        };
        store.create(record.clone()).await.unwrap();
        assert!(matches!(
            store.get(other, record.id).await,
            Err(PreviewError::NotFound)
        ));
    }
}
