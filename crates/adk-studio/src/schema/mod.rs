//! Project schema v3.
//!
//! One structural change carries the whole upgrade: a project holds *many*
//! workflows plus a team, where v2 held `workflow: WorkflowSchema` singular.
//! That single field is why containerised workflows had nowhere to stand
//! together, even though `GraphAgent::from_graph` was already emitted.
//!
//! See `docs/specs/studio-next/design.md` §1.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

mod services;
mod team;
mod workflow;

pub use services::{
    ArtifactBackend, Embedder, MemoryBackend, ProjectServices, RagConfig, RagService, RagStore,
    ServiceKind, TelemetryConfig,
};
pub use team::{
    Coordinator, Reach, Swarm, TeamEdge, TeamMember, TeamSchema, ToolExecutionStrategy,
};
pub use workflow::{EdgeSchema, NodeKind, NodeSchema, Port, PortSide, ToolRef, WorkflowSchema};

/// Which provider the generated code calls.
///
/// Separate from `RuntimeTarget`: that decides where a project can run, this
/// decides who it talks to. The model name stays per agent, because a project
/// may reasonably mix a small model and a large one from one provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    /// Default so every project written before this field is unchanged.
    #[default]
    Gemini,
    /// Spelled out, because `rename_all = "snake_case"` would make this
    /// `open_ai` and nothing else in the system calls it that.
    #[serde(rename = "openai")]
    OpenAi,
    Anthropic,
}

impl Provider {
    /// The client the generated code constructs.
    pub fn client(self) -> &'static str {
        match self {
            Provider::Gemini => "GeminiModel",
            Provider::OpenAi => "OpenAIClient",
            Provider::Anthropic => "AnthropicClient",
        }
    }

    /// The environment variable holding this provider's key. Read at start-up
    /// so a missing key names itself rather than failing mid-turn.
    pub fn key_env(self) -> &'static [&'static str] {
        match self {
            // Both spellings are in use, and refusing one would break projects
            // that already run.
            Provider::Gemini => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
            Provider::OpenAi => &["OPENAI_API_KEY"],
            Provider::Anthropic => &["ANTHROPIC_API_KEY"],
        }
    }

    /// `adk-model` gates each provider behind a feature and defaults to Gemini
    /// only, so a generated project must ask for the one it uses or the import
    /// does not resolve.
    pub fn cargo_feature(self) -> &'static str {
        match self {
            Provider::Gemini => "gemini",
            Provider::OpenAi => "openai",
            Provider::Anthropic => "anthropic",
        }
    }

    /// A model that exists on this provider, for a project that names none.
    pub fn default_model(self) -> &'static str {
        match self {
            Provider::Gemini => "gemini-3.8-flash",
            Provider::OpenAi => adk_model::catalog::OPENAI_DEFAULT,
            Provider::Anthropic => adk_model::catalog::ANTHROPIC_DEFAULT,
        }
    }
}

/// Which runtime a project targets.
///
/// This is not a style preference. `Managed` needs no Cargo toolchain and so
/// runs in the hosted product; `Graph` can express branching, loops and
/// composition that `Managed` cannot represent at all. Neither is a superset,
/// which is why the choice is explicit and checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeTarget {
    /// A single agent with tools, run by `adk-managed`. No build step.
    Managed,
    /// A graph of nodes compiled to a Cargo project.
    #[default]
    Graph,
}

impl RuntimeTarget {
    /// Whether reaching this target requires a Cargo toolchain at run time.
    ///
    /// The distinction is load-bearing: production sets
    /// `RUNTIME_BUILDS_ENABLED=false` and ships no toolchain, so a `Graph`
    /// project cannot build or run there while a `Managed` one can.
    pub fn needs_toolchain(self) -> bool {
        matches!(self, RuntimeTarget::Graph)
    }
}

/// The schema version this crate writes.
pub const SCHEMA_VERSION: &str = "3.0";

/// A project is a team of workflows. A team of one is a workflow and runs
/// standalone — the team level must cost nothing until it is used.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectSchema {
    pub id: Uuid,
    /// Schema version. `"3.0"` for projects this crate writes.
    pub version: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub runtime: RuntimeTarget,
    /// Which provider the generated code calls. `RuntimeTarget` says *where* a
    /// project runs; this says *who* it talks to, which is a separate choice.
    #[serde(default)]
    pub provider: Provider,
    #[serde(default)]
    pub team: TeamSchema,
    /// Every workflow in the project, keyed by a stable identifier that team
    /// members and subgraph nodes reference.
    #[serde(default)]
    pub workflows: HashMap<String, WorkflowSchema>,
    #[serde(default)]
    pub services: ProjectServices,
    /// Verification cases travel with the project, so "did my change make it
    /// better?" is answerable without a separate artifact.
    #[serde(default)]
    pub cases: Vec<crate::eval::CaseSchema>,
}

impl ProjectSchema {
    /// A new project: a team of one holding a single empty workflow.
    ///
    /// The workflow is created with an entry point already placed, matching what
    /// v2 did on first node drop. A blank canvas with no way in is the worst
    /// thing to hand someone.
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        let mut workflows = HashMap::new();
        workflows.insert("main".to_string(), WorkflowSchema::with_entry("workflow"));
        Self {
            id: Uuid::now_v7(),
            version: SCHEMA_VERSION.to_string(),
            name: name.clone(),
            description: String::new(),
            runtime: RuntimeTarget::default(),
            provider: Provider::default(),
            team: TeamSchema::of_one(&name, "main"),
            workflows,
            services: ProjectServices::default(),
            cases: Vec::new(),
        }
    }

    /// Workflow keys reachable from the team, following members and subgraph
    /// nodes. Used by cost estimation and by the unreachable-member check.
    pub fn reachable_workflows(&self) -> Vec<&str> {
        let mut seen = Vec::new();
        // Breadth-first from members in declaration order, so the first entry is
        // the primary workflow. Popping from the back reversed it, which made
        // `primary_workflow` pick a child and report the wrong obstacles.
        let mut queue: std::collections::VecDeque<&str> = self
            .team
            .members
            .iter()
            .map(|m| m.workflow.as_str())
            .collect();
        while let Some(key) = queue.pop_front() {
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            if let Some(wf) = self.workflows.get(key) {
                for node in &wf.nodes {
                    if let NodeKind::Subgraph { workflow } = &node.kind {
                        queue.push_back(workflow.as_str());
                    }
                }
            }
        }
        seen
    }

    /// The workflow a single-agent project would be built from: the one the
    /// first team member references. Derived explicitly rather than taken from
    /// traversal order, which is how it previously picked a child workflow.
    pub fn primary_workflow(&self) -> Option<&str> {
        self.team.members.first().map(|m| m.workflow.as_str())
    }

    /// Every workflow that is defined but not reachable from the team. These
    /// still cost a caller a tool schema, so they are worth reporting.
    pub fn orphan_workflows(&self) -> Vec<&str> {
        let reachable = self.reachable_workflows();
        let mut out: Vec<&str> = self
            .workflows
            .keys()
            .map(String::as_str)
            .filter(|k| !reachable.contains(k))
            .collect();
        out.sort_unstable();
        out
    }
}
