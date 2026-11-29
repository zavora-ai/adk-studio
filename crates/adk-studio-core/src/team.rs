//! Studio-owned team identity around portable ADK team semantics.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// First-class deployable team component.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeamDefinition {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub members: BTreeMap<Uuid, StudioTeamMember>,
    pub topology: TeamTopologyDefinition,
    pub relationships: Vec<TeamRelationship>,
    pub shared_state: SharedStatePolicy,
    pub guardrails: Vec<GuardrailRef>,
    pub policy: TeamExecutionPolicy,
    pub annotations: BTreeMap<String, String>,
}

/// Project-identified team member pointing at any runnable component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioTeamMember {
    pub id: Uuid,
    pub name: String,
    pub runnable: RunnableRef,
    pub role: String,
    pub instructions: Option<String>,
}

/// Directed delegation or handoff allowlist edge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamRelationship {
    pub from: Uuid,
    pub to: Uuid,
    pub interaction: TeamInteraction,
}

/// Call-and-return delegation or active-conversation handoff.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamInteraction {
    Delegate,
    Handoff,
}

/// Executable team architecture lowered to portable ADK team primitives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum TeamTopologyDefinition {
    Supervisor {
        coordinator: Uuid,
        mode: SupervisorMode,
    },
    Sequential {
        order: Vec<Uuid>,
    },
    Parallel {
        members: Vec<Uuid>,
        join: ParallelJoinPolicy,
    },
    Router {
        router: Uuid,
        routes: Vec<TeamRoute>,
    },
    Graph {
        entry: Uuid,
        exits: Vec<Uuid>,
    },
}

/// Supervisor interaction style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupervisorMode {
    Delegate,
    Handoff,
    Hybrid,
}

/// Deterministic parallel completion and failure semantics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParallelJoinPolicy {
    pub completion: ParallelCompletion,
    pub result_order: ParallelResultOrder,
    pub failure: TeamFailurePolicy,
}

/// Parallel completion threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParallelCompletion {
    All,
    Any,
    Minimum(u32),
}

/// Parallel result ordering contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParallelResultOrder {
    MemberOrder,
    CompletionOrder,
}

/// One declared router label and target member.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeamRoute {
    pub label: String,
    pub condition: ConditionSpec,
    pub target: Uuid,
}

/// Complete authorable team execution budget and propagation policy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeamExecutionPolicy {
    pub root_member: Uuid,
    pub max_depth: u32,
    pub max_member_invocations: u32,
    pub max_concurrency: u32,
    pub queue_capacity: u32,
    pub deadline: Option<DurationSpec>,
    pub cancellation: CancellationPolicy,
    pub history_visibility: TeamVisibilityPolicy,
    pub memory_visibility: TeamVisibilityPolicy,
    pub artifact_merge: MergePolicy,
    pub state_merge: MergePolicy,
    pub failure: TeamFailurePolicy,
    pub retry: RetryPolicy,
    pub capabilities: BTreeSet<StableKey>,
}

/// Cancellation propagation boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CancellationPolicy {
    Propagate,
    IsolateChildren,
}

/// Child visibility into parent context.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamVisibilityPolicy {
    None,
    ReadOnly,
    Shared,
}

/// Deterministic state or artifact merge strategy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum MergePolicy {
    Discard,
    LastWriterWins,
    Namespaced,
    Extension { extension: ExtensionRef },
}

/// Member failure behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamFailurePolicy {
    FailFast,
    Continue,
    PartialResult,
}
