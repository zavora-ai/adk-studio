//! Secret-safe authored tools, skills, policies, and runtime requirements.

use crate::{ComponentSourceRef, ExtensionRef, JsonSchema, JsonValue, RunnableRef, StableKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Reference to a project tool definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolRef {
    pub tool_id: Uuid,
    /// Exact package source when this tool is imported. `tool_id` is the
    /// exported definition ID and is rewritten to a local reference only in a
    /// self-contained execution snapshot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<ComponentSourceRef>,
}

/// Reference to a dynamically resolved project toolset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolsetRef {
    pub toolset_id: Uuid,
    /// Which of this toolset's tools the agent holds for a person's decision
    /// before calling. The agent's own `tool_reliability.confirmation` set to
    /// `always` covers every tool and makes this moot.
    #[serde(default, skip_serializing_if = "ToolsetConfirmation::is_never")]
    pub confirmation: ToolsetConfirmation,
}

impl ToolsetRef {
    /// A plain reference: the agent uses the toolset's tools without asking.
    pub fn new(toolset_id: Uuid) -> Self {
        Self {
            toolset_id,
            confirmation: ToolsetConfirmation::Never,
        }
    }
}

/// Confirmation for the tools one toolset gives one agent. Tool names, not
/// ids: a server's tools are only known by the names it lists.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", content = "tools", rename_all = "snake_case")]
pub enum ToolsetConfirmation {
    /// The agent calls these tools without asking.
    #[default]
    Never,
    /// Every tool from this toolset is held for a decision.
    All,
    /// Only the named tools are held.
    Tools(BTreeSet<String>),
}

impl ToolsetConfirmation {
    pub fn is_never(&self) -> bool {
        matches!(self, Self::Never)
    }
}

/// One HTTP header a remote MCP server receives. Its value always comes from
/// a credential slot; `prefix` is the literal part before it (`Bearer `).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpHeader {
    pub name: String,
    pub credential: CredentialRequirementRef,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
}

/// Reference to a project guardrail definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardrailRef {
    pub guardrail_id: Uuid,
}

/// Reference to a named credential requirement, never a credential value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialRequirementRef {
    pub key: StableKey,
}

/// Model provider and exact model capability requirement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRequirement {
    pub provider: StableKey,
    pub model: String,
    pub credential: Option<CredentialRequirementRef>,
}

/// Realtime model requirement separated from ordinary request/response models.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RealtimeModelRequirement {
    pub provider: StableKey,
    pub model: String,
    pub credential: Option<CredentialRequirementRef>,
}

/// A network endpoint whose authentication remains a credential reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointRequirement {
    pub url: String,
    pub allowed_hosts: BTreeSet<String>,
}

/// Sandboxed execution capability required by an agent or action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxRequirement {
    pub runtime: StableKey,
    pub network_hosts: BTreeSet<String>,
    pub max_memory_bytes: Option<u64>,
    pub timeout_ms: Option<u64>,
}

/// Code execution runtime requirement resolved by a target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeRuntimeRequirement {
    pub runtime: StableKey,
    pub sandbox: SandboxRequirement,
}

/// Tool implementation retained without embedding runtime objects or secrets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum ToolSpec {
    /// Built-in ADK tool selected by stable adapter key.
    Builtin {
        adapter: StableKey,
        config: BTreeMap<String, JsonValue>,
    },
    /// Versioned extension implementing a tool export.
    Extension { extension: ExtensionRef },
    /// A runnable adapted into a call-and-return tool.
    AgentTool { runnable: RunnableRef },
    /// A workflow or selected node exposed as a tool.
    WorkflowTool {
        workflow: RunnableRef,
        node_id: Option<Uuid>,
    },
}

/// Canonical tool definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub id: Uuid,
    pub key: StableKey,
    pub name: String,
    pub description: String,
    pub input_schema: JsonSchema,
    pub output_schema: Option<JsonSchema>,
    pub spec: ToolSpec,
    pub credential_requirements: Vec<CredentialRequirementRef>,
    pub annotations: BTreeMap<String, String>,
}

/// Dynamically resolved collection of tools.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum ToolsetSpec {
    /// Fixed project tool membership.
    Static { tools: Vec<ToolRef> },
    /// Model Context Protocol server requirement.
    Mcp {
        command: String,
        arguments: Vec<String>,
        credentials: Vec<CredentialRequirementRef>,
    },
    /// Model Context Protocol server reached over streamable HTTP. Header
    /// values come from credential slots, never from the file.
    McpRemote {
        url: String,
        #[serde(default)]
        headers: Vec<McpHeader>,
    },
    /// Versioned extension that resolves tools at invocation time.
    Extension { extension: ExtensionRef },
    /// A toolset ADK-Rust provides, chosen by a stable adapter key, such as
    /// [`GENUI_FORMS_ADAPTER`]: the render tools an agent draws forms and cards with.
    Builtin {
        adapter: StableKey,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        config: BTreeMap<String, JsonValue>,
    },
}

/// The built-in toolset of `adk-surface`'s render tools on the `forms` 1.0
/// catalog: an agent given it can answer with forms and cards (A2UI v0.9.1).
pub const GENUI_FORMS_ADAPTER: &str = "adk_surface_genui_forms";

/// The built-in web search of the agent's model provider: Anthropic's web
/// search, Gemini's Google Search grounding or OpenAI's web search. It runs
/// on the provider's side, so it needs no server and no credential of its own.
pub const WEB_SEARCH_ADAPTER: &str = "adk_web_search";

/// Model providers with a built-in web search an agent can be given.
pub const WEB_SEARCH_PROVIDERS: &[&str] = &["anthropic", "gemini", "openai"];

/// adk-ui's insight catalog on adk-surface's render tools: everything the
/// `forms` catalog draws, plus charts, Vega-Lite charts, sparklines, metrics,
/// key-value lists, progress and badges. An agent has one drawing toolset:
/// this one or [`GENUI_FORMS_ADAPTER`].
pub const INSIGHT_ADAPTER: &str = "adk_ui_insight";

/// Built-in toolset adapters this format knows.
pub const BUILTIN_TOOLSET_ADAPTERS: &[&str] = &[GENUI_FORMS_ADAPTER, WEB_SEARCH_ADAPTER, INSIGHT_ADAPTER];

/// The adapters that give an agent the render tools.
pub const DRAWING_ADAPTERS: &[&str] = &[GENUI_FORMS_ADAPTER, INSIGHT_ADAPTER];

/// Canonical toolset definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolsetDefinition {
    pub id: Uuid,
    pub key: StableKey,
    pub name: String,
    pub spec: ToolsetSpec,
    pub annotations: BTreeMap<String, String>,
}

/// Pinned skill requirement and context budget.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRequirement {
    pub id: Uuid,
    pub package_id: Uuid,
    pub version: semver::Version,
    pub export: String,
    pub required: bool,
    pub max_context_tokens: Option<u32>,
}

/// Input or output guardrail implementation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum GuardrailSpec {
    /// Published built-in guardrail adapter.
    Builtin {
        adapter: StableKey,
        config: BTreeMap<String, JsonValue>,
    },
    /// Versioned custom guardrail.
    Extension { extension: ExtensionRef },
}

/// Canonical guardrail with explicit failure action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuardrailDefinition {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub spec: GuardrailSpec,
    pub action: GuardrailAction,
}

/// Guardrail outcome applied at its boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardrailAction {
    Block,
    Redact,
    Warn,
}

/// Retrieval pipeline definition resolved into storage and embedding services.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetrievalPipelineDefinition {
    pub id: Uuid,
    pub name: String,
    pub index_service: StableKey,
    pub embedding_model: ModelRequirement,
    pub chunking: BTreeMap<String, JsonValue>,
    pub query: BTreeMap<String, JsonValue>,
}

/// Required released extension and its named exports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionRequirement {
    pub id: Uuid,
    pub package_id: Uuid,
    pub version: semver::Version,
    pub exports: BTreeSet<String>,
    pub checksum: crate::Sha256Digest,
}

/// Runtime service capability that an environment must bind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum ServiceRequirement {
    Artifact {
        durable: bool,
    },
    Memory {
        durable: bool,
    },
    Session {
        durable: bool,
    },
    Retrieval {
        pipeline_id: Uuid,
    },
    Checkpointer {
        durable: bool,
    },
    Cache {
        durable: bool,
    },
    Telemetry {
        signals: BTreeSet<String>,
    },
    /// Exact immutable service export. Snapshot resolution replaces this
    /// authoring reference with the exported requirement before execution.
    Package {
        package_id: Uuid,
        version: semver::Version,
        export_id: Uuid,
    },
    Custom {
        adapter: StableKey,
        config: BTreeMap<String, JsonValue>,
    },
}

/// Secret-safe credential slot to be bound by a workspace/environment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialRequirement {
    pub key: StableKey,
    pub description: String,
    pub format: CredentialFormat,
    pub required: bool,
    pub allowed_scopes: BTreeSet<String>,
}

/// Expected credential representation without containing its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialFormat {
    ApiKey,
    OAuth2,
    UsernamePassword,
    Certificate,
    Opaque,
}

/// Versioned plugin used by a model-agent loop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRef {
    pub package_id: Uuid,
    pub version: semver::Version,
    pub export: String,
}
