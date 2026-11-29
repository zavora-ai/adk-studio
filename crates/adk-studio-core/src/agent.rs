//! Canonical agent definitions covering the published ADK-Rust v2 kinds.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Serializable definition of one executable ADK agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentDefinition {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub interface: AgentInterfaceContract,
    pub spec: AgentSpec,
    pub skills: SkillPolicy,
    pub hooks: AgentHooks,
    pub execution_requirements: AgentExecutionRequirements,
    pub annotations: BTreeMap<String, String>,
}

/// Closed declarative agent kinds supported by the canonical v1 schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum AgentSpec {
    Llm(LlmAgentSpec),
    CodeAct(CodeActAgentSpec),
    Realtime(RealtimeAgentSpec),
    Sequential(SequentialAgentSpec),
    Parallel(ParallelAgentSpec),
    Loop(LoopAgentSpec),
    Conditional(ConditionalAgentSpec),
    LlmConditional(LlmConditionalAgentSpec),
    Custom(CustomAgentSpec),
    Remote(RemoteAgentSpec),
}

/// Derived kind used for indexing without storing a second discriminator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    Llm,
    CodeAct,
    Realtime,
    Sequential,
    Parallel,
    Loop,
    Conditional,
    LlmConditional,
    Custom,
    Remote,
}

impl AgentSpec {
    /// Derive the kind from the tagged specification.
    pub fn kind(&self) -> AgentKind {
        match self {
            Self::Llm(_) => AgentKind::Llm,
            Self::CodeAct(_) => AgentKind::CodeAct,
            Self::Realtime(_) => AgentKind::Realtime,
            Self::Sequential(_) => AgentKind::Sequential,
            Self::Parallel(_) => AgentKind::Parallel,
            Self::Loop(_) => AgentKind::Loop,
            Self::Conditional(_) => AgentKind::Conditional,
            Self::LlmConditional(_) => AgentKind::LlmConditional,
            Self::Custom(_) => AgentKind::Custom,
            Self::Remote(_) => AgentKind::Remote,
        }
    }
}

/// Agent input/output and state-access contract.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct AgentInterfaceContract {
    pub input_schema: Option<JsonSchema>,
    pub output_schema: Option<JsonSchema>,
    pub output_key: Option<String>,
    pub output_validation_retries: u32,
    pub state: StateAccessContract,
}

/// State channels an agent may read or write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct StateAccessContract {
    pub read: BTreeSet<String>,
    pub write: BTreeSet<String>,
}

/// Ordinary model/tool/delegation loop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmAgentSpec {
    pub core: ModelAgentCore,
    pub tool_execution_strategy: ToolExecutionStrategy,
    pub sandbox: Option<SandboxRequirement>,
}

/// Model-produced code executed by a declared runtime.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CodeActAgentSpec {
    pub core: ModelAgentCore,
    pub code_runtime: CodeRuntimeRequirement,
    pub max_error_chars: usize,
}

/// Shared configuration for LLM and CodeAct loops.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelAgentCore {
    pub model: ModelRequirement,
    pub prompt: PromptPolicy,
    pub history: HistoryPolicy,
    pub tools: Vec<ToolRef>,
    pub toolsets: Vec<ToolsetRef>,
    pub delegates: Vec<RunnableRef>,
    pub generation: GenerationConfig,
    pub limits: ModelLoopLimits,
    pub tool_reliability: ToolReliabilityPolicy,
    pub transfer_policy: TransferPolicy,
    pub guardrails: GuardrailPolicy,
    pub plugins: Vec<PluginRef>,
}

/// Realtime audio/text agent configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RealtimeAgentSpec {
    pub model: RealtimeModelRequirement,
    pub prompt: PromptPolicy,
    pub voice: Option<String>,
    pub modalities: BTreeSet<RealtimeModality>,
    pub vad: Option<VoiceActivityDetectionPolicy>,
    pub tools: Vec<ToolRef>,
    pub toolsets: Vec<ToolsetRef>,
    pub delegates: Vec<RunnableRef>,
    pub media: RealtimeMediaPolicy,
    pub provider_extensions: BTreeMap<String, JsonValue>,
}

/// Ordered runnable composition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SequentialAgentSpec {
    pub members: Vec<RunnableRef>,
}

/// Concurrent runnable composition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParallelAgentSpec {
    pub members: Vec<RunnableRef>,
    pub shared_state: SharedStatePolicy,
}

/// Bounded repeated runnable composition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoopAgentSpec {
    pub members: Vec<RunnableRef>,
    pub max_iterations: u32,
}

/// Deterministic two-way conditional composition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConditionalAgentSpec {
    pub condition: ConditionSpec,
    pub if_true: RunnableRef,
    pub if_false: Option<RunnableRef>,
}

/// Model-classified multi-way routing agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmConditionalAgentSpec {
    pub model: ModelRequirement,
    pub instruction: InstructionBinding,
    pub routes: BTreeMap<String, RunnableRef>,
    pub default_route: Option<RunnableRef>,
}

/// Versioned authored Agent implementation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomAgentSpec {
    pub source: SourceRef,
    pub handler_export: String,
    pub sub_agents: Vec<RunnableRef>,
}

/// Protocol used by a remote agent adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteAgentProtocol {
    A2a,
    Acp,
    Awp,
    Custom,
}

/// Declared remote behavior required before a target can bind an adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteCapabilityContract {
    pub streaming: bool,
    pub sessions: bool,
    pub input_modalities: BTreeSet<String>,
    pub output_modalities: BTreeSet<String>,
}

/// Remote agent endpoint and resilience contract.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteAgentSpec {
    pub protocol: RemoteAgentProtocol,
    pub endpoint: EndpointRequirement,
    pub auth: Option<CredentialRequirementRef>,
    pub streaming: Option<bool>,
    pub capability_contract: RemoteCapabilityContract,
    pub timeout: DurationSpec,
    pub retry: RetryPolicy,
}

/// Local and global prompt sources.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptPolicy {
    pub instruction: InstructionBinding,
    pub global_instruction: Option<InstructionBinding>,
}

/// Conversation history supplied to a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryPolicy {
    None,
    CurrentTurn,
    Full,
    Window { max_messages: u32 },
}

/// Provider-neutral model generation settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct GenerationConfig {
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub top_k: Option<u32>,
    pub frequency_penalty: Option<f32>,
    pub presence_penalty: Option<f32>,
    pub max_output_tokens: Option<u32>,
    pub seed: Option<u64>,
    pub top_logprobs: Option<u32>,
    pub stop_sequences: Vec<String>,
    pub cached_content: Option<String>,
    pub provider_extensions: BTreeMap<String, JsonValue>,
}

/// Model-loop execution ceilings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelLoopLimits {
    pub max_iterations: u32,
    pub tool_timeout: DurationSpec,
}

/// Sequential, parallel, or runtime-selected tool dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolExecutionStrategy {
    Sequential,
    Parallel,
    Auto,
}

/// Confirmation and retry settings for model tool calls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolReliabilityPolicy {
    pub confirmation: ConfirmationPolicy,
    pub default_retry: RetryPolicy,
    pub per_tool_retry: BTreeMap<Uuid, RetryPolicy>,
    pub circuit_breaker_threshold: Option<u32>,
}

/// Authorable confirmation requirement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "tools", rename_all = "snake_case")]
pub enum ConfirmationPolicy {
    Never,
    Always,
    Selected(BTreeSet<Uuid>),
}

/// Parent/peer transfer permissions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TransferPolicy {
    pub allow_parent: bool,
    pub allowed_peers: BTreeSet<Uuid>,
}

/// Input and output guardrails attached to a model loop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct GuardrailPolicy {
    pub input: Vec<GuardrailRef>,
    pub output: Vec<GuardrailRef>,
}

/// Skill selection and injection limits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SkillPolicy {
    pub skills: Vec<Uuid>,
    pub selection: SkillSelectionPolicy,
    pub max_injected_tokens: Option<u32>,
}

/// How pinned skills enter the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SkillSelectionPolicy {
    All,
    #[default]
    Relevant,
    Explicit,
}

/// Extension hooks available around agent/model/tool execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AgentHooks {
    pub before_agent: Option<ExtensionRef>,
    pub after_agent: Option<ExtensionRef>,
    pub before_model: Option<ExtensionRef>,
    pub after_model: Option<ExtensionRef>,
    pub before_tool: Option<ExtensionRef>,
    pub after_tool: Option<ExtensionRef>,
    pub after_tool_full: Option<ExtensionRef>,
    pub on_tool_error: Option<ExtensionRef>,
    pub on_audio: Option<ExtensionRef>,
    pub on_transcript: Option<ExtensionRef>,
    pub on_speech_start: Option<ExtensionRef>,
    pub on_speech_stop: Option<ExtensionRef>,
}

/// Runtime capabilities an agent needs beyond its direct references.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AgentExecutionRequirements {
    pub services: BTreeSet<StableKey>,
    pub credentials: BTreeSet<StableKey>,
    pub capabilities: BTreeSet<StableKey>,
}

/// State visibility for concurrent children.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SharedStatePolicy {
    Isolated,
    Shared,
    Merge,
}

/// Realtime input/output modality.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RealtimeModality {
    Text,
    Audio,
}

/// Voice activity detection configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceActivityDetectionPolicy {
    pub threshold: f32,
    pub prefix_padding_ms: u32,
    pub silence_duration_ms: u32,
}

/// Realtime media and interruption behavior.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RealtimeMediaPolicy {
    pub input_audio_encoding: Option<String>,
    pub output_audio_encoding: Option<String>,
    pub transcription: bool,
    pub interruption_detection: bool,
    pub tool_choice: Option<String>,
    pub temperature: Option<f32>,
    pub max_output_tokens: Option<u32>,
    pub cached_content_required: bool,
    pub avatar: Option<String>,
}
