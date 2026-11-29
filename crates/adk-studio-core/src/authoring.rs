//! Lossless authoring projection for the first canonical Studio vertical slice.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// One editable LLM agent retained as a construction convenience for callers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct AuthoringLlmAgent {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub provider: String,
    pub model: String,
    pub instruction: String,
    pub temperature: Option<f32>,
    pub max_output_tokens: Option<u32>,
    pub x: f64,
    pub y: f64,
}

/// Agent kinds exposed by the composition editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub enum AuthoringAgentKind {
    Llm,
    CodeAct,
    Sequential,
    Parallel,
    Loop,
    Conditional,
    LlmConditional,
}

/// Runnable role retained on every authored composition reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub enum AuthoringRunnableKind {
    Agent,
    Workflow,
    Team,
}

/// Stable reference to a local runnable component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct AuthoringRunnableRef {
    pub kind: AuthoringRunnableKind,
    pub component_id: Uuid,
}

/// One labelled branch of an LLM-Conditional agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct AuthoringRoute {
    pub label: String,
    pub runnable: AuthoringRunnableRef,
}

/// Shared-state behavior exposed by the Parallel inspector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub enum AuthoringSharedStatePolicy {
    Isolated,
    Shared,
    Merge,
}

/// Lossless editable subset for all Sprint 7 composition-oriented agents.
///
/// Fields that do not apply to `kind` remain empty. Keeping one Rust-owned
/// shape lets the established canvas switch an agent's kind without creating
/// a second hand-maintained TypeScript schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct AuthoringAgent {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub kind: AuthoringAgentKind,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub instruction: Option<String>,
    pub temperature: Option<f32>,
    pub max_output_tokens: Option<u32>,
    pub members: Vec<AuthoringRunnableRef>,
    pub shared_state: Option<AuthoringSharedStatePolicy>,
    pub max_iterations: Option<u32>,
    pub condition: Option<String>,
    pub if_true: Option<AuthoringRunnableRef>,
    pub if_false: Option<AuthoringRunnableRef>,
    pub routes: Vec<AuthoringRoute>,
    pub default_route: Option<AuthoringRunnableRef>,
    pub code_runtime: Option<String>,
    pub max_error_chars: Option<usize>,
    /// Tool servers this agent may call, by toolset id. Only agents that run
    /// a model loop (LLM and CodeAct) take tools.
    #[serde(default)]
    pub toolsets: Vec<Uuid>,
    /// Hold every tool call this agent makes until a person allows or denies
    /// it. Off, the agent uses its tools without asking.
    #[serde(default)]
    pub ask_before_tools: bool,
    /// Tool servers whose tools this agent holds for a decision, when it does
    /// not ask before every tool. Ignored for a server it is not given.
    #[serde(default)]
    pub ask_toolsets: Vec<AuthoringToolsetApproval>,
    pub x: f64,
    pub y: f64,
}

/// Ask before using one tool server's tools: all of them, or only `tools`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct AuthoringToolsetApproval {
    pub toolset_id: Uuid,
    /// Tool names as the server lists them. Empty means every tool.
    #[serde(default)]
    pub tools: Vec<String>,
}

/// One header a remote tool server receives: `prefix` then the credential's value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct AuthoringToolsetHeader {
    pub name: String,
    pub credential: String,
    #[serde(default)]
    pub prefix: String,
}

/// One MCP tool server the project's agents can be given.
///
/// A local server is a command Studio starts beside the agent and talks to
/// over stdio. `credentials` names credential slots, never values: at run time
/// each one reaches the server as the environment variable spelled like its
/// key in upper case (`github_token` becomes `GITHUB_TOKEN`).
///
/// A remote server has a `url` (streamable HTTP) instead of a command, and
/// `headers` whose values come from credential slots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct AuthoringToolset {
    pub id: Uuid,
    pub key: String,
    pub name: String,
    pub command: String,
    pub arguments: Vec<String>,
    #[serde(default)]
    pub credentials: Vec<String>,
    /// Set for a remote server; `command` and `arguments` are then empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "typescript", ts(optional))]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "typescript", ts(optional, as = "Option<Vec<AuthoringToolsetHeader>>"))]
    pub headers: Vec<AuthoringToolsetHeader>,
    /// Set for a toolset ADK-Rust provides rather than a server, such as
    /// `adk_surface_genui_forms` (the agent draws forms and cards). `command`,
    /// `arguments` and `url` are then empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "typescript", ts(optional))]
    pub builtin: Option<String>,
}

impl From<AuthoringLlmAgent> for AuthoringAgent {
    fn from(agent: AuthoringLlmAgent) -> Self {
        Self {
            id: agent.id,
            name: agent.name,
            description: agent.description,
            kind: AuthoringAgentKind::Llm,
            provider: Some(agent.provider),
            model: Some(agent.model),
            instruction: Some(agent.instruction),
            temperature: agent.temperature,
            max_output_tokens: agent.max_output_tokens,
            members: vec![],
            shared_state: None,
            max_iterations: None,
            condition: None,
            if_true: None,
            if_false: None,
            routes: vec![],
            default_route: None,
            code_runtime: None,
            max_error_chars: None,
            toolsets: vec![],
            ask_before_tools: false,
            ask_toolsets: Vec::new(),
            x: agent.x,
            y: agent.y,
        }
    }
}

/// Manual interaction mode exposed by the initial editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub enum AuthoringManualMode {
    SingleTurn,
    Conversation,
}

/// One manual entrypoint: what a person talks to. It runs one agent or one
/// workflow; exactly one of `agent_id` and `workflow_id` is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct AuthoringManualEntrypoint {
    pub id: Uuid,
    pub activation_id: Uuid,
    pub key: String,
    pub name: String,
    pub mode: AuthoringManualMode,
    /// The agent this entrypoint runs.
    #[serde(default)]
    pub agent_id: Option<Uuid>,
    /// The workflow this entrypoint runs, instead of an agent.
    #[serde(default)]
    pub workflow_id: Option<Uuid>,
    /// The team this entrypoint runs, instead of an agent or a workflow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "typescript", ts(optional))]
    pub team_id: Option<Uuid>,
    /// First messages a person might send, shown as suggestions. Left out,
    /// a save keeps the entrypoint's starters as they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "typescript", ts(optional))]
    pub starters: Option<Vec<String>>,
}

/// Step kinds the workflow editor writes: the ones the native target builds.
/// `agent` runs one of the project's agents; `passthrough` does nothing and is
/// where a router usually sits; the rest are ADK-Rust action nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub enum AuthoringWorkflowNodeKind {
    Agent,
    Passthrough,
    Trigger,
    Set,
    Transform,
    Switch,
    Loop,
    Merge,
    Wait,
}

/// One step of a workflow.
///
/// Settings the editor does not show (retry, timeouts and interrupts on the
/// step, an action's error policy and skip condition, port contracts,
/// annotations) stay in the project file as they are when the step is saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct AuthoringWorkflowNode {
    pub id: Uuid,
    /// The step's runtime name: what traces and routes call it. Set once;
    /// renaming the step does not change it.
    pub key: String,
    pub name: String,
    pub kind: AuthoringWorkflowNodeKind,
    /// The agent an `agent` step runs. Empty for every other kind.
    #[serde(default)]
    pub agent_id: Option<Uuid>,
    /// An action step's settings, keyed as its inspector names them. Values
    /// are usually text; other JSON is kept as written. Empty for agent and
    /// passthrough steps.
    #[serde(default)]
    #[cfg_attr(feature = "typescript", ts(type = "Record<string, unknown>"))]
    pub values: BTreeMap<String, JsonValue>,
    /// How the step takes what several steps leading to it produced. A step
    /// two or more connections lead to needs one; a step with one may leave
    /// it empty. A minimum count or timeout the file sets stays as it is.
    #[serde(default)]
    pub fan_in: Option<AuthoringFanIn>,
    /// Canvas position. An agent step is drawn where its agent is, so for one
    /// this is the agent's position.
    pub x: f64,
    pub y: f64,
}

/// How a step that several connections lead to combines what arrived. The
/// step runs once every step that can still reach it in this pass has
/// arrived; a step reached again by a loop runs with what arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub enum AuthoringFanIn {
    /// Every arrival, in order, as a list.
    Collect,
    /// The arrivals' fields merged into one, the later winning.
    MapMerge,
    /// Only the first arrival.
    First,
}

/// How a step chooses among its routes. Boolean, iteration and error routers
/// need a route for each of their two outcomes; a state-field router takes
/// any text, and its route labelled `default` takes every text no other
/// route names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub enum AuthoringWorkflowRouter {
    /// The text in a state field is the route. An agent step writes its last
    /// reply to the field named like its key.
    StateField { field: String },
    /// `true` or `false`, from a state field.
    BooleanField { field: String },
    /// `continue` until the workflow's `iteration` reaches `maximum`, then `done`.
    MaximumIterations { maximum: u32 },
    /// `true` when the previous step left an error, otherwise `false`.
    ErrorPresence,
}

/// One labelled route. A missing target ends the workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct AuthoringWorkflowRoute {
    pub label: String,
    pub target: Option<Uuid>,
}

/// One connection in a workflow, as the project file holds it. A missing
/// target is the end of the workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub enum AuthoringWorkflowEdge {
    /// Where a run starts.
    Entry { targets: Vec<Uuid> },
    /// Then always.
    Direct { source: Uuid, target: Option<Uuid> },
    /// Then whichever route the router picks.
    Conditional {
        source: Uuid,
        router: AuthoringWorkflowRouter,
        routes: Vec<AuthoringWorkflowRoute>,
    },
}

/// One declarative workflow (an ADK-Rust graph) the editor can change.
///
/// The workflow's execution limits and annotations are not edited here and
/// stay as the project file has them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct AuthoringWorkflow {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub nodes: Vec<AuthoringWorkflowNode>,
    pub edges: Vec<AuthoringWorkflowEdge>,
    /// The state channels the workflow declares, by name. A router reads one
    /// (`iteration` for a maximum-iterations router, `error` for an error
    /// router). A channel already in the file keeps its schema, reducer and
    /// default; a new one holds any value and the last write wins.
    #[serde(default)]
    pub channels: Vec<String>,
}

/// How a supervisor's coordinator reaches its members.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub enum AuthoringTeamMode {
    /// Calls a member like a tool and carries on with its answer.
    Delegate,
    /// Hands the conversation over; the member answers.
    Handoff,
    /// Some members one way, some the other, as each relationship says.
    Hybrid,
}

/// Call and return, or hand the conversation over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub enum AuthoringTeamInteraction {
    Delegate,
    Handoff,
}

/// One member of a team: one of the project's agents, in a role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct AuthoringTeamMember {
    pub id: Uuid,
    pub name: String,
    pub agent_id: Uuid,
    pub role: String,
}

/// Which member may reach which, and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct AuthoringTeamRelationship {
    pub from: Uuid,
    pub to: Uuid,
    pub interaction: AuthoringTeamInteraction,
}

/// A supervisor team the editor can change: a coordinator that delegates to
/// or hands off to its members, run as an ADK-Rust team.
///
/// The team's budgets, visibility and merge policies, guardrails, member
/// instructions and annotations are not edited here and stay as the project
/// file has them. Sequential, parallel, router and graph teams are not in the
/// editor (Sequential and Parallel agents, and workflows, do those jobs).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct AuthoringTeam {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    /// The member that takes the request first.
    pub coordinator: Uuid,
    pub mode: AuthoringTeamMode,
    pub members: Vec<AuthoringTeamMember>,
    pub relationships: Vec<AuthoringTeamRelationship>,
    /// Canvas position of the team's own box.
    pub x: f64,
    pub y: f64,
}

/// One test of an entrypoint, as the Tests panel edits it.
///
/// A case replays `reply` as the model's answer, so it runs without a provider
/// key, and passes when the entrypoint's output holds every `contains` text and
/// none of the `excludes` texts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct AuthoringTestCase {
    pub id: Uuid,
    pub name: String,
    /// What the person says.
    pub input: String,
    /// The scripted model reply. `None` means the case has no script and
    /// cannot run without a provider.
    pub reply: Option<String>,
    pub contains: Vec<String>,
    pub excludes: Vec<String>,
    /// The case also holds criteria this panel does not edit (tool
    /// expectations, a judge, schema validation, scripted tool calls). They
    /// are kept as they are in the project file. Read-only.
    #[serde(default)]
    pub more_in_file: bool,
}

/// The tests of one entrypoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct AuthoringTestSuite {
    pub id: Uuid,
    pub name: String,
    pub entrypoint_id: Uuid,
    pub cases: Vec<AuthoringTestCase>,
}

fn case_input_text(input: &JsonValue) -> String {
    input
        .as_str()
        .or_else(|| input.get("text").and_then(JsonValue::as_str))
        .map(str::to_owned)
        .unwrap_or_else(|| input.to_string())
}

fn project_test_suite(suite: &EvaluationSuite) -> AuthoringTestSuite {
    AuthoringTestSuite {
        id: suite.id,
        name: suite.name.clone(),
        entrypoint_id: suite.entrypoint_id,
        cases: suite
            .cases
            .iter()
            .map(|case| AuthoringTestCase {
                id: case.id,
                name: case.name.clone(),
                input: case_input_text(&case.input),
                reply: case.scripted.as_ref().map(|turn| turn.text.clone().unwrap_or_default()),
                contains: case.expected.contains_text.clone(),
                excludes: case.expected.excludes_text.clone(),
                more_in_file: case.expected.output_schema_valid
                    || !case.expected.required_tools.is_empty()
                    || !case.expected.forbidden_tools.is_empty()
                    || case.expected.judge.is_some()
                    || case.scripted.as_ref().is_some_and(|turn| !turn.tool_calls.is_empty()),
            })
            .collect(),
    }
}

/// Write the edited tests back, keeping everything the panel does not edit:
/// tags, metadata, tool and judge criteria, scripted tool calls, and an input
/// that is structured JSON the author did not retype.
fn apply_test_suites(
    bundle: &mut StudioProjectBundle,
    tests: &[AuthoringTestSuite],
) -> Result<(), AuthoringProjectionError> {
    let mut seen = BTreeSet::new();
    for suite in tests {
        if !seen.insert(suite.id) || suite.cases.iter().any(|case| !seen.insert(case.id)) {
            return Err(projection_error(
                "authoring.identity_duplicate",
                "test suite and case IDs must be unique",
            ));
        }
        if !bundle.project.entrypoints.contains_key(&suite.entrypoint_id) {
            return Err(projection_error(
                "authoring.test_entrypoint_missing",
                "a test suite names an entrypoint the project does not have",
            ));
        }
    }
    let previous = std::mem::take(&mut bundle.project.evaluation_suites);
    bundle.project.evaluation_suites = tests
        .iter()
        .map(|suite| {
            let before = previous.iter().find(|candidate| candidate.id == suite.id);
            EvaluationSuite {
                id: suite.id,
                name: suite.name.clone(),
                entrypoint_id: suite.entrypoint_id,
                tags: before.map(|suite| suite.tags.clone()).unwrap_or_default(),
                cases: suite
                    .cases
                    .iter()
                    .map(|case| {
                        let before = before
                            .and_then(|suite| suite.cases.iter().find(|candidate| candidate.id == case.id));
                        let mut expected =
                            before.map(|case| case.expected.clone()).unwrap_or_default();
                        expected.contains_text = case.contains.clone();
                        expected.excludes_text = case.excludes.clone();
                        EvaluationCase {
                            id: case.id,
                            name: case.name.clone(),
                            input: match before {
                                Some(before) if case_input_text(&before.input) == case.input => {
                                    before.input.clone()
                                }
                                _ => serde_json::json!({ "text": case.input }),
                            },
                            scripted: case.reply.as_ref().map(|reply| ScriptedEvaluationTurn {
                                text: Some(reply.clone()),
                                tool_calls: before
                                    .and_then(|case| case.scripted.as_ref())
                                    .map(|turn| turn.tool_calls.clone())
                                    .unwrap_or_default(),
                            }),
                            expected,
                            metadata: before.map(|case| case.metadata.clone()).unwrap_or_default(),
                        }
                    })
                    .collect(),
            }
        })
        .collect();
    Ok(())
}

/// Rust-owned, generated UI contract for the canonical authoring subset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export))]
pub struct CanonicalAuthoringProject {
    pub schema_version: String,
    pub project_id: Uuid,
    pub name: String,
    pub description: String,
    pub agents: Vec<AuthoringAgent>,
    pub entrypoints: Vec<AuthoringManualEntrypoint>,
    /// MCP tool servers agents can be given.
    #[serde(default)]
    pub toolsets: Vec<AuthoringToolset>,
    /// Declarative workflows: steps, connections, routes, start and end.
    #[serde(default)]
    pub workflows: Vec<AuthoringWorkflow>,
    /// Supervisor teams: a coordinator and the members it reaches.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "typescript", ts(optional, as = "Option<Vec<AuthoringTeam>>"))]
    pub teams: Vec<AuthoringTeam>,
    /// The project's tests, by entrypoint. Always sent when a project is read.
    /// A save that leaves it out (`null`) leaves the tests as they are; a
    /// suite whose entrypoint was removed in the same save is removed with it.
    #[serde(default)]
    pub tests: Option<Vec<AuthoringTestSuite>>,
}

/// Stable refusal to project unsupported canonical content into the small UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{code}: {message}")]
pub struct AuthoringProjectionError {
    pub code: String,
    pub message: String,
}

impl CanonicalAuthoringProject {
    /// Create the blank canonical project supported by the Sprint 4 shell.
    pub fn blank(project_id: Uuid, name: impl Into<String>) -> StudioProjectBundle {
        StudioProjectBundle {
            project: StudioProjectDocument::new(project_id, name),
            layout: ProjectLayoutDocument {
                schema_version: SchemaVersion::CURRENT,
                project_id,
                canvases: BTreeMap::new(),
                editor: EditorLayout::default(),
                extensions: BTreeMap::new(),
            },
        }
    }

    /// Read the supported subset without inventing equivalents for other kinds.
    pub fn from_bundle(bundle: &StudioProjectBundle) -> Result<Self, AuthoringProjectionError> {
        if !bundle.project.tools.is_empty()
            || !bundle.project.skills.is_empty()
            || !bundle.project.guardrails.is_empty()
            || !bundle.project.retrieval_pipelines.is_empty()
            || !bundle.project.extensions.is_empty()
        {
            return Err(projection_error(
                "authoring.unsupported_surface",
                "this project uses canonical capabilities outside the Sprint 4 editor",
            ));
        }
        let toolsets = bundle
            .project
            .toolsets
            .values()
            .map(project_toolset)
            .collect::<Result<Vec<_>, _>>()?;
        let agents = bundle
            .project
            .agents
            .values()
            .map(|definition| project_agent(bundle, definition))
            .collect::<Result<Vec<_>, _>>()?;
        let workflows = bundle
            .project
            .workflows
            .values()
            .map(|definition| project_workflow(bundle, definition))
            .collect::<Result<Vec<_>, _>>()?;
        let teams = bundle
            .project
            .teams
            .values()
            .map(|definition| project_team(bundle, definition))
            .collect::<Result<Vec<_>, _>>()?;
        let entrypoints = bundle
            .project
            .entrypoints
            .values()
            .map(project_entrypoint)
            .collect::<Result<Vec<_>, _>>()?;
        ensure_projection_is_lossless(
            bundle,
            &agents,
            &workflows,
            &teams,
            &entrypoints,
            &toolsets,
        )?;
        Ok(Self {
            schema_version: bundle.project.schema_version.to_string(),
            project_id: bundle.project.project_id,
            name: bundle.project.name.clone(),
            description: bundle.project.description.clone(),
            agents,
            entrypoints,
            toolsets,
            workflows,
            teams,
            tests: Some(
                bundle
                    .project
                    .evaluation_suites
                    .iter()
                    .map(project_test_suite)
                    .collect(),
            ),
        })
    }

    /// Replace only the supported canonical subset after validating identity.
    pub fn apply_to(
        &self,
        bundle: &mut StudioProjectBundle,
    ) -> Result<(), AuthoringProjectionError> {
        Self::from_bundle(bundle)?;
        if self.project_id != bundle.project.project_id
            || self.schema_version != bundle.project.schema_version.to_string()
        {
            return Err(projection_error(
                "authoring.identity_changed",
                "project identity and schema version cannot change during editing",
            ));
        }
        let agent_ids: BTreeSet<_> = self.agents.iter().map(|agent| agent.id).collect();
        let entrypoint_ids: BTreeSet<_> = self
            .entrypoints
            .iter()
            .map(|entrypoint| entrypoint.id)
            .collect();
        let toolset_ids: BTreeSet<_> = self.toolsets.iter().map(|toolset| toolset.id).collect();
        let workflow_ids: BTreeSet<_> = self.workflows.iter().map(|workflow| workflow.id).collect();
        let team_ids: BTreeSet<_> = self.teams.iter().map(|team| team.id).collect();
        if agent_ids.len() != self.agents.len()
            || entrypoint_ids.len() != self.entrypoints.len()
            || toolset_ids.len() != self.toolsets.len()
            || workflow_ids.len() != self.workflows.len()
            || team_ids.len() != self.teams.len()
        {
            return Err(projection_error(
                "authoring.identity_duplicate",
                "agent, workflow, entrypoint and tool server IDs must be unique",
            ));
        }
        let previous_agent_ids: BTreeSet<_> = bundle.project.agents.keys().copied().collect();
        let next_agent_ids: BTreeSet<_> = self.agents.iter().map(|agent| agent.id).collect();
        bundle.project.name = self.name.clone();
        bundle.project.description = self.description.clone();
        bundle.project.agents.clear();
        // An entrypoint keeps what the editor does not show (its limits,
        // session policy, description and starters) across a save.
        let previous_entrypoints = std::mem::take(&mut bundle.project.entrypoints);
        // A credential slot somebody described by hand keeps that description
        // for as long as something still needs the slot.
        let previous_credentials = std::mem::take(&mut bundle.project.credential_requirements);
        let previous_toolsets = std::mem::take(&mut bundle.project.toolsets);
        for toolset in &self.toolsets {
            insert_toolset(bundle, toolset, previous_toolsets.get(&toolset.id))?;
        }
        for canvas in bundle.layout.canvases.values_mut() {
            canvas.nodes.retain(|component_id, _| {
                !previous_agent_ids.contains(component_id) || next_agent_ids.contains(component_id)
            });
        }
        for agent in &self.agents {
            insert_agent(bundle, agent)?;
        }
        let previous_workflows = std::mem::take(&mut bundle.project.workflows);
        for workflow in &self.workflows {
            insert_workflow(bundle, workflow, previous_workflows.get(&workflow.id))?;
        }
        // A removed workflow takes its canvas with it.
        for id in previous_workflows.keys() {
            if !workflow_ids.contains(id) {
                bundle.layout.canvases.remove(id);
            }
        }
        let previous_teams = std::mem::take(&mut bundle.project.teams);
        for team in &self.teams {
            insert_team(bundle, team, previous_teams.get(&team.id))?;
        }
        // A team's box is drawn on the project's canvas; a removed team's goes.
        for id in previous_teams.keys() {
            if !team_ids.contains(id)
                && let Some(canvas) = bundle.layout.canvases.get_mut(&bundle.project.project_id)
            {
                canvas.nodes.remove(id);
            }
        }
        for entrypoint in &self.entrypoints {
            insert_entrypoint(bundle, entrypoint, previous_entrypoints.get(&entrypoint.id))?;
        }
        for (key, requirement) in previous_credentials {
            if let Some(slot) = bundle.project.credential_requirements.get_mut(&key) {
                *slot = requirement;
            }
        }
        match &self.tests {
            Some(tests) => {
                // Removing an entrypoint on the canvas removes its tests with it.
                let kept = tests
                    .iter()
                    .filter(|suite| entrypoint_ids.contains(&suite.entrypoint_id))
                    .cloned()
                    .collect::<Vec<_>>();
                apply_test_suites(bundle, &kept)?;
            }
            None => bundle
                .project
                .evaluation_suites
                .retain(|suite| entrypoint_ids.contains(&suite.entrypoint_id)),
        }
        Ok(())
    }
}

fn ensure_projection_is_lossless(
    bundle: &StudioProjectBundle,
    agents: &[AuthoringAgent],
    workflows: &[AuthoringWorkflow],
    teams: &[AuthoringTeam],
    entrypoints: &[AuthoringManualEntrypoint],
    toolsets: &[AuthoringToolset],
) -> Result<(), AuthoringProjectionError> {
    let mut expected = SelfContainedProjection::new(bundle.project.project_id);
    for toolset in toolsets {
        insert_toolset(
            &mut expected.bundle,
            toolset,
            bundle.project.toolsets.get(&toolset.id),
        )?;
    }
    for agent in agents {
        insert_agent(&mut expected.bundle, agent)?;
    }
    for workflow in workflows {
        insert_workflow(
            &mut expected.bundle,
            workflow,
            bundle.project.workflows.get(&workflow.id),
        )?;
    }
    for team in teams {
        insert_team(&mut expected.bundle, team, bundle.project.teams.get(&team.id))?;
    }
    for entrypoint in entrypoints {
        insert_entrypoint(
            &mut expected.bundle,
            entrypoint,
            bundle.project.entrypoints.get(&entrypoint.id),
        )?;
    }
    if expected.bundle.project.agents != bundle.project.agents {
        return Err(projection_error(
            "authoring.agent_configuration_unsupported",
            "an LLM agent contains settings outside the Sprint 4 editor",
        ));
    }
    if expected.bundle.project.teams != bundle.project.teams {
        return Err(projection_error(
            "authoring.team_configuration_unsupported",
            "a team contains settings outside the team editor",
        ));
    }
    if expected.bundle.project.workflows != bundle.project.workflows {
        return Err(projection_error(
            "authoring.workflow_configuration_unsupported",
            "a workflow contains settings outside the workflow editor",
        ));
    }
    if expected.bundle.project.entrypoints != bundle.project.entrypoints {
        return Err(projection_error(
            "authoring.entrypoint_configuration_unsupported",
            "a manual entrypoint contains settings outside the Sprint 4 editor",
        ));
    }
    if expected.bundle.project.toolsets != bundle.project.toolsets {
        return Err(projection_error(
            "authoring.toolset_configuration_unsupported",
            "a tool server contains settings outside the current inspector",
        ));
    }
    // The slots must be the ones the agents and tool servers need. How a slot
    // is described is the author's to choose, and editing keeps it.
    if !expected
        .bundle
        .project
        .credential_requirements
        .keys()
        .eq(bundle.project.credential_requirements.keys())
    {
        return Err(projection_error(
            "authoring.credential_requirements_unsupported",
            "credential requirements contain entries no agent or tool server uses",
        ));
    }
    Ok(())
}

struct SelfContainedProjection {
    bundle: StudioProjectBundle,
}

impl SelfContainedProjection {
    fn new(project_id: Uuid) -> Self {
        Self {
            bundle: CanonicalAuthoringProject::blank(project_id, "projection"),
        }
    }
}

fn project_agent(
    bundle: &StudioProjectBundle,
    definition: &AgentDefinition,
) -> Result<AuthoringAgent, AuthoringProjectionError> {
    let position = agent_position(bundle, definition.id);
    let mut projected = AuthoringAgent {
        id: definition.id,
        name: definition.name.clone(),
        description: definition.description.clone(),
        kind: AuthoringAgentKind::Llm,
        provider: None,
        model: None,
        instruction: None,
        temperature: None,
        max_output_tokens: None,
        members: vec![],
        shared_state: None,
        max_iterations: None,
        condition: None,
        if_true: None,
        if_false: None,
        routes: vec![],
        default_route: None,
        code_runtime: None,
        max_error_chars: None,
        toolsets: vec![],
        ask_before_tools: false,
        ask_toolsets: Vec::new(),
        x: position.0,
        y: position.1,
    };
    match &definition.spec {
        AgentSpec::Llm(spec) => {
            projected.kind = AuthoringAgentKind::Llm;
            project_model_core(&mut projected, &spec.core)?;
            if spec.tool_execution_strategy != ToolExecutionStrategy::Auto || spec.sandbox.is_some()
            {
                return Err(unsupported_agent_configuration());
            }
        }
        AgentSpec::CodeAct(spec) => {
            projected.kind = AuthoringAgentKind::CodeAct;
            project_model_core(&mut projected, &spec.core)?;
            if !spec.code_runtime.sandbox.network_hosts.is_empty()
                || spec.code_runtime.sandbox.max_memory_bytes.is_some()
                || spec.code_runtime.sandbox.timeout_ms != Some(30_000)
            {
                return Err(unsupported_agent_configuration());
            }
            projected.code_runtime = Some(spec.code_runtime.runtime.to_string());
            projected.max_error_chars = Some(spec.max_error_chars);
        }
        AgentSpec::Sequential(spec) => {
            projected.kind = AuthoringAgentKind::Sequential;
            projected.members = project_runnables(&spec.members)?;
        }
        AgentSpec::Parallel(spec) => {
            projected.kind = AuthoringAgentKind::Parallel;
            projected.members = project_runnables(&spec.members)?;
            projected.shared_state = Some(match spec.shared_state {
                SharedStatePolicy::Isolated => AuthoringSharedStatePolicy::Isolated,
                SharedStatePolicy::Shared => AuthoringSharedStatePolicy::Shared,
                SharedStatePolicy::Merge => AuthoringSharedStatePolicy::Merge,
            });
        }
        AgentSpec::Loop(spec) => {
            projected.kind = AuthoringAgentKind::Loop;
            projected.members = project_runnables(&spec.members)?;
            projected.max_iterations = Some(spec.max_iterations);
        }
        AgentSpec::Conditional(spec) => {
            projected.kind = AuthoringAgentKind::Conditional;
            let ConditionSpec::Expression { expression } = &spec.condition else {
                return Err(projection_error(
                    "authoring.condition_binding_unsupported",
                    "the editor supports declarative condition expressions",
                ));
            };
            projected.condition = Some(expression.clone());
            projected.if_true = Some(project_runnable(&spec.if_true)?);
            projected.if_false = spec.if_false.as_ref().map(project_runnable).transpose()?;
        }
        AgentSpec::LlmConditional(spec) => {
            projected.kind = AuthoringAgentKind::LlmConditional;
            projected.provider = Some(spec.model.provider.to_string());
            projected.model = Some(spec.model.model.clone());
            let InstructionBinding::Static(instruction) = &spec.instruction else {
                return Err(projection_error(
                    "authoring.instruction_binding_unsupported",
                    "the editor supports only a static routing instruction",
                ));
            };
            projected.instruction = Some(instruction.clone());
            projected.routes = spec
                .routes
                .iter()
                .map(|(label, runnable)| {
                    Ok(AuthoringRoute {
                        label: label.clone(),
                        runnable: project_runnable(runnable)?,
                    })
                })
                .collect::<Result<_, AuthoringProjectionError>>()?;
            projected.default_route = spec
                .default_route
                .as_ref()
                .map(project_runnable)
                .transpose()?;
        }
        AgentSpec::Realtime(_) | AgentSpec::Custom(_) | AgentSpec::Remote(_) => {
            return Err(projection_error(
                "authoring.agent_kind_unsupported",
                "realtime, custom, and remote agents enter the editor in Sprint 8",
            ));
        }
    }
    if definition.interface != AgentInterfaceContract::default()
        || definition.skills != SkillPolicy::default()
        || definition.hooks != AgentHooks::default()
        || definition.execution_requirements != AgentExecutionRequirements::default()
        || !definition.annotations.is_empty()
    {
        return Err(unsupported_agent_configuration());
    }
    Ok(projected)
}

fn project_model_core(
    projected: &mut AuthoringAgent,
    core: &ModelAgentCore,
) -> Result<(), AuthoringProjectionError> {
    let InstructionBinding::Static(instruction) = &core.prompt.instruction else {
        return Err(projection_error(
            "authoring.instruction_binding_unsupported",
            "the editor supports only a static instruction",
        ));
    };
    let expected = default_model_core(
        core.model.clone(),
        instruction.clone(),
        core.generation.temperature,
        core.generation.max_output_tokens,
        core.toolsets.clone(),
        match core.tool_reliability.confirmation {
            ConfirmationPolicy::Never => false,
            ConfirmationPolicy::Always => true,
            ConfirmationPolicy::Selected(_) => {
                return Err(projection_error(
                    "authoring.confirmation_selection_unsupported",
                    "the editor asks before every tool or none; approval for selected tools is not editable yet",
                ));
            }
        },
    );
    if &expected != core {
        return Err(unsupported_agent_configuration());
    }
    projected.ask_before_tools = core.tool_reliability.confirmation == ConfirmationPolicy::Always;
    projected.toolsets = core
        .toolsets
        .iter()
        .map(|reference| reference.toolset_id)
        .collect();
    projected.ask_toolsets = core
        .toolsets
        .iter()
        .filter_map(|reference| match &reference.confirmation {
            ToolsetConfirmation::Never => None,
            ToolsetConfirmation::All => Some(AuthoringToolsetApproval {
                toolset_id: reference.toolset_id,
                tools: Vec::new(),
            }),
            ToolsetConfirmation::Tools(tools) => Some(AuthoringToolsetApproval {
                toolset_id: reference.toolset_id,
                tools: tools.iter().cloned().collect(),
            }),
        })
        .collect();
    projected.provider = Some(core.model.provider.to_string());
    projected.model = Some(core.model.model.clone());
    projected.instruction = Some(instruction.clone());
    projected.temperature = core.generation.temperature;
    projected.max_output_tokens = core.generation.max_output_tokens;
    Ok(())
}

fn project_runnables(
    values: &[RunnableRef],
) -> Result<Vec<AuthoringRunnableRef>, AuthoringProjectionError> {
    values.iter().map(project_runnable).collect()
}

fn project_runnable(value: &RunnableRef) -> Result<AuthoringRunnableRef, AuthoringProjectionError> {
    let (kind, source) = match value {
        RunnableRef::Agent(source) => (AuthoringRunnableKind::Agent, source),
        RunnableRef::Workflow(source) => (AuthoringRunnableKind::Workflow, source),
        RunnableRef::Team(source) => (AuthoringRunnableKind::Team, source),
    };
    let ComponentSourceRef::Local { component_id } = source else {
        return Err(projection_error(
            "authoring.package_reference_unsupported",
            "package references enter the editor in the reusable-components sprint",
        ));
    };
    Ok(AuthoringRunnableRef {
        kind,
        component_id: *component_id,
    })
}

fn unsupported_agent_configuration() -> AuthoringProjectionError {
    projection_error(
        "authoring.agent_configuration_unsupported",
        "the agent contains settings outside the current inspector",
    )
}

fn project_toolset(
    definition: &ToolsetDefinition,
) -> Result<AuthoringToolset, AuthoringProjectionError> {
    match &definition.spec {
        ToolsetSpec::Mcp {
            command,
            arguments,
            credentials,
        } => Ok(AuthoringToolset {
            id: definition.id,
            key: definition.key.to_string(),
            name: definition.name.clone(),
            command: command.clone(),
            arguments: arguments.clone(),
            credentials: credentials
                .iter()
                .map(|credential| credential.key.to_string())
                .collect(),
            url: None,
            headers: Vec::new(),
            builtin: None,
        }),
        ToolsetSpec::McpRemote { url, headers } => Ok(AuthoringToolset {
            id: definition.id,
            key: definition.key.to_string(),
            name: definition.name.clone(),
            command: String::new(),
            arguments: Vec::new(),
            credentials: Vec::new(),
            url: Some(url.clone()),
            headers: headers
                .iter()
                .map(|header| AuthoringToolsetHeader {
                    name: header.name.clone(),
                    credential: header.credential.key.to_string(),
                    prefix: header.prefix.clone(),
                })
                .collect(),
            builtin: None,
        }),
        ToolsetSpec::Builtin { adapter, .. } => Ok(AuthoringToolset {
            id: definition.id,
            key: definition.key.to_string(),
            name: definition.name.clone(),
            command: String::new(),
            arguments: Vec::new(),
            credentials: Vec::new(),
            url: None,
            headers: Vec::new(),
            builtin: Some(adapter.to_string()),
        }),
        ToolsetSpec::Static { .. } | ToolsetSpec::Extension { .. } => Err(projection_error(
            "authoring.toolset_kind_unsupported",
            "the editor shows MCP tool servers; static and extension toolsets are not editable yet",
        )),
    }
}

/// Write one MCP tool server, declaring the credential slots it names.
/// `previous` supplies what the editor does not show (annotations).
fn insert_toolset(
    bundle: &mut StudioProjectBundle,
    toolset: &AuthoringToolset,
    previous: Option<&ToolsetDefinition>,
) -> Result<(), AuthoringProjectionError> {
    let key = StableKey::new(toolset.key.clone())
        .map_err(|message| projection_error("authoring.toolset_key_invalid", message))?;
    let mut declare = |credential: &str| -> Result<CredentialRequirementRef, AuthoringProjectionError> {
        let credential_key = StableKey::new(credential.to_owned())
            .map_err(|message| projection_error("authoring.credential_key_invalid", message))?;
        bundle
            .project
            .credential_requirements
            .entry(credential_key.clone())
            .or_insert_with(|| CredentialRequirement {
                key: credential_key.clone(),
                description: format!("{} tool server credential", toolset.name),
                format: CredentialFormat::ApiKey,
                required: true,
                allowed_scopes: BTreeSet::new(),
            });
        Ok(CredentialRequirementRef {
            key: credential_key,
        })
    };
    let builtin = toolset.builtin.as_deref().map(str::trim).filter(|adapter| !adapter.is_empty());
    let spec = match toolset.url.as_deref().map(str::trim) {
        // A built-in toolset keeps whatever config the file had: the editor
        // shows the switch, not the settings.
        _ if builtin.is_some() => ToolsetSpec::Builtin {
            adapter: StableKey::new(builtin.unwrap_or_default().to_owned())
                .map_err(|message| projection_error("authoring.toolset_adapter_invalid", message))?,
            config: match previous.map(|definition| &definition.spec) {
                Some(ToolsetSpec::Builtin { config, .. }) => config.clone(),
                _ => BTreeMap::new(),
            },
        },
        Some(url) if !url.is_empty() => ToolsetSpec::McpRemote {
            url: url.to_owned(),
            headers: toolset
                .headers
                .iter()
                .map(|header| {
                    Ok(McpHeader {
                        name: header.name.trim().to_owned(),
                        credential: declare(header.credential.trim())?,
                        prefix: header.prefix.clone(),
                    })
                })
                .collect::<Result<_, AuthoringProjectionError>>()?,
        },
        _ => ToolsetSpec::Mcp {
            command: toolset.command.clone(),
            arguments: toolset.arguments.clone(),
            credentials: toolset
                .credentials
                .iter()
                .map(|credential| declare(credential))
                .collect::<Result<_, _>>()?,
        },
    };
    bundle.project.toolsets.insert(
        toolset.id,
        ToolsetDefinition {
            id: toolset.id,
            key,
            name: toolset.name.clone(),
            spec,
            annotations: previous
                .map(|definition| definition.annotations.clone())
                .unwrap_or_default(),
        },
    );
    Ok(())
}

fn project_entrypoint(
    definition: &EntrypointDefinition,
) -> Result<AuthoringManualEntrypoint, AuthoringProjectionError> {
    let (agent_id, workflow_id, team_id) = match definition.runnable {
        RunnableRef::Agent(ComponentSourceRef::Local { component_id }) => {
            (Some(component_id), None, None)
        }
        RunnableRef::Workflow(ComponentSourceRef::Local { component_id }) => {
            (None, Some(component_id), None)
        }
        RunnableRef::Team(ComponentSourceRef::Local { component_id }) => {
            (None, None, Some(component_id))
        }
        _ => {
            return Err(projection_error(
                "authoring.entrypoint_runnable_unsupported",
                "an entrypoint the editor shows runs a local agent, workflow or team",
            ));
        }
    };
    let [activation] = definition.activations.as_slice() else {
        return Err(projection_error(
            "authoring.activation_count_unsupported",
            "the Sprint 4 entrypoint requires exactly one manual activation",
        ));
    };
    let ActivationKind::Manual { mode } = activation.kind else {
        return Err(projection_error(
            "authoring.activation_kind_unsupported",
            "the Sprint 4 entrypoint supports only manual activation",
        ));
    };
    Ok(AuthoringManualEntrypoint {
        id: definition.id,
        activation_id: activation.id,
        key: definition.key.to_string(),
        name: definition.name.clone(),
        mode: match mode {
            ManualMode::SingleTurn => AuthoringManualMode::SingleTurn,
            ManualMode::Conversation => AuthoringManualMode::Conversation,
        },
        agent_id,
        workflow_id,
        team_id,
        starters: (!definition.starters.is_empty()).then(|| definition.starters.clone()),
    })
}

fn insert_agent(
    bundle: &mut StudioProjectBundle,
    agent: &AuthoringAgent,
) -> Result<(), AuthoringProjectionError> {
    validate_empty_fields(agent)?;
    let spec = match agent.kind {
        AuthoringAgentKind::Llm => AgentSpec::Llm(LlmAgentSpec {
            core: authored_model_core(bundle, agent)?,
            tool_execution_strategy: ToolExecutionStrategy::Auto,
            sandbox: None,
        }),
        AuthoringAgentKind::CodeAct => {
            let runtime = required_text(agent.code_runtime.as_deref(), "code runtime")?;
            AgentSpec::CodeAct(CodeActAgentSpec {
                core: authored_model_core(bundle, agent)?,
                code_runtime: CodeRuntimeRequirement {
                    runtime: StableKey::new(runtime).map_err(|message| {
                        projection_error("authoring.code_runtime_invalid", message)
                    })?,
                    sandbox: SandboxRequirement {
                        runtime: StableKey::new("process").expect("static key"),
                        network_hosts: BTreeSet::new(),
                        max_memory_bytes: None,
                        timeout_ms: Some(30_000),
                    },
                },
                max_error_chars: agent.max_error_chars.ok_or_else(|| {
                    projection_error(
                        "authoring.max_error_chars_missing",
                        "CodeAct requires a maximum error length",
                    )
                })?,
            })
        }
        AuthoringAgentKind::Sequential => AgentSpec::Sequential(SequentialAgentSpec {
            members: authored_runnables(&agent.members),
        }),
        AuthoringAgentKind::Parallel => AgentSpec::Parallel(ParallelAgentSpec {
            members: authored_runnables(&agent.members),
            shared_state: match agent.shared_state.ok_or_else(|| {
                projection_error(
                    "authoring.shared_state_missing",
                    "Parallel requires a shared-state policy",
                )
            })? {
                AuthoringSharedStatePolicy::Isolated => SharedStatePolicy::Isolated,
                AuthoringSharedStatePolicy::Shared => SharedStatePolicy::Shared,
                AuthoringSharedStatePolicy::Merge => SharedStatePolicy::Merge,
            },
        }),
        AuthoringAgentKind::Loop => AgentSpec::Loop(LoopAgentSpec {
            members: authored_runnables(&agent.members),
            max_iterations: agent.max_iterations.ok_or_else(|| {
                projection_error(
                    "authoring.max_iterations_missing",
                    "Loop requires a maximum iteration count",
                )
            })?,
        }),
        AuthoringAgentKind::Conditional => AgentSpec::Conditional(ConditionalAgentSpec {
            condition: ConditionSpec::Expression {
                expression: required_text(agent.condition.as_deref(), "condition expression")?
                    .into(),
            },
            if_true: authored_runnable(agent.if_true.as_ref().ok_or_else(|| {
                projection_error(
                    "authoring.if_true_missing",
                    "Conditional requires a true branch",
                )
            })?),
            if_false: agent.if_false.as_ref().map(authored_runnable),
        }),
        AuthoringAgentKind::LlmConditional => {
            if agent.routes.is_empty() {
                return Err(projection_error(
                    "authoring.routes_empty",
                    "LLM-Conditional requires at least one labelled route",
                ));
            }
            let model = authored_model_requirement(bundle, agent)?;
            let instruction = required_text(agent.instruction.as_deref(), "routing instruction")?;
            let mut routes = BTreeMap::new();
            for route in &agent.routes {
                let label = required_text(Some(&route.label), "route label")?;
                if routes
                    .insert(label.into(), authored_runnable(&route.runnable))
                    .is_some()
                {
                    return Err(projection_error(
                        "authoring.route_duplicate",
                        format!("route label `{label}` is used more than once"),
                    ));
                }
            }
            AgentSpec::LlmConditional(LlmConditionalAgentSpec {
                model,
                instruction: InstructionBinding::Static(instruction.into()),
                routes,
                default_route: agent.default_route.as_ref().map(authored_runnable),
            })
        }
    };
    bundle.project.agents.insert(
        agent.id,
        AgentDefinition {
            id: agent.id,
            name: agent.name.clone(),
            description: agent.description.clone(),
            interface: AgentInterfaceContract::default(),
            spec,
            skills: SkillPolicy::default(),
            hooks: AgentHooks::default(),
            execution_requirements: AgentExecutionRequirements::default(),
            annotations: BTreeMap::new(),
        },
    );
    bundle
        .layout
        .canvases
        .entry(bundle.project.project_id)
        .or_default()
        .nodes
        .entry(agent.id)
        .and_modify(|layout| {
            layout.x = agent.x;
            layout.y = agent.y;
        })
        .or_insert(NodeLayout {
            x: agent.x,
            y: agent.y,
            width: None,
            height: None,
            collapsed: false,
        });
    Ok(())
}

fn authored_model_core(
    bundle: &mut StudioProjectBundle,
    agent: &AuthoringAgent,
) -> Result<ModelAgentCore, AuthoringProjectionError> {
    let model = authored_model_requirement(bundle, agent)?;
    let instruction = required_text(agent.instruction.as_deref(), "instruction")?;
    Ok(default_model_core(
        model,
        instruction.into(),
        agent.temperature,
        agent.max_output_tokens,
        agent
            .toolsets
            .iter()
            .map(|toolset_id| ToolsetRef {
                toolset_id: *toolset_id,
                confirmation: agent
                    .ask_toolsets
                    .iter()
                    .find(|approval| approval.toolset_id == *toolset_id)
                    .map_or(ToolsetConfirmation::Never, |approval| {
                        let tools = approval
                            .tools
                            .iter()
                            .map(|tool| tool.trim())
                            .filter(|tool| !tool.is_empty())
                            .map(str::to_owned)
                            .collect::<BTreeSet<_>>();
                        if tools.is_empty() {
                            ToolsetConfirmation::All
                        } else {
                            ToolsetConfirmation::Tools(tools)
                        }
                    }),
            })
            .collect(),
        agent.ask_before_tools,
    ))
}

fn default_model_core(
    model: ModelRequirement,
    instruction: String,
    temperature: Option<f32>,
    max_output_tokens: Option<u32>,
    toolsets: Vec<ToolsetRef>,
    ask_before_tools: bool,
) -> ModelAgentCore {
    ModelAgentCore {
        model,
        prompt: PromptPolicy {
            instruction: InstructionBinding::Static(instruction),
            global_instruction: None,
        },
        history: HistoryPolicy::Full,
        tools: vec![],
        toolsets,
        delegates: vec![],
        generation: GenerationConfig {
            temperature,
            max_output_tokens,
            ..Default::default()
        },
        limits: ModelLoopLimits {
            max_iterations: 10,
            tool_timeout: DurationSpec { millis: 30_000 },
        },
        tool_reliability: ToolReliabilityPolicy {
            confirmation: if ask_before_tools {
                ConfirmationPolicy::Always
            } else {
                ConfirmationPolicy::Never
            },
            default_retry: RetryPolicy::default(),
            per_tool_retry: BTreeMap::new(),
            circuit_breaker_threshold: None,
        },
        transfer_policy: TransferPolicy::default(),
        guardrails: GuardrailPolicy::default(),
        plugins: vec![],
    }
}

fn authored_model_requirement(
    bundle: &mut StudioProjectBundle,
    agent: &AuthoringAgent,
) -> Result<ModelRequirement, AuthoringProjectionError> {
    let provider_text = required_text(agent.provider.as_deref(), "provider")?;
    let provider = StableKey::new(provider_text)
        .map_err(|message| projection_error("authoring.provider_invalid", message))?;
    let credential_key = StableKey::new(format!("{}_key", provider.as_str()))
        .map_err(|message| projection_error("authoring.credential_key_invalid", message))?;
    bundle
        .project
        .credential_requirements
        .entry(credential_key.clone())
        .or_insert_with(|| CredentialRequirement {
            key: credential_key.clone(),
            description: format!("{provider_text} model provider credential"),
            format: CredentialFormat::ApiKey,
            required: true,
            allowed_scopes: BTreeSet::new(),
        });
    Ok(ModelRequirement {
        provider,
        model: required_text(agent.model.as_deref(), "model")?.into(),
        credential: Some(CredentialRequirementRef {
            key: credential_key,
        }),
    })
}

fn authored_runnables(values: &[AuthoringRunnableRef]) -> Vec<RunnableRef> {
    values.iter().map(authored_runnable).collect()
}

fn authored_runnable(value: &AuthoringRunnableRef) -> RunnableRef {
    let source = ComponentSourceRef::Local {
        component_id: value.component_id,
    };
    match value.kind {
        AuthoringRunnableKind::Agent => RunnableRef::Agent(source),
        AuthoringRunnableKind::Workflow => RunnableRef::Workflow(source),
        AuthoringRunnableKind::Team => RunnableRef::Team(source),
    }
}

fn required_text<'a>(
    value: Option<&'a str>,
    field: &str,
) -> Result<&'a str, AuthoringProjectionError> {
    value
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            projection_error(
                format!("authoring.{}_missing", field.replace(' ', "_")),
                format!("{field} is required"),
            )
        })
}

fn validate_empty_fields(agent: &AuthoringAgent) -> Result<(), AuthoringProjectionError> {
    let model_kind = matches!(
        agent.kind,
        AuthoringAgentKind::Llm | AuthoringAgentKind::CodeAct
    );
    let router_kind = agent.kind == AuthoringAgentKind::LlmConditional;
    if !model_kind
        && !router_kind
        && (agent.provider.is_some()
            || agent.model.is_some()
            || agent.instruction.is_some()
            || agent.temperature.is_some()
            || agent.max_output_tokens.is_some())
    {
        return Err(projection_error(
            "authoring.kind_fields_incompatible",
            "model fields are not valid for this agent kind",
        ));
    }
    if router_kind && (agent.temperature.is_some() || agent.max_output_tokens.is_some()) {
        return Err(projection_error(
            "authoring.kind_fields_incompatible",
            "generation fields are not exposed for LLM-Conditional",
        ));
    }
    if !model_kind && !agent.toolsets.is_empty() {
        return Err(projection_error(
            "authoring.kind_fields_incompatible",
            "only LLM and CodeAct agents take tool servers",
        ));
    }
    let member_kind = matches!(
        agent.kind,
        AuthoringAgentKind::Sequential | AuthoringAgentKind::Parallel | AuthoringAgentKind::Loop
    );
    if !member_kind && !agent.members.is_empty() {
        return Err(incompatible_kind_field("members"));
    }
    if agent.kind != AuthoringAgentKind::Parallel && agent.shared_state.is_some() {
        return Err(incompatible_kind_field("shared_state"));
    }
    if agent.kind != AuthoringAgentKind::Loop && agent.max_iterations.is_some() {
        return Err(incompatible_kind_field("max_iterations"));
    }
    if agent.kind != AuthoringAgentKind::Conditional
        && (agent.condition.is_some() || agent.if_true.is_some() || agent.if_false.is_some())
    {
        return Err(incompatible_kind_field("conditional branches"));
    }
    if !router_kind && (!agent.routes.is_empty() || agent.default_route.is_some()) {
        return Err(incompatible_kind_field("routes"));
    }
    if agent.kind != AuthoringAgentKind::CodeAct
        && (agent.code_runtime.is_some() || agent.max_error_chars.is_some())
    {
        return Err(incompatible_kind_field("CodeAct runtime"));
    }
    Ok(())
}

fn incompatible_kind_field(field: &str) -> AuthoringProjectionError {
    projection_error(
        "authoring.kind_fields_incompatible",
        format!("{field} are not valid for this agent kind"),
    )
}

/// A new entrypoint's turn deadline. Long enough for a flow of several agents,
/// a web search and a long answer; Stop ends a turn sooner.
pub const DEFAULT_TURN_TIMEOUT_MS: u64 = 600_000;

fn insert_entrypoint(
    bundle: &mut StudioProjectBundle,
    entrypoint: &AuthoringManualEntrypoint,
    previous: Option<&EntrypointDefinition>,
) -> Result<(), AuthoringProjectionError> {
    let runnable = match (entrypoint.agent_id, entrypoint.workflow_id, entrypoint.team_id) {
        (Some(agent_id), None, None) => {
            if !bundle.project.agents.contains_key(&agent_id) {
                return Err(projection_error(
                    "authoring.entrypoint_agent_missing",
                    "manual entrypoint must reference the authored agent",
                ));
            }
            RunnableRef::Agent(ComponentSourceRef::Local {
                component_id: agent_id,
            })
        }
        (None, Some(workflow_id), None) => {
            if !bundle.project.workflows.contains_key(&workflow_id) {
                return Err(projection_error(
                    "authoring.entrypoint_workflow_missing",
                    "manual entrypoint must reference an authored workflow",
                ));
            }
            RunnableRef::Workflow(ComponentSourceRef::Local {
                component_id: workflow_id,
            })
        }
        (None, None, Some(team_id)) => {
            if !bundle.project.teams.contains_key(&team_id) {
                return Err(projection_error(
                    "authoring.entrypoint_team_missing",
                    "manual entrypoint must reference an authored team",
                ));
            }
            RunnableRef::Team(ComponentSourceRef::Local {
                component_id: team_id,
            })
        }
        _ => {
            return Err(projection_error(
                "authoring.entrypoint_target_invalid",
                "an entrypoint runs exactly one agent, workflow or team",
            ));
        }
    };
    let key = StableKey::new(entrypoint.key.clone())
        .map_err(|message| projection_error("authoring.entrypoint_key_invalid", message))?;
    let content = ContentContract {
        modalities: BTreeSet::from([ContentModality::Text]),
        mime_types: BTreeSet::from(["text/plain".into()]),
        structured_schema: None,
        stream: StreamContract {
            final_value: true,
            output_chunks: true,
            bidirectional_media: false,
        },
        max_payload_bytes: Some(1_048_576),
    };
    let mut definition = EntrypointDefinition {
            id: entrypoint.id,
            key,
            name: entrypoint.name.clone(),
            description: previous.and_then(|definition| definition.description.clone()),
            runnable,
            interface: EntrypointInterface {
                input: content.clone(),
                output: content,
                errors: ErrorContract::default(),
                validation: InterfaceValidationPolicy {
                    reject_invalid_input: true,
                    output_failure: OutputValidationFailure::Fail,
                    coercion_adapter: None,
                },
            },
            activations: vec![ActivationDefinition {
                id: entrypoint.activation_id,
                key: StableKey::new("manual").expect("static key"),
                kind: ActivationKind::Manual {
                    mode: match entrypoint.mode {
                        AuthoringManualMode::SingleTurn => ManualMode::SingleTurn,
                        AuthoringManualMode::Conversation => ManualMode::Conversation,
                    },
                },
            }],
            invocation: InvocationPolicy {
                allowed_streaming: BTreeSet::from([InvocationStreamingMode::Events]),
                default_streaming: InvocationStreamingMode::Events,
                confirmation: ConfirmationPolicy::Never,
                history_load_ceiling: Some(100),
                max_concurrent_tools: 2,
                queue_capacity: 8,
                provider_caching: ProviderCachingPolicy::Automatic,
                max_transfer_depth: 4,
                turn_timeout: DurationSpec { millis: DEFAULT_TURN_TIMEOUT_MS },
                max_cost_micros: None,
                max_tokens: Some(8_000),
                compaction: ContextCompactionPolicy::SlidingWindow { max_messages: 100 },
            },
            session: SessionPolicy {
                lifecycle: SessionLifecycle::Ephemeral,
                owner: SessionOwner::PlatformUser,
                key_policy: SessionKeyPolicy::ServerGenerated,
                ttl: Some(DurationSpec { millis: 3_600_000 }),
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
        };
    if let Some(previous) = previous {
        definition.invocation = previous.invocation.clone();
        definition.session = previous.session.clone();
        definition.starters = previous.starters.clone();
    }
    if let Some(starters) = &entrypoint.starters {
        definition.starters = starters
            .iter()
            .map(|starter| starter.trim().to_string())
            .filter(|starter| !starter.is_empty())
            .collect();
    }
    bundle.project.entrypoints.insert(entrypoint.id, definition);
    Ok(())
}

fn projection_error(
    code: impl Into<String>,
    message: impl Into<String>,
) -> AuthoringProjectionError {
    AuthoringProjectionError {
        code: code.into(),
        message: message.into(),
    }
}

/// Where an agent is drawn: its saved position; else, for an agent a workflow
/// step runs, where that step goes; else the default spot.
fn agent_position(bundle: &StudioProjectBundle, agent_id: Uuid) -> (f64, f64) {
    if let Some(layout) = bundle
        .layout
        .canvases
        .values()
        .find_map(|canvas| canvas.nodes.get(&agent_id))
    {
        return (layout.x, layout.y);
    }
    for workflow in bundle.project.workflows.values() {
        let WorkflowSpec::Declarative(graph) = &workflow.spec else {
            continue;
        };
        let step = graph.nodes.values().find(|node| {
            matches!(
                &node.spec,
                WorkflowNodeSpec::Agent(spec)
                    if spec.agent == RunnableRef::Agent(ComponentSourceRef::Local { component_id: agent_id })
            )
        });
        if let Some(step) = step {
            return step_position(bundle, workflow.id, graph, step.id);
        }
    }
    (240.0, 180.0)
}

/// A non-agent step's saved position, or one laid out by its distance from
/// the start, so a workflow written without a layout reads left to right.
fn step_position(
    bundle: &StudioProjectBundle,
    workflow_id: Uuid,
    graph: &DeclarativeGraphSpec,
    node_id: Uuid,
) -> (f64, f64) {
    if let Some(layout) = bundle
        .layout
        .canvases
        .get(&workflow_id)
        .and_then(|canvas| canvas.nodes.get(&node_id))
    {
        return (layout.x, layout.y);
    }
    let mut successors = BTreeMap::<Uuid, Vec<Uuid>>::new();
    let mut entries = Vec::new();
    for edge in &graph.edges {
        match edge {
            WorkflowEdge::Entry { targets } => entries.extend(targets.iter().copied()),
            WorkflowEdge::Direct {
                source,
                target: WorkflowTarget::Node(target),
            } => successors.entry(*source).or_default().push(*target),
            WorkflowEdge::Direct { .. } => {}
            WorkflowEdge::Conditional { source, routes, .. } => {
                for target in routes.values() {
                    if let WorkflowTarget::Node(target) = target {
                        successors.entry(*source).or_default().push(*target);
                    }
                }
            }
        }
    }
    let mut depth = BTreeMap::<Uuid, usize>::new();
    let mut queue = std::collections::VecDeque::new();
    for entry in entries {
        if graph.nodes.contains_key(&entry) && !depth.contains_key(&entry) {
            depth.insert(entry, 0);
            queue.push_back(entry);
        }
    }
    while let Some(node) = queue.pop_front() {
        let next = depth[&node] + 1;
        for successor in successors.get(&node).into_iter().flatten() {
            if graph.nodes.contains_key(successor) && !depth.contains_key(successor) {
                depth.insert(*successor, next);
                queue.push_back(*successor);
            }
        }
    }
    let unplaced = depth.values().max().map_or(0, |deepest| deepest + 1);
    let column = |id: &Uuid| depth.get(id).copied().unwrap_or(unplaced);
    let own = column(&node_id);
    let row = graph
        .nodes
        .keys()
        .filter(|id| column(id) == own)
        .position(|id| *id == node_id)
        .unwrap_or(0);
    (320.0 + own as f64 * 260.0, 120.0 + row as f64 * 150.0)
}

fn action_kind_name(action: &ActionSpec) -> &'static str {
    match action {
        ActionSpec::Trigger(_) => "trigger",
        ActionSpec::Http(_) => "HTTP",
        ActionSpec::Set(_) => "set",
        ActionSpec::Transform(_) => "transform",
        ActionSpec::Switch(_) => "switch",
        ActionSpec::Loop(_) => "loop",
        ActionSpec::Merge(_) => "merge",
        ActionSpec::Wait(_) => "wait",
        ActionSpec::Code(_) => "code",
        ActionSpec::Database(_) => "database",
        ActionSpec::Email(_) => "email",
        ActionSpec::Notification(_) => "notification",
        ActionSpec::Rss(_) => "RSS",
        ActionSpec::File(_) => "file",
    }
}

fn action_config(action: &ActionSpec) -> &ActionConfig {
    match action {
        ActionSpec::Trigger(config)
        | ActionSpec::Http(config)
        | ActionSpec::Set(config)
        | ActionSpec::Transform(config)
        | ActionSpec::Switch(config)
        | ActionSpec::Loop(config)
        | ActionSpec::Merge(config)
        | ActionSpec::Wait(config)
        | ActionSpec::Code(config)
        | ActionSpec::Database(config)
        | ActionSpec::Email(config)
        | ActionSpec::Notification(config)
        | ActionSpec::Rss(config)
        | ActionSpec::File(config) => config,
    }
}

fn project_workflow(
    bundle: &StudioProjectBundle,
    definition: &WorkflowDefinition,
) -> Result<AuthoringWorkflow, AuthoringProjectionError> {
    let WorkflowSpec::Declarative(graph) = &definition.spec else {
        return Err(projection_error(
            "authoring.workflow_kind_unsupported",
            "a functional workflow is Rust code; the editor shows declarative workflows",
        ));
    };
    let nodes = graph
        .nodes
        .values()
        .map(|node| {
            let (kind, agent_id, values) = match &node.spec {
                WorkflowNodeSpec::Agent(spec) => {
                    let RunnableRef::Agent(ComponentSourceRef::Local { component_id }) =
                        &spec.agent
                    else {
                        return Err(projection_error(
                            "authoring.workflow_step_runnable_unsupported",
                            "an agent step the editor shows runs one of the project's agents",
                        ));
                    };
                    (AuthoringWorkflowNodeKind::Agent, Some(*component_id), BTreeMap::new())
                }
                WorkflowNodeSpec::Passthrough => {
                    (AuthoringWorkflowNodeKind::Passthrough, None, BTreeMap::new())
                }
                WorkflowNodeSpec::Action(action) => {
                    let kind = match action.as_ref() {
                        ActionSpec::Trigger(_) => AuthoringWorkflowNodeKind::Trigger,
                        ActionSpec::Set(_) => AuthoringWorkflowNodeKind::Set,
                        ActionSpec::Transform(_) => AuthoringWorkflowNodeKind::Transform,
                        ActionSpec::Switch(_) => AuthoringWorkflowNodeKind::Switch,
                        ActionSpec::Loop(_) => AuthoringWorkflowNodeKind::Loop,
                        ActionSpec::Merge(_) => AuthoringWorkflowNodeKind::Merge,
                        ActionSpec::Wait(_) => AuthoringWorkflowNodeKind::Wait,
                        other => {
                            return Err(projection_error(
                                "authoring.workflow_action_unsupported",
                                format!(
                                    "{} steps cannot be built by the native target yet, so the editor does not offer them",
                                    action_kind_name(other)
                                ),
                            ));
                        }
                    };
                    (kind, None, action_config(action).values.clone())
                }
                WorkflowNodeSpec::Team(_)
                | WorkflowNodeSpec::Subgraph(_)
                | WorkflowNodeSpec::Function(_) => {
                    return Err(projection_error(
                        "authoring.workflow_step_unsupported",
                        "team, subgraph and function steps are not in the workflow editor yet",
                    ));
                }
            };
            let (x, y) = match agent_id {
                Some(agent_id) => agent_position(bundle, agent_id),
                None => step_position(bundle, definition.id, graph, node.id),
            };
            let fan_in = match node.graph_policy.fan_in.as_ref().map(|policy| &policy.mode) {
                None => None,
                Some(FanInMode::Collect) => Some(AuthoringFanIn::Collect),
                Some(FanInMode::MapMerge) => Some(AuthoringFanIn::MapMerge),
                Some(FanInMode::First) => Some(AuthoringFanIn::First),
                Some(FanInMode::Extension { .. }) => {
                    return Err(projection_error(
                        "authoring.workflow_fan_in_unsupported",
                        "an extension fan-in is not in the workflow editor",
                    ));
                }
            };
            Ok(AuthoringWorkflowNode {
                id: node.id,
                key: node.runtime_name.to_string(),
                name: node.name.clone(),
                kind,
                agent_id,
                values,
                fan_in,
                x,
                y,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let target = |target: &WorkflowTarget| match target {
        WorkflowTarget::Node(id) => Some(*id),
        WorkflowTarget::End => None,
    };
    let edges = graph
        .edges
        .iter()
        .map(|edge| {
            Ok(match edge {
                WorkflowEdge::Entry { targets } => AuthoringWorkflowEdge::Entry {
                    targets: targets.clone(),
                },
                WorkflowEdge::Direct { source, target: to } => AuthoringWorkflowEdge::Direct {
                    source: *source,
                    target: target(to),
                },
                WorkflowEdge::Conditional {
                    source,
                    router,
                    routes,
                } => AuthoringWorkflowEdge::Conditional {
                    source: *source,
                    router: match router {
                        RouterSpec::StateField { field } => AuthoringWorkflowRouter::StateField {
                            field: field.clone(),
                        },
                        RouterSpec::BooleanField { field } => {
                            AuthoringWorkflowRouter::BooleanField {
                                field: field.clone(),
                            }
                        }
                        RouterSpec::MaximumIterations { maximum } => {
                            AuthoringWorkflowRouter::MaximumIterations { maximum: *maximum }
                        }
                        RouterSpec::ErrorPresence => AuthoringWorkflowRouter::ErrorPresence,
                        RouterSpec::ToolCallPresence { .. }
                        | RouterSpec::Expression { .. }
                        | RouterSpec::Extension { .. } => {
                            return Err(projection_error(
                                "authoring.workflow_router_unsupported",
                                "tool-call, expression and extension routers are not in the workflow editor",
                            ));
                        }
                    },
                    routes: routes
                        .iter()
                        .map(|(label, to)| AuthoringWorkflowRoute {
                            label: label.clone(),
                            target: target(to),
                        })
                        .collect(),
                },
            })
        })
        .collect::<Result<Vec<_>, AuthoringProjectionError>>()?;
    Ok(AuthoringWorkflow {
        id: definition.id,
        name: definition.name.clone(),
        description: definition.description.clone(),
        nodes,
        edges,
        channels: graph.state.channels.keys().cloned().collect(),
    })
}

/// Write one workflow. `previous` supplies what the editor does not show.
fn insert_workflow(
    bundle: &mut StudioProjectBundle,
    workflow: &AuthoringWorkflow,
    previous: Option<&WorkflowDefinition>,
) -> Result<(), AuthoringProjectionError> {
    let previous_graph = previous.and_then(|definition| match &definition.spec {
        WorkflowSpec::Declarative(graph) => Some(graph),
        WorkflowSpec::Functional(_) => None,
    });
    let mut nodes = BTreeMap::new();
    for node in &workflow.nodes {
        let runtime_name = StableKey::new(node.key.clone())
            .map_err(|message| projection_error("authoring.workflow_step_key_invalid", message))?;
        let before = previous_graph.and_then(|graph| graph.nodes.get(&node.id));
        if node.kind != AuthoringWorkflowNodeKind::Agent && node.agent_id.is_some() {
            return Err(incompatible_kind_field("an agent"));
        }
        let spec = match node.kind {
            AuthoringWorkflowNodeKind::Agent => {
                let agent_id = node
                    .agent_id
                    .filter(|agent_id| bundle.project.agents.contains_key(agent_id))
                    .ok_or_else(|| {
                        projection_error(
                            "authoring.workflow_step_agent_missing",
                            format!("agent step `{}` must run one of the project's agents", node.key),
                        )
                    })?;
                if !node.values.is_empty() {
                    return Err(incompatible_kind_field("action settings"));
                }
                let (input_mapping, output_mapping) = match before.map(|before| &before.spec) {
                    Some(WorkflowNodeSpec::Agent(spec)) => {
                        (spec.input_mapping.clone(), spec.output_mapping.clone())
                    }
                    _ => (BTreeMap::new(), BTreeMap::new()),
                };
                WorkflowNodeSpec::Agent(AgentNodeSpec {
                    agent: RunnableRef::Agent(ComponentSourceRef::Local {
                        component_id: agent_id,
                    }),
                    input_mapping,
                    output_mapping,
                })
            }
            AuthoringWorkflowNodeKind::Passthrough => {
                if !node.values.is_empty() {
                    return Err(incompatible_kind_field("action settings"));
                }
                WorkflowNodeSpec::Passthrough
            }
            kind => {
                // Error policy, timeout, skip condition and the rest of the
                // action's settings stay as the file had them.
                let mut config = match before.map(|before| &before.spec) {
                    Some(WorkflowNodeSpec::Action(action)) => action_config(action).clone(),
                    _ => ActionConfig::default(),
                };
                config.values = node.values.clone();
                WorkflowNodeSpec::Action(Box::new(match kind {
                    AuthoringWorkflowNodeKind::Trigger => ActionSpec::Trigger(config),
                    AuthoringWorkflowNodeKind::Set => ActionSpec::Set(config),
                    AuthoringWorkflowNodeKind::Transform => ActionSpec::Transform(config),
                    AuthoringWorkflowNodeKind::Switch => ActionSpec::Switch(config),
                    AuthoringWorkflowNodeKind::Loop => ActionSpec::Loop(config),
                    AuthoringWorkflowNodeKind::Merge => ActionSpec::Merge(config),
                    AuthoringWorkflowNodeKind::Wait => ActionSpec::Wait(config),
                    AuthoringWorkflowNodeKind::Agent | AuthoringWorkflowNodeKind::Passthrough => {
                        unreachable!("handled above")
                    }
                }))
            }
        };
        let mut graph_policy = before
            .map(|before| before.graph_policy.clone())
            .unwrap_or_default();
        // The mode is edited; a minimum count or timeout the file set stays.
        graph_policy.fan_in = node.fan_in.map(|mode| {
            let kept = graph_policy.fan_in.take();
            FanInPolicy {
                mode: match mode {
                    AuthoringFanIn::Collect => FanInMode::Collect,
                    AuthoringFanIn::MapMerge => FanInMode::MapMerge,
                    AuthoringFanIn::First => FanInMode::First,
                },
                minimum_predecessors: kept.as_ref().and_then(|policy| policy.minimum_predecessors),
                timeout: kept.and_then(|policy| policy.timeout),
            }
        });
        let step = WorkflowNode {
            id: node.id,
            runtime_name,
            name: node.name.clone(),
            spec,
            graph_policy,
            ports: before.map(|before| before.ports.clone()).unwrap_or_default(),
            annotations: before.map(|before| before.annotations.clone()).unwrap_or_default(),
        };
        if nodes.insert(node.id, step).is_some() {
            return Err(projection_error(
                "authoring.identity_duplicate",
                "step IDs must be unique within a workflow",
            ));
        }
    }
    let step = |id: &Uuid| -> Result<Uuid, AuthoringProjectionError> {
        if nodes.contains_key(id) {
            Ok(*id)
        } else {
            Err(projection_error(
                "authoring.workflow_edge_step_missing",
                format!("a connection in workflow `{}` names a step it does not have", workflow.name),
            ))
        }
    };
    let target = |id: &Option<Uuid>| -> Result<WorkflowTarget, AuthoringProjectionError> {
        Ok(match id {
            Some(id) => WorkflowTarget::Node(step(id)?),
            None => WorkflowTarget::End,
        })
    };
    let mut edges = Vec::with_capacity(workflow.edges.len());
    for edge in &workflow.edges {
        edges.push(match edge {
            AuthoringWorkflowEdge::Entry { targets } => WorkflowEdge::Entry {
                targets: targets.iter().map(step).collect::<Result<_, _>>()?,
            },
            AuthoringWorkflowEdge::Direct { source, target: to } => WorkflowEdge::Direct {
                source: step(source)?,
                target: target(to)?,
            },
            AuthoringWorkflowEdge::Conditional {
                source,
                router,
                routes,
            } => {
                let mut table = BTreeMap::new();
                for route in routes {
                    if table.insert(route.label.clone(), target(&route.target)?).is_some() {
                        return Err(projection_error(
                            "authoring.route_duplicate",
                            format!("route label `{}` is used more than once", route.label),
                        ));
                    }
                }
                WorkflowEdge::Conditional {
                    source: step(source)?,
                    router: match router {
                        AuthoringWorkflowRouter::StateField { field } => RouterSpec::StateField {
                            field: field.clone(),
                        },
                        AuthoringWorkflowRouter::BooleanField { field } => {
                            RouterSpec::BooleanField {
                                field: field.clone(),
                            }
                        }
                        AuthoringWorkflowRouter::MaximumIterations { maximum } => {
                            RouterSpec::MaximumIterations { maximum: *maximum }
                        }
                        AuthoringWorkflowRouter::ErrorPresence => RouterSpec::ErrorPresence,
                    },
                    routes: table,
                }
            }
        });
    }
    let definition = WorkflowDefinition {
        id: workflow.id,
        name: workflow.name.clone(),
        description: workflow.description.clone(),
        interface: previous
            .map(|definition| definition.interface.clone())
            .unwrap_or_default(),
        spec: WorkflowSpec::Declarative(DeclarativeGraphSpec {
            state: WorkflowStateSchema {
                channels: workflow
                    .channels
                    .iter()
                    .map(|name| {
                        let definition = previous_graph
                            .and_then(|graph| graph.state.channels.get(name))
                            .cloned()
                            .unwrap_or_else(|| StateChannelDefinition {
                                schema: serde_json::json!({}),
                                default: None,
                                reducer: StateReducer::Overwrite,
                                checkpointed: true,
                            });
                        (name.clone(), definition)
                    })
                    .collect(),
            },
            nodes,
            edges,
            execution: previous_graph
                .map(|graph| graph.execution.clone())
                .unwrap_or(GraphExecutionPolicy {
                    strict_channels: false,
                    recursion_limit: 25,
                    max_parallel_nodes: 16,
                    default_retry: RetryPolicy::default(),
                    default_timeout: None,
                }),
            checkpointing: previous_graph
                .map(|graph| graph.checkpointing.clone())
                .unwrap_or(CheckpointPolicy {
                    enabled: false,
                    service: None,
                    retain_count: None,
                    retain_for: None,
                    delta: false,
                    full_snapshot_interval: None,
                }),
            streaming: previous_graph
                .map(|graph| graph.streaming.clone())
                .unwrap_or_default(),
        }),
        hooks: previous.map(|definition| definition.hooks.clone()).unwrap_or_default(),
        execution_requirements: previous
            .map(|definition| definition.execution_requirements.clone())
            .unwrap_or_default(),
        annotations: previous
            .map(|definition| definition.annotations.clone())
            .unwrap_or_default(),
    };
    bundle.project.workflows.insert(workflow.id, definition);
    // An agent step is drawn where its agent is, so only the other steps
    // keep a position on the workflow's own canvas.
    let canvas = bundle.layout.canvases.entry(workflow.id).or_default();
    let drawn: BTreeMap<Uuid, (f64, f64)> = workflow
        .nodes
        .iter()
        .filter(|node| node.kind != AuthoringWorkflowNodeKind::Agent)
        .map(|node| (node.id, (node.x, node.y)))
        .collect();
    canvas.nodes.retain(|id, _| drawn.contains_key(id));
    for (id, (x, y)) in drawn {
        canvas
            .nodes
            .entry(id)
            .and_modify(|layout| {
                layout.x = x;
                layout.y = y;
            })
            .or_insert(NodeLayout {
                x,
                y,
                width: None,
                height: None,
                collapsed: false,
            });
    }
    Ok(())
}

/// The box drawn for a team: its saved position on the project's canvas, or
/// left of its coordinator.
fn team_position(bundle: &StudioProjectBundle, team: &TeamDefinition) -> (f64, f64) {
    if let Some(layout) = bundle
        .layout
        .canvases
        .get(&bundle.project.project_id)
        .and_then(|canvas| canvas.nodes.get(&team.id))
    {
        return (layout.x, layout.y);
    }
    let coordinator = match &team.topology {
        TeamTopologyDefinition::Supervisor { coordinator, .. } => team.members.get(coordinator),
        _ => None,
    };
    match coordinator.map(|member| &member.runnable) {
        Some(RunnableRef::Agent(ComponentSourceRef::Local { component_id })) => {
            let (x, y) = agent_position(bundle, *component_id);
            ((x - 260.0).max(120.0), y)
        }
        _ => (240.0, 180.0),
    }
}

fn project_team(
    bundle: &StudioProjectBundle,
    definition: &TeamDefinition,
) -> Result<AuthoringTeam, AuthoringProjectionError> {
    let TeamTopologyDefinition::Supervisor { coordinator, mode } = &definition.topology else {
        return Err(projection_error(
            "authoring.team_topology_unsupported",
            "the team editor shows supervisor teams; sequential, parallel, router and graph teams are not in it",
        ));
    };
    let members = definition
        .members
        .values()
        .map(|member| {
            let RunnableRef::Agent(ComponentSourceRef::Local { component_id }) = &member.runnable
            else {
                return Err(projection_error(
                    "authoring.team_member_unsupported",
                    "a team member the editor shows is one of the project's agents",
                ));
            };
            Ok(AuthoringTeamMember {
                id: member.id,
                name: member.name.clone(),
                agent_id: *component_id,
                role: member.role.clone(),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let (x, y) = team_position(bundle, definition);
    Ok(AuthoringTeam {
        id: definition.id,
        name: definition.name.clone(),
        description: definition.description.clone().unwrap_or_default(),
        coordinator: *coordinator,
        mode: match mode {
            SupervisorMode::Delegate => AuthoringTeamMode::Delegate,
            SupervisorMode::Handoff => AuthoringTeamMode::Handoff,
            SupervisorMode::Hybrid => AuthoringTeamMode::Hybrid,
        },
        members,
        relationships: definition
            .relationships
            .iter()
            .map(|relationship| AuthoringTeamRelationship {
                from: relationship.from,
                to: relationship.to,
                interaction: match relationship.interaction {
                    TeamInteraction::Delegate => AuthoringTeamInteraction::Delegate,
                    TeamInteraction::Handoff => AuthoringTeamInteraction::Handoff,
                },
            })
            .collect(),
        x,
        y,
    })
}

/// Write one supervisor team. `previous` supplies what the editor does not
/// show: budgets and policies, guardrails, member instructions, annotations.
fn insert_team(
    bundle: &mut StudioProjectBundle,
    team: &AuthoringTeam,
    previous: Option<&TeamDefinition>,
) -> Result<(), AuthoringProjectionError> {
    let mut members = BTreeMap::new();
    for member in &team.members {
        if !bundle.project.agents.contains_key(&member.agent_id) {
            return Err(projection_error(
                "authoring.team_member_agent_missing",
                format!("team member `{}` must be one of the project's agents", member.name),
            ));
        }
        let before = previous.and_then(|team| team.members.get(&member.id));
        let inserted = members.insert(
            member.id,
            StudioTeamMember {
                id: member.id,
                name: member.name.clone(),
                runnable: RunnableRef::Agent(ComponentSourceRef::Local {
                    component_id: member.agent_id,
                }),
                role: member.role.clone(),
                instructions: before.and_then(|member| member.instructions.clone()),
            },
        );
        if inserted.is_some() {
            return Err(projection_error(
                "authoring.identity_duplicate",
                "team member IDs must be unique within a team",
            ));
        }
    }
    let known = |id: &Uuid| -> Result<Uuid, AuthoringProjectionError> {
        if members.contains_key(id) {
            Ok(*id)
        } else {
            Err(projection_error(
                "authoring.team_member_missing",
                format!("team `{}` names a member it does not have", team.name),
            ))
        }
    };
    let coordinator = known(&team.coordinator)?;
    let relationships = team
        .relationships
        .iter()
        .map(|relationship| {
            Ok(TeamRelationship {
                from: known(&relationship.from)?,
                to: known(&relationship.to)?,
                interaction: match relationship.interaction {
                    AuthoringTeamInteraction::Delegate => TeamInteraction::Delegate,
                    AuthoringTeamInteraction::Handoff => TeamInteraction::Handoff,
                },
            })
        })
        .collect::<Result<Vec<_>, AuthoringProjectionError>>()?;
    let mut policy = previous
        .map(|team| team.policy.clone())
        .unwrap_or_else(|| TeamExecutionPolicy {
            root_member: coordinator,
            max_depth: 4,
            max_member_invocations: 16,
            max_concurrency: 4,
            queue_capacity: 16,
            deadline: None,
            cancellation: CancellationPolicy::Propagate,
            history_visibility: TeamVisibilityPolicy::Shared,
            memory_visibility: TeamVisibilityPolicy::None,
            artifact_merge: MergePolicy::Discard,
            state_merge: MergePolicy::LastWriterWins,
            failure: TeamFailurePolicy::FailFast,
            retry: RetryPolicy::default(),
            capabilities: BTreeSet::new(),
        });
    // The coordinator takes the request first.
    policy.root_member = coordinator;
    bundle.project.teams.insert(
        team.id,
        TeamDefinition {
            id: team.id,
            name: team.name.clone(),
            description: match (previous.map(|team| &team.description), team.description.as_str()) {
                // An absent description and an empty one read the same.
                (Some(None), "") | (None, "") => None,
                (_, text) => Some(text.to_owned()),
            },
            members,
            topology: TeamTopologyDefinition::Supervisor {
                coordinator,
                mode: match team.mode {
                    AuthoringTeamMode::Delegate => SupervisorMode::Delegate,
                    AuthoringTeamMode::Handoff => SupervisorMode::Handoff,
                    AuthoringTeamMode::Hybrid => SupervisorMode::Hybrid,
                },
            },
            relationships,
            shared_state: previous
                .map(|team| team.shared_state)
                .unwrap_or(SharedStatePolicy::Isolated),
            guardrails: previous.map(|team| team.guardrails.clone()).unwrap_or_default(),
            policy,
            annotations: previous.map(|team| team.annotations.clone()).unwrap_or_default(),
        },
    );
    bundle
        .layout
        .canvases
        .entry(bundle.project.project_id)
        .or_default()
        .nodes
        .entry(team.id)
        .and_modify(|layout| {
            layout.x = team.x;
            layout.y = team.y;
        })
        .or_insert(NodeLayout {
            x: team.x,
            y: team.y,
            width: None,
            height: None,
            collapsed: false,
        });
    Ok(())
}
