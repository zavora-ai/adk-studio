//! Stable public entrypoint contracts and authored activations.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Stable public contract around an agent, workflow, or team.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntrypointDefinition {
    pub id: Uuid,
    pub key: StableKey,
    pub name: String,
    pub description: Option<String>,
    pub runnable: RunnableRef,
    pub interface: EntrypointInterface,
    pub activations: Vec<ActivationDefinition>,
    pub invocation: InvocationPolicy,
    pub session: SessionPolicy,
    pub protocol_requirements: Vec<ProtocolRequirement>,
    /// First messages a person might send, offered as suggestions wherever
    /// someone talks to this entrypoint. Not part of what runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub starters: Vec<String>,
}

/// Input, output, error, and validation behavior at the public boundary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntrypointInterface {
    pub input: ContentContract,
    pub output: ContentContract,
    pub errors: ErrorContract,
    pub validation: InterfaceValidationPolicy,
}

/// ADK content modalities and streaming contract.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContentContract {
    pub modalities: BTreeSet<ContentModality>,
    pub mime_types: BTreeSet<String>,
    pub structured_schema: Option<JsonSchema>,
    pub stream: StreamContract,
    pub max_payload_bytes: Option<u64>,
}

/// Public content modality.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentModality {
    Text,
    Structured,
    InlineMedia,
    ArtifactReference,
    Audio,
    Video,
}

/// Public response streaming behavior.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamContract {
    pub final_value: bool,
    pub output_chunks: bool,
    pub bidirectional_media: bool,
}

/// Stable public error codes and protocol mappings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ErrorContract {
    pub errors: BTreeMap<StableKey, PublicErrorDefinition>,
}

/// One public failure outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicErrorDefinition {
    pub retryable: bool,
    pub terminal: bool,
    pub allows_partial_output: bool,
    pub protocol_codes: BTreeMap<String, String>,
}

/// Input rejection and output validation behavior.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterfaceValidationPolicy {
    pub reject_invalid_input: bool,
    pub output_failure: OutputValidationFailure,
    pub coercion_adapter: Option<ExtensionRef>,
}

/// Output schema failure handling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputValidationFailure {
    Fail,
    Retry,
}

/// One named activation requirement; deployment provides infrastructure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivationDefinition {
    pub id: Uuid,
    pub key: StableKey,
    pub kind: ActivationKind,
}

/// Authorable activation semantics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum ActivationKind {
    Manual { mode: ManualMode },
    Api,
    Webhook(WebhookActivationRequirement),
    Schedule(ScheduleActivationRequirement),
    Event(EventActivationRequirement),
    FileWatch(FileWatchActivationRequirement),
    Realtime(RealtimeActivationRequirement),
}

/// Manual invocation interaction style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManualMode {
    SingleTurn,
    Conversation,
}

/// Webhook method, mapping, and verification requirements.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebhookActivationRequirement {
    pub method: String,
    pub payload_mapping: BTreeMap<String, String>,
    pub verification: Option<CredentialRequirementRef>,
}

/// Cron/timezone schedule requirement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleActivationRequirement {
    pub cron: String,
    pub timezone: String,
}

/// Event-bus event and filter requirement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventActivationRequirement {
    pub event_type: String,
    pub filter: Option<JsonValue>,
    pub delivery: DeliveryPolicy,
}

/// File watch semantics without a deployment filesystem path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileWatchActivationRequirement {
    pub pattern: String,
    pub recursive: bool,
}

/// Realtime transport capabilities required by an activation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RealtimeActivationRequirement {
    pub protocols: BTreeSet<String>,
    pub bidirectional: bool,
}

/// External delivery retries and duplicate handling.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeliveryPolicy {
    pub retry: RetryPolicy,
    pub deduplicate: bool,
}

/// Authorable invocation defaults and ceilings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InvocationPolicy {
    pub allowed_streaming: BTreeSet<InvocationStreamingMode>,
    pub default_streaming: InvocationStreamingMode,
    pub confirmation: ConfirmationPolicy,
    pub history_load_ceiling: Option<u32>,
    pub max_concurrent_tools: u32,
    pub queue_capacity: u32,
    pub provider_caching: ProviderCachingPolicy,
    pub max_transfer_depth: u32,
    pub turn_timeout: DurationSpec,
    pub max_cost_micros: Option<u64>,
    pub max_tokens: Option<u64>,
    pub compaction: ContextCompactionPolicy,
}

/// Invocation stream selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InvocationStreamingMode {
    None,
    Events,
    Tokens,
    Bidirectional,
}

/// Automatic provider prompt-cache behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderCachingPolicy {
    Disabled,
    Automatic,
    Required,
}

/// Cross-turn context compaction policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum ContextCompactionPolicy {
    None,
    SlidingWindow { max_messages: u32 },
    Summarize { max_tokens: u32 },
}

/// Session lifecycle, ownership, concurrency, and continuation requirements.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionPolicy {
    pub lifecycle: SessionLifecycle,
    pub owner: SessionOwner,
    pub key_policy: SessionKeyPolicy,
    pub ttl: Option<DurationSpec>,
    pub retain_events: bool,
    pub concurrency: ConcurrentTurnPolicy,
    pub checkpoint_required: bool,
    pub interrupt_required: bool,
    pub resume_required: bool,
    pub cross_turn_continuation: bool,
    pub child_isolation: ChildIsolationPolicy,
}

/// Session persistence class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionLifecycle {
    Stateless,
    Ephemeral,
    Durable,
}

/// Identity class that owns a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionOwner {
    PlatformUser,
    ExternalSubject,
    SystemTrigger,
}

/// Session key source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKeyPolicy {
    ServerGenerated,
    ValidatedCallerProvided,
}

/// Concurrent turn behavior for one session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConcurrentTurnPolicy {
    Reject,
    Queue,
    CancelPrevious,
}

/// Isolation of delegated/team child sessions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChildIsolationPolicy {
    pub sessions: bool,
    pub memory: bool,
    pub artifacts: bool,
}

/// Protocol exposure requirement resolved by a runtime target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolRequirement {
    pub protocol: StableKey,
    pub version: String,
    pub capabilities: BTreeSet<String>,
}
