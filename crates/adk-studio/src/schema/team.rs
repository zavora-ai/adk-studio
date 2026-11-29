//! The team plane.
//!
//! A team diagram is a *policy*, not a flow. Its edges mean "may delegate at
//! run time", which is a different relation from a workflow edge's "then".
//! Conflating them is what made the prototype's first team canvas misleading.

use serde::{Deserialize, Serialize};

/// How a caller reaches a member.
///
/// Deliberately two variants. Composition is compile-time and belongs to a
/// *node* inside a workflow (`SubgraphNode`), never to a team edge — which
/// makes "a coordinator elects a compiled subgraph" impossible to express
/// rather than something we have to warn about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    /// Call and return. The caller keeps the turn and continues with the reply.
    /// Emits `AgentTool::new(GraphAgent::from_graph(..))`.
    Delegate,
    /// Transfer control. The member owns the rest of the turn and the caller
    /// never regains it. Emits a sub-agent, reached via `transfer_to_agent`.
    Handoff,
}

impl Reach {
    /// What this compiles to, for display next to the choice.
    pub fn emits(self) -> &'static str {
        match self {
            Reach::Delegate => "AgentTool::new(GraphAgent::from_graph(..))",
            Reach::Handoff => ".sub_agent(..) -> transfer_to_agent",
        }
    }
}

/// A containerised workflow standing in the team as one member.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamMember {
    pub id: String,
    pub label: String,
    /// Key into `ProjectSchema::workflows`.
    pub workflow: String,
    #[serde(default)]
    pub position: (f32, f32),
}

/// The relationship. The mode lives here and not on the member, because two
/// callers may legitimately reach the same workflow different ways.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamEdge {
    pub from: String,
    pub to: String,
    pub mode: Reach,
}

/// A parallel fan-out. Holds members rather than sitting beside them, because
/// `ParallelAgent::new(name, sub_agents)` contains agents.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Swarm {
    pub id: String,
    pub label: String,
    /// Member ids this swarm runs together.
    pub members: Vec<String>,
    /// `shared_state_enabled`. Isolation is what makes a fan-out safe to
    /// parallelise; sharing needs a reducer or the last write wins.
    #[serde(default)]
    pub shared_state: bool,
    #[serde(default)]
    pub position: (f32, f32),
}

/// An explicit coordinator.
///
/// Separate from the members because a coordinator is an `LlmAgent` — tools and
/// sub-agents attach to one, and a `GraphAgent` cannot carry them. Treating the
/// first member as the coordinator silently dropped that member's workflow: it
/// was emitted and never called.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Coordinator {
    pub id: String,
    pub label: String,
    pub model: String,
    pub instruction: String,
    #[serde(default)]
    pub position: (f32, f32),
}

/// Mirrors `adk_core::ToolExecutionStrategy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ToolExecutionStrategy {
    #[default]
    Sequential,
    Parallel,
    Auto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamSchema {
    pub label: String,
    /// Present only when the team actually orchestrates. Without one, the
    /// single member's workflow is the root.
    #[serde(default)]
    pub coordinator: Option<Coordinator>,
    #[serde(default)]
    pub members: Vec<TeamMember>,
    #[serde(default)]
    pub edges: Vec<TeamEdge>,
    #[serde(default)]
    pub swarms: Vec<Swarm>,
    #[serde(default)]
    pub execution: ToolExecutionStrategy,
    #[serde(default = "default_depth")]
    pub max_depth: u8,
    #[serde(default)]
    pub shared_guardrails: bool,
}

fn default_depth() -> u8 {
    2
}

impl Default for TeamSchema {
    fn default() -> Self {
        Self {
            label: "Untitled team".to_string(),
            coordinator: None,
            members: Vec::new(),
            edges: Vec::new(),
            swarms: Vec::new(),
            execution: ToolExecutionStrategy::default(),
            max_depth: default_depth(),
            shared_guardrails: false,
        }
    }
}

impl TeamSchema {
    /// A team of one. No coordinator and no edges, so it compiles to exactly
    /// what a single-workflow project always compiled to — the team level must
    /// add nothing until it is used.
    pub fn of_one(label: impl Into<String>, workflow: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            members: vec![TeamMember {
                id: "m0".to_string(),
                label: "Main".to_string(),
                workflow: workflow.into(),
                position: (320.0, 200.0),
            }],
            ..Default::default()
        }
    }

    /// Whether this team adds any orchestration at all. A team of one member
    /// with no edges and no swarms is just a workflow.
    pub fn is_trivial(&self) -> bool {
        self.coordinator.is_none()
            && self.members.len() <= 1
            && self.edges.is_empty()
            && self.swarms.is_empty()
    }

    /// Attach a coordinator with sensible defaults, for the UI's "add a
    /// coordinator" action.
    pub fn with_coordinator(mut self, model: impl Into<String>) -> Self {
        let label = self.label.clone();
        self.coordinator = Some(Coordinator {
            id: "coordinator".to_string(),
            label: "Coordinator".to_string(),
            model: model.into(),
            instruction: format!(
                "Coordinate this team. Delegate to the members available to you. {label}"
            ),
            position: (60.0, 250.0),
        });
        self
    }

    /// Every edge arriving at a member, with its mode.
    pub fn edges_into<'a>(&'a self, member: &'a str) -> impl Iterator<Item = &'a TeamEdge> {
        self.edges.iter().filter(move |e| e.to == member)
    }

    /// Every edge leaving a member.
    pub fn edges_from<'a>(&'a self, member: &'a str) -> impl Iterator<Item = &'a TeamEdge> {
        self.edges.iter().filter(move |e| e.from == member)
    }

    /// An agent is a coordinator because it delegates, not because it was
    /// declared one — mirroring how adk derives `transfer_targets` from the
    /// sub-agents an `LlmAgent` was given. There is no coordinator type.
    pub fn is_coordinator(&self, id: &str) -> bool {
        self.edges_from(id).next().is_some()
    }
}
