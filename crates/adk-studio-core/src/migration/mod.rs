//! Deterministic, no-write import previews for legacy Studio formats.

mod studio_next;
mod v1;

use crate::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

pub use studio_next::preview_studio_next;
pub use v1::preview_v1;

/// Legacy source format being inspected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportSourceKind {
    StudioV1,
    StudioNext,
}

/// Options that can affect a deterministic import preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ImportOptions {
    /// Preserve the complete parsed source as a report attachment.
    pub archive_source: bool,
}

/// Source field mapped without semantic change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MappedField {
    pub source_path: String,
    pub target_path: String,
}

/// Source field deliberately transformed into a different canonical shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransformedField {
    pub source_path: String,
    pub target_path: String,
    pub transformation: String,
}

/// Stable migration warning or blocker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationIssue {
    pub code: String,
    pub source_path: String,
    pub message: String,
}

/// Archived parsed source retained when semantics cannot be mapped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchivedSourceAttachment {
    pub media_type: String,
    pub checksum: Sha256Digest,
    pub content: Value,
}

/// Field-level explanation of an import preview.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MigrationReport {
    pub source_kind: ImportSourceKind,
    pub source_version: String,
    pub mapped_fields: Vec<MappedField>,
    pub transformed_fields: Vec<TransformedField>,
    pub warnings: Vec<MigrationIssue>,
    pub blockers: Vec<MigrationIssue>,
    pub attachments: Vec<ArchivedSourceAttachment>,
}

impl MigrationReport {
    /// Whether the preview has no blocker and may proceed to a later write API.
    pub fn can_commit(&self) -> bool {
        self.blockers.is_empty()
    }
}

/// Read-only result of converting one legacy document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportPreview {
    pub bundle: StudioProjectBundle,
    pub report: MigrationReport,
}

/// Failure to parse the source format at all.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    /// Input is not valid JSON.
    #[error("import_json_invalid: {0}")]
    InvalidJson(#[from] serde_json::Error),
    /// Required outer source fields are absent or invalid.
    #[error("import_shape_invalid: {0}")]
    InvalidShape(String),
}

#[derive(Debug)]
struct ReportBuilder {
    source_kind: ImportSourceKind,
    source_version: String,
    source: Value,
    uncovered: BTreeSet<String>,
    mapped: BTreeMap<String, MappedField>,
    transformed: BTreeMap<String, TransformedField>,
    warnings: BTreeMap<(String, String), MigrationIssue>,
    blockers: BTreeMap<(String, String), MigrationIssue>,
}

impl ReportBuilder {
    fn new(source_kind: ImportSourceKind, source_version: String, source: Value) -> Self {
        let mut uncovered = BTreeSet::new();
        collect_leaf_paths("$", &source, &mut uncovered);
        Self {
            source_kind,
            source_version,
            source,
            uncovered,
            mapped: BTreeMap::new(),
            transformed: BTreeMap::new(),
            warnings: BTreeMap::new(),
            blockers: BTreeMap::new(),
        }
    }

    fn mapped(&mut self, source: impl Into<String>, target: impl Into<String>) {
        let source = source.into();
        self.cover(&source);
        self.mapped.insert(
            source.clone(),
            MappedField {
                source_path: source,
                target_path: target.into(),
            },
        );
    }

    fn transformed(
        &mut self,
        source: impl Into<String>,
        target: impl Into<String>,
        transformation: impl Into<String>,
    ) {
        let source = source.into();
        self.cover(&source);
        self.transformed.insert(
            source.clone(),
            TransformedField {
                source_path: source,
                target_path: target.into(),
                transformation: transformation.into(),
            },
        );
    }

    fn warning(
        &mut self,
        code: impl Into<String>,
        source: impl Into<String>,
        message: impl Into<String>,
    ) {
        let code = code.into();
        let source = source.into();
        self.warnings.insert(
            (source.clone(), code.clone()),
            MigrationIssue {
                code,
                source_path: source,
                message: message.into(),
            },
        );
    }

    fn blocker(
        &mut self,
        code: impl Into<String>,
        source: impl Into<String>,
        message: impl Into<String>,
    ) {
        let code = code.into();
        let source = source.into();
        self.cover(&source);
        self.blockers.insert(
            (source.clone(), code.clone()),
            MigrationIssue {
                code,
                source_path: source,
                message: message.into(),
            },
        );
    }

    fn finish(mut self, options: &ImportOptions, bundle: &StudioProjectBundle) -> MigrationReport {
        for source in std::mem::take(&mut self.uncovered) {
            self.blocker(
                "migration.unmapped_executable_field",
                source.clone(),
                "the canonical importer has no reviewed semantic mapping for this source field",
            );
        }
        for finding in validate_bundle(bundle)
            .into_iter()
            .filter(|finding| finding.severity == ValidationSeverity::Error)
        {
            self.blocker(
                format!("canonical.{}", finding.code),
                finding.path,
                finding.message,
            );
        }

        let attachments = if options.archive_source || !self.blockers.is_empty() {
            let bytes = serde_json::to_vec(&self.source).expect("parsed JSON serializes");
            vec![ArchivedSourceAttachment {
                media_type: "application/json".into(),
                checksum: Sha256Digest::new(hex::encode(Sha256::digest(bytes)))
                    .expect("SHA-256 format"),
                content: self.source,
            }]
        } else {
            vec![]
        };
        MigrationReport {
            source_kind: self.source_kind,
            source_version: self.source_version,
            mapped_fields: self.mapped.into_values().collect(),
            transformed_fields: self.transformed.into_values().collect(),
            warnings: self.warnings.into_values().collect(),
            blockers: self.blockers.into_values().collect(),
            attachments,
        }
    }

    fn cover(&mut self, prefix: &str) {
        self.uncovered
            .retain(|path| path != prefix && !path.starts_with(&format!("{prefix}.")));
    }
}

fn collect_leaf_paths(path: &str, value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(values) if !values.is_empty() => {
            for (key, value) in values {
                collect_leaf_paths(&format!("{path}.{key}"), value, out);
            }
        }
        Value::Array(values) if !values.is_empty() => {
            for (index, value) in values.iter().enumerate() {
                collect_leaf_paths(&format!("{path}.{index}"), value, out);
            }
        }
        _ => {
            out.insert(path.to_string());
        }
    }
}

fn deterministic_id(project_id: Uuid, namespace: &str, source_key: &str) -> Uuid {
    let digest = Sha256::digest(format!("{project_id}:{namespace}:{source_key}").as_bytes());
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}

fn source_project_id(source: &Value, kind: ImportSourceKind) -> Uuid {
    source
        .get("id")
        .and_then(Value::as_str)
        .and_then(|value| Uuid::parse_str(value).ok())
        .unwrap_or_else(|| {
            let digest = Sha256::digest(
                format!(
                    "{:?}:{}",
                    kind,
                    serde_json::to_string(source).expect("parsed JSON serializes")
                )
                .as_bytes(),
            );
            let mut bytes = [0_u8; 16];
            bytes.copy_from_slice(&digest[..16]);
            bytes[6] = (bytes[6] & 0x0f) | 0x80;
            bytes[8] = (bytes[8] & 0x3f) | 0x80;
            Uuid::from_bytes(bytes)
        })
}

fn provider_for_model(model: &str) -> &'static str {
    if model.starts_with("gpt-") || model.starts_with("o1") || model.starts_with("o3") {
        "openai"
    } else if model.starts_with("claude") {
        "anthropic"
    } else {
        "gemini"
    }
}

fn model_requirement(model: &str) -> ModelRequirement {
    let provider = provider_for_model(model);
    ModelRequirement {
        provider: StableKey::new(provider).expect("static provider key"),
        model: model.to_string(),
        credential: Some(CredentialRequirementRef {
            key: StableKey::new(format!("{provider}_key")).expect("static credential key"),
        }),
    }
}

fn ensure_model_credential(document: &mut StudioProjectDocument, model: &ModelRequirement) {
    let Some(reference) = &model.credential else {
        return;
    };
    document
        .credential_requirements
        .entry(reference.key.clone())
        .or_insert_with(|| CredentialRequirement {
            key: reference.key.clone(),
            description: format!("{} model provider credential", model.provider),
            format: CredentialFormat::ApiKey,
            required: true,
            allowed_scopes: BTreeSet::new(),
        });
}

fn default_model_core(model: ModelRequirement, instruction: String) -> ModelAgentCore {
    ModelAgentCore {
        model,
        prompt: PromptPolicy {
            instruction: InstructionBinding::Static(instruction),
            global_instruction: None,
        },
        history: HistoryPolicy::Full,
        tools: vec![],
        toolsets: vec![],
        delegates: vec![],
        generation: GenerationConfig::default(),
        limits: ModelLoopLimits {
            max_iterations: 10,
            tool_timeout: DurationSpec { millis: 30_000 },
        },
        tool_reliability: ToolReliabilityPolicy {
            confirmation: ConfirmationPolicy::Never,
            default_retry: RetryPolicy::default(),
            per_tool_retry: BTreeMap::new(),
            circuit_breaker_threshold: None,
        },
        transfer_policy: TransferPolicy::default(),
        guardrails: GuardrailPolicy::default(),
        plugins: vec![],
    }
}

fn empty_layout(project_id: Uuid) -> ProjectLayoutDocument {
    ProjectLayoutDocument {
        schema_version: SchemaVersion::CURRENT,
        project_id,
        canvases: BTreeMap::new(),
        editor: EditorLayout::default(),
        extensions: BTreeMap::new(),
    }
}

fn default_entrypoint(
    project_id: Uuid,
    source_key: &str,
    name: String,
    runnable: RunnableRef,
    activations: Vec<ActivationDefinition>,
) -> EntrypointDefinition {
    let content = ContentContract {
        modalities: BTreeSet::from([ContentModality::Text]),
        mime_types: BTreeSet::from(["text/plain".to_string()]),
        structured_schema: None,
        stream: StreamContract {
            final_value: true,
            output_chunks: true,
            bidirectional_media: false,
        },
        max_payload_bytes: None,
    };
    EntrypointDefinition {
        id: deterministic_id(project_id, "entrypoint", source_key),
        key: StableKey::new(source_key)
            .unwrap_or_else(|_| StableKey::new("main").expect("static fallback entrypoint key")),
        name,
        description: None,
        runnable,
        interface: EntrypointInterface {
            input: content.clone(),
            output: content,
            errors: ErrorContract::default(),
            validation: InterfaceValidationPolicy {
                reject_invalid_input: false,
                output_failure: OutputValidationFailure::Fail,
                coercion_adapter: None,
            },
        },
        activations,
        invocation: InvocationPolicy {
            allowed_streaming: BTreeSet::from([InvocationStreamingMode::Events]),
            default_streaming: InvocationStreamingMode::Events,
            confirmation: ConfirmationPolicy::Never,
            history_load_ceiling: None,
            max_concurrent_tools: 1,
            queue_capacity: 8,
            provider_caching: ProviderCachingPolicy::Automatic,
            max_transfer_depth: 8,
            turn_timeout: DurationSpec { millis: 60_000 },
            max_cost_micros: None,
            max_tokens: None,
            compaction: ContextCompactionPolicy::None,
        },
        session: SessionPolicy {
            lifecycle: SessionLifecycle::Ephemeral,
            owner: SessionOwner::PlatformUser,
            key_policy: SessionKeyPolicy::ServerGenerated,
            ttl: None,
            retain_events: true,
            concurrency: ConcurrentTurnPolicy::Queue,
            checkpoint_required: false,
            interrupt_required: false,
            resume_required: false,
            cross_turn_continuation: true,
            child_isolation: ChildIsolationPolicy {
                sessions: true,
                memory: true,
                artifacts: true,
            },
        },
        protocol_requirements: vec![],
        starters: Vec::new(),
    }
}

fn manual_activation(project_id: Uuid, source_key: &str) -> ActivationDefinition {
    ActivationDefinition {
        id: deterministic_id(project_id, "activation", source_key),
        key: StableKey::new("manual").expect("static activation key"),
        kind: ActivationKind::Manual {
            mode: ManualMode::Conversation,
        },
    }
}
