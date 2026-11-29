//! Canonical declarative and functional workflow semantics.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Serializable contract for an ADK graph or functional workflow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowDefinition {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub interface: WorkflowInterfaceContract,
    pub spec: WorkflowSpec,
    pub hooks: WorkflowHooks,
    pub execution_requirements: WorkflowExecutionRequirements,
    pub annotations: BTreeMap<String, String>,
}

/// Declarative graph or authored functional workflow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum WorkflowSpec {
    Declarative(DeclarativeGraphSpec),
    Functional(FunctionalWorkflowSpec),
}

/// Complete authored declarative graph definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeclarativeGraphSpec {
    pub state: WorkflowStateSchema,
    pub nodes: BTreeMap<Uuid, WorkflowNode>,
    pub edges: Vec<WorkflowEdge>,
    pub execution: GraphExecutionPolicy,
    pub checkpointing: CheckpointPolicy,
    pub streaming: GraphStreamingPolicy,
}

/// Authored Rust functional workflow contract.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionalWorkflowSpec {
    pub source: SourceRef,
    pub entrypoint_export: String,
    pub tasks: BTreeMap<String, FunctionalTaskContract>,
    pub state: FunctionalStateContract,
    pub execution: GraphExecutionPolicy,
    pub checkpointing: CheckpointPolicy,
    pub streaming: GraphStreamingPolicy,
}

/// One exported functional task and its retry contract.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionalTaskContract {
    pub export: String,
    pub input_schema: Option<JsonSchema>,
    pub output_schema: Option<JsonSchema>,
    pub retry: RetryPolicy,
}

/// Typed state declared by a functional workflow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionalStateContract {
    pub schema: JsonSchema,
    pub required_fields: BTreeSet<String>,
}

/// One executable node in a declarative graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowNode {
    pub id: Uuid,
    pub runtime_name: StableKey,
    pub name: String,
    pub spec: WorkflowNodeSpec,
    pub graph_policy: NodeGraphPolicy,
    pub ports: NodePortContract,
    pub annotations: BTreeMap<String, String>,
}

/// Closed node kinds; graph sentinels are represented by edges, not nodes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum WorkflowNodeSpec {
    Agent(AgentNodeSpec),
    Team(TeamNodeSpec),
    Subgraph(SubgraphNodeSpec),
    Action(Box<ActionSpec>),
    Function(ExtensionNodeSpec),
    Passthrough,
}

/// Invocation mappings for an agent node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentNodeSpec {
    pub agent: RunnableRef,
    pub input_mapping: BTreeMap<String, String>,
    pub output_mapping: BTreeMap<String, String>,
}

/// Invocation mappings for a team node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeamNodeSpec {
    pub team: RunnableRef,
    pub input_mapping: BTreeMap<String, String>,
    pub output_mapping: BTreeMap<String, String>,
}

/// Parent/child channel mappings for a composed workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubgraphNodeSpec {
    pub workflow: RunnableRef,
    pub parent_to_child: BTreeMap<String, String>,
    pub child_to_parent: BTreeMap<String, String>,
    pub share_by_name: bool,
}

/// Versioned function node and its allowed dynamic children.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionNodeSpec {
    pub extension: ExtensionRef,
    pub allowed_children: BTreeSet<Uuid>,
    pub stable_run_ids: bool,
}

/// Secret-safe closed set of the fourteen published action definitions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum ActionSpec {
    Trigger(ActionConfig),
    Http(ActionConfig),
    Set(ActionConfig),
    Transform(ActionConfig),
    Switch(ActionConfig),
    Loop(ActionConfig),
    Merge(ActionConfig),
    Wait(ActionConfig),
    Code(ActionConfig),
    Database(ActionConfig),
    Email(ActionConfig),
    Notification(ActionConfig),
    Rss(ActionConfig),
    File(ActionConfig),
}

/// Version-one action properties preserved until target-specific adapters run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ActionConfig {
    pub values: BTreeMap<String, JsonValue>,
    pub credentials: BTreeMap<String, CredentialRequirementRef>,
    pub timeout: Option<DurationSpec>,
    pub error: ActionErrorPolicy,
    pub condition: Option<ConditionSpec>,
    pub input_mapping: BTreeMap<String, String>,
    pub output_mapping: BTreeMap<String, String>,
    pub hooks: ActionHooks,
}

/// Action-local failure behavior inside the graph node wrapper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "mode", content = "config", rename_all = "snake_case")]
pub enum ActionErrorPolicy {
    #[default]
    Stop,
    Continue,
    Retry(RetryPolicy),
    Fallback(JsonValue),
}

/// Versioned action lifecycle callbacks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ActionHooks {
    pub on_start: Option<ExtensionRef>,
    pub on_complete: Option<ExtensionRef>,
    pub on_error: Option<ExtensionRef>,
}

/// Graph edge from entry or a source node to a declared target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorkflowEdge {
    Entry {
        targets: Vec<Uuid>,
    },
    Direct {
        source: Uuid,
        target: WorkflowTarget,
    },
    Conditional {
        source: Uuid,
        router: RouterSpec,
        routes: BTreeMap<String, WorkflowTarget>,
    },
}

/// Executable node or graph end sentinel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum WorkflowTarget {
    Node(Uuid),
    End,
}

/// Supported deterministic or extension graph router.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum RouterSpec {
    StateField { field: String },
    BooleanField { field: String },
    ToolCallPresence { tool_id: Uuid },
    MaximumIterations { maximum: u32 },
    ErrorPresence,
    Expression { expression: String },
    Extension { extension: ExtensionRef },
}

/// Named graph channels and their reducers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct WorkflowStateSchema {
    pub channels: BTreeMap<String, StateChannelDefinition>,
}

/// One checkpointed or transient graph state channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateChannelDefinition {
    pub schema: JsonSchema,
    pub default: Option<JsonValue>,
    pub reducer: StateReducer,
    pub checkpointed: bool,
}

/// Deterministic state merge operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum StateReducer {
    Overwrite,
    Append,
    NumericSum,
    MessageMerge,
    Extension { extension: ExtensionRef },
}

/// Input/output mapping around a workflow invocation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct WorkflowInterfaceContract {
    pub input_schema: Option<JsonSchema>,
    pub output_schema: Option<JsonSchema>,
    pub input_mapping: BTreeMap<String, String>,
    pub output_mapping: BTreeMap<String, String>,
}

/// Graph-wide scheduling limits and inheritance defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphExecutionPolicy {
    pub strict_channels: bool,
    pub recursion_limit: u32,
    pub max_parallel_nodes: u32,
    pub default_retry: RetryPolicy,
    pub default_timeout: Option<DurationSpec>,
}

/// Per-node retry, timeout, interrupt, cache, and fan-in behavior.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct NodeGraphPolicy {
    pub retry: Option<RetryPolicy>,
    pub wall_timeout: Option<DurationSpec>,
    pub idle_timeout: Option<DurationSpec>,
    pub timeout_action: TimeoutAction,
    pub error_handler: Option<ExtensionRef>,
    pub interrupt_before: bool,
    pub interrupt_after: bool,
    pub cache: Option<NodeCachePolicy>,
    pub fan_in: Option<FanInPolicy>,
}

/// Node timeout outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TimeoutAction {
    #[default]
    Fail,
    Retry,
    Skip,
}

/// Result-cache service and retention requirement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeCachePolicy {
    pub service: StableKey,
    pub ttl: DurationSpec,
}

/// Deferred predecessor collection and deterministic merge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FanInPolicy {
    pub mode: FanInMode,
    pub minimum_predecessors: Option<u32>,
    pub timeout: Option<DurationSpec>,
}

/// Supported fan-in result merge operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum FanInMode {
    Collect,
    MapMerge,
    First,
    Extension { extension: ExtensionRef },
}

/// Static input/output port declarations for editor and compatibility checks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct NodePortContract {
    pub inputs: BTreeMap<String, JsonSchema>,
    pub outputs: BTreeMap<String, JsonSchema>,
}

/// Durable checkpoint requirement and retention.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointPolicy {
    pub enabled: bool,
    pub service: Option<StableKey>,
    pub retain_count: Option<u32>,
    pub retain_for: Option<DurationSpec>,
    pub delta: bool,
    pub full_snapshot_interval: Option<u32>,
}

/// Normalized graph event modes requested by a workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct GraphStreamingPolicy {
    pub modes: BTreeSet<GraphStreamMode>,
}

/// Published graph stream categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphStreamMode {
    Values,
    Updates,
    Messages,
    Custom,
    Debug,
}

/// Workflow lifecycle extension hooks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct WorkflowHooks {
    pub on_start: Option<ExtensionRef>,
    pub on_complete: Option<ExtensionRef>,
    pub on_error: Option<ExtensionRef>,
    pub on_interrupt: Option<ExtensionRef>,
}

/// Runtime capabilities required by a workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct WorkflowExecutionRequirements {
    pub services: BTreeSet<StableKey>,
    pub credentials: BTreeSet<StableKey>,
    pub capabilities: BTreeSet<StableKey>,
}
