//! One firing case per semantic rule, a quiet case where one is practical, and
//! the guarantees the built-in templates and the rule catalog must keep.

use adk_studio::canonical_templates::{StarterKind, builtin_packages, starter_bundle};
use adk_studio::findings::{Finding, Severity, check_bundle, rule_catalog};
use adk_studio_core::*;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use uuid::Uuid;

const E: Severity = Severity::Error;
const W: Severity = Severity::Warning;

// ── Builders ────────────────────────────────────────────────────────────

/// A new id that sorts after every id the starter assigns, so the starter's
/// own agent and entrypoint stay first in their maps.
fn fresh() -> Uuid {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    Uuid::from_u128(u128::MAX - u128::from(NEXT.fetch_add(1, Ordering::Relaxed)))
}

/// One model agent named "Assistant" behind one manual entrypoint.
fn base() -> StudioProjectBundle {
    starter_bundle(fresh(), "Project", StarterKind::Agent, None).expect("starter")
}

/// The starter without the first test it ships with, for the rules about tests.
fn untested() -> StudioProjectBundle {
    let mut bundle = base();
    bundle.project.evaluation_suites.clear();
    bundle
}

fn key(value: &str) -> StableKey {
    StableKey::new(value).expect("key")
}

fn first_agent(bundle: &StudioProjectBundle) -> Uuid {
    *bundle.project.agents.keys().next().expect("an agent")
}

fn entrypoint(bundle: &StudioProjectBundle) -> Uuid {
    *bundle
        .project
        .entrypoints
        .keys()
        .next()
        .expect("an entrypoint")
}

fn agent_ref(id: Uuid) -> RunnableRef {
    RunnableRef::Agent(ComponentSourceRef::Local { component_id: id })
}

fn workflow_ref(id: Uuid) -> RunnableRef {
    RunnableRef::Workflow(ComponentSourceRef::Local { component_id: id })
}

fn team_ref(id: Uuid) -> RunnableRef {
    RunnableRef::Team(ComponentSourceRef::Local { component_id: id })
}

fn start_at(bundle: &mut StudioProjectBundle, runnable: RunnableRef) {
    let id = entrypoint(bundle);
    bundle.project.entrypoints.get_mut(&id).unwrap().runnable = runnable;
}

/// Add an agent of any kind, copying everything but name and spec from the
/// starter's agent. Nothing refers to it yet.
fn add_agent(bundle: &mut StudioProjectBundle, name: &str, spec: AgentSpec) -> Uuid {
    let id = fresh();
    let mut agent = bundle.project.agents[&first_agent(bundle)].clone();
    agent.id = id;
    agent.name = name.into();
    agent.spec = spec;
    bundle.project.agents.insert(id, agent);
    id
}

fn add_llm(bundle: &mut StudioProjectBundle, name: &str) -> Uuid {
    let spec = bundle.project.agents[&first_agent(bundle)].spec.clone();
    add_agent(bundle, name, spec)
}

fn core(bundle: &mut StudioProjectBundle, id: Uuid) -> &mut ModelAgentCore {
    match &mut bundle.project.agents.get_mut(&id).unwrap().spec {
        AgentSpec::Llm(spec) => &mut spec.core,
        other => panic!("not an LLM agent: {other:?}"),
    }
}

fn model(bundle: &StudioProjectBundle) -> ModelRequirement {
    match &bundle.project.agents[&first_agent(bundle)].spec {
        AgentSpec::Llm(spec) => spec.core.model.clone(),
        other => panic!("not an LLM agent: {other:?}"),
    }
}

fn router_agent(bundle: &StudioProjectBundle, labels: &[&str], default: bool) -> AgentSpec {
    let target = agent_ref(first_agent(bundle));
    AgentSpec::LlmConditional(LlmConditionalAgentSpec {
        model: model(bundle),
        instruction: InstructionBinding::Static("Pick the best route.".into()),
        routes: labels
            .iter()
            .map(|label| (label.to_string(), target.clone()))
            .collect(),
        default_route: default.then_some(target),
    })
}

fn add_tool(bundle: &mut StudioProjectBundle, name: &str) -> Uuid {
    let id = fresh();
    bundle.project.tools.insert(
        id,
        ToolDefinition {
            id,
            key: key("lookup"),
            name: name.into(),
            description: "Looks up an order by its number.".into(),
            input_schema: json!({"type": "object"}),
            output_schema: None,
            spec: ToolSpec::Builtin {
                adapter: key("lookup"),
                config: BTreeMap::new(),
            },
            credential_requirements: vec![],
            annotations: BTreeMap::new(),
        },
    );
    id
}

fn attach_tool(bundle: &mut StudioProjectBundle, agent: Uuid, tool: Uuid) {
    core(bundle, agent).tools.push(ToolRef {
        tool_id: tool,
        source: None,
    });
}

fn add_toolset(bundle: &mut StudioProjectBundle, spec: ToolsetSpec) -> Uuid {
    let id = fresh();
    bundle.project.toolsets.insert(
        id,
        ToolsetDefinition {
            id,
            key: key("set"),
            name: "Order tools".into(),
            spec,
            annotations: BTreeMap::new(),
        },
    );
    id
}

fn node(runtime_name: &str, spec: WorkflowNodeSpec) -> WorkflowNode {
    WorkflowNode {
        id: fresh(),
        runtime_name: key(runtime_name),
        name: runtime_name.into(),
        spec,
        graph_policy: NodeGraphPolicy::default(),
        ports: NodePortContract::default(),
        annotations: BTreeMap::new(),
    }
}

fn direct(source: Uuid, target: Uuid) -> WorkflowEdge {
    WorkflowEdge::Direct {
        source,
        target: WorkflowTarget::Node(target),
    }
}

fn to_end(source: Uuid) -> WorkflowEdge {
    WorkflowEdge::Direct {
        source,
        target: WorkflowTarget::End,
    }
}

fn entry(target: Uuid) -> WorkflowEdge {
    WorkflowEdge::Entry {
        targets: vec![target],
    }
}

/// Add a declarative workflow. Nothing refers to it yet.
fn add_workflow(
    bundle: &mut StudioProjectBundle,
    nodes: Vec<WorkflowNode>,
    edges: Vec<WorkflowEdge>,
) -> Uuid {
    let id = fresh();
    bundle.project.workflows.insert(
        id,
        WorkflowDefinition {
            id,
            name: "Flow".into(),
            description: String::new(),
            interface: WorkflowInterfaceContract::default(),
            spec: WorkflowSpec::Declarative(DeclarativeGraphSpec {
                state: WorkflowStateSchema::default(),
                nodes: nodes.into_iter().map(|node| (node.id, node)).collect(),
                edges,
                execution: GraphExecutionPolicy {
                    strict_channels: false,
                    recursion_limit: 25,
                    max_parallel_nodes: 4,
                    default_retry: RetryPolicy::default(),
                    default_timeout: None,
                },
                checkpointing: CheckpointPolicy {
                    enabled: false,
                    service: None,
                    retain_count: None,
                    retain_for: None,
                    delta: false,
                    full_snapshot_interval: None,
                },
                streaming: GraphStreamingPolicy::default(),
            }),
            hooks: WorkflowHooks::default(),
            execution_requirements: WorkflowExecutionRequirements::default(),
            annotations: BTreeMap::new(),
        },
    );
    id
}

/// A workflow with one step that runs and ends.
fn add_simple_workflow(bundle: &mut StudioProjectBundle) -> Uuid {
    let step = node("step", WorkflowNodeSpec::Passthrough);
    let edges = vec![entry(step.id), to_end(step.id)];
    add_workflow(bundle, vec![step], edges)
}

fn graph(bundle: &mut StudioProjectBundle, id: Uuid) -> &mut DeclarativeGraphSpec {
    match &mut bundle.project.workflows.get_mut(&id).unwrap().spec {
        WorkflowSpec::Declarative(graph) => graph,
        WorkflowSpec::Functional(_) => panic!("not declarative"),
    }
}

/// A workflow whose only step is an HTTP request with the given settings.
fn add_http_workflow(bundle: &mut StudioProjectBundle, values: &[(&str, &str)]) -> (Uuid, Uuid) {
    let config = ActionConfig {
        values: values
            .iter()
            .map(|(name, value)| (name.to_string(), json!(value)))
            .collect(),
        ..ActionConfig::default()
    };
    let step = node(
        "call",
        WorkflowNodeSpec::Action(Box::new(ActionSpec::Http(config))),
    );
    let step_id = step.id;
    let edges = vec![entry(step_id), to_end(step_id)];
    (add_workflow(bundle, vec![step], edges), step_id)
}

/// Add a team of two members that both run the starter's agent. Nothing
/// refers to it yet. Returns the team and its two member ids.
fn add_team(
    bundle: &mut StudioProjectBundle,
    topology: impl FnOnce(Uuid, Uuid) -> TeamTopologyDefinition,
) -> (Uuid, Uuid, Uuid) {
    let id = fresh();
    let agent = first_agent(bundle);
    let member = |name: &str| StudioTeamMember {
        id: fresh(),
        name: name.into(),
        runnable: agent_ref(agent),
        role: "worker".into(),
        instructions: None,
    };
    let (first, second) = (member("First"), member("Second"));
    let (first_id, second_id) = (first.id, second.id);
    bundle.project.teams.insert(
        id,
        TeamDefinition {
            id,
            name: "Crew".into(),
            description: None,
            members: BTreeMap::from([(first_id, first), (second_id, second)]),
            topology: topology(first_id, second_id),
            relationships: vec![],
            shared_state: SharedStatePolicy::Isolated,
            guardrails: vec![],
            policy: TeamExecutionPolicy {
                root_member: first_id,
                max_depth: 3,
                max_member_invocations: 10,
                max_concurrency: 2,
                queue_capacity: 8,
                deadline: None,
                cancellation: CancellationPolicy::Propagate,
                history_visibility: TeamVisibilityPolicy::ReadOnly,
                memory_visibility: TeamVisibilityPolicy::None,
                artifact_merge: MergePolicy::Discard,
                state_merge: MergePolicy::LastWriterWins,
                failure: TeamFailurePolicy::FailFast,
                retry: RetryPolicy::default(),
                capabilities: BTreeSet::new(),
            },
            annotations: BTreeMap::new(),
        },
    );
    (id, first_id, second_id)
}

fn in_order(first: Uuid, second: Uuid) -> TeamTopologyDefinition {
    TeamTopologyDefinition::Sequential {
        order: vec![first, second],
    }
}

fn side_by_side(members: Vec<Uuid>, completion: ParallelCompletion) -> TeamTopologyDefinition {
    TeamTopologyDefinition::Parallel {
        members,
        join: ParallelJoinPolicy {
            completion,
            result_order: ParallelResultOrder::MemberOrder,
            failure: TeamFailurePolicy::FailFast,
        },
    }
}

fn case(expected: EvaluationExpectation) -> EvaluationCase {
    EvaluationCase {
        id: fresh(),
        name: "Greets".into(),
        input: json!("Hello"),
        scripted: None,
        expected,
        metadata: BTreeMap::new(),
    }
}

fn says(text: &str) -> EvaluationExpectation {
    EvaluationExpectation {
        contains_text: vec![text.into()],
        ..EvaluationExpectation::default()
    }
}

fn add_suite(bundle: &mut StudioProjectBundle, entrypoint_id: Uuid, cases: Vec<EvaluationCase>) {
    bundle.project.evaluation_suites.push(EvaluationSuite {
        id: fresh(),
        name: "Smoke".into(),
        entrypoint_id,
        cases,
        tags: BTreeSet::new(),
    });
}

fn declare_credential(bundle: &mut StudioProjectBundle, name: &str) {
    bundle.project.credential_requirements.insert(
        key(name),
        CredentialRequirement {
            key: key(name),
            description: "A spare key".into(),
            format: CredentialFormat::ApiKey,
            required: true,
            allowed_scopes: BTreeSet::new(),
        },
    );
}

// ── Assertions ──────────────────────────────────────────────────────────

fn fired(bundle: &StudioProjectBundle, code: &str) -> Vec<Finding> {
    check_bundle(bundle)
        .into_iter()
        .filter(|finding| finding.code == code)
        .collect()
}

/// The rule fired with this severity at exactly this path, with a message a
/// person can read. Returns the message for rule-specific checks.
fn assert_fires(
    bundle: &StudioProjectBundle,
    code: &str,
    severity: Severity,
    path: &str,
) -> String {
    let all = fired(bundle, code);
    let finding = all
        .iter()
        .find(|finding| finding.path == path)
        .unwrap_or_else(|| panic!("`{code}` did not fire at `{path}`; it fired at {all:#?}"));
    assert_eq!(finding.severity, severity, "{finding:#?}");
    let message = &finding.message;
    assert!(message.ends_with('.'), "{message}");
    assert!(!message.to_lowercase().contains("please"), "{message}");
    let cataloged = rule_catalog()
        .into_iter()
        .find(|rule| rule.code == code)
        .unwrap_or_else(|| panic!("`{code}` is not in the catalog"));
    assert_eq!(cataloged.severity, severity);
    message.clone()
}

fn assert_silent(bundle: &StudioProjectBundle, code: &str) {
    let all = fired(bundle, code);
    assert!(all.is_empty(), "`{code}` fired: {all:#?}");
}

// ── Baseline ────────────────────────────────────────────────────────────

#[test]
fn the_starter_agent_opens_with_no_findings() {
    // It ships with one test per entrypoint, so nothing is missing on day one.
    assert_eq!(check_bundle(&base()), vec![]);
    let codes: Vec<String> = check_bundle(&untested())
        .into_iter()
        .map(|finding| finding.code)
        .collect();
    assert_eq!(codes, ["evaluation.suite_missing"]);
}

#[test]
fn a_blank_project_has_no_findings() {
    let blank = CanonicalAuthoringProject::blank(fresh(), "Blank");
    assert_eq!(check_bundle(&blank), vec![]);
}

#[test]
fn errors_come_first_then_paths_then_codes() {
    let mut bundle = base();
    let agent = first_agent(&bundle);
    core(&mut bundle, agent).model.model = String::new();
    core(&mut bundle, agent).prompt.instruction = InstructionBinding::Static(String::new());
    add_tool(&mut bundle, "Lookup");
    let findings = check_bundle(&bundle);
    let mut sorted = findings.clone();
    sorted.sort_by(|left, right| {
        (left.severity, &left.path, &left.code).cmp(&(right.severity, &right.path, &right.code))
    });
    assert_eq!(findings, sorted);
    assert_eq!(findings[0].severity, E);
    assert_eq!(findings.last().unwrap().severity, W);
}

// ── Project and entrypoints ─────────────────────────────────────────────

#[test]
fn project_entrypoint_missing() {
    let mut bundle = base();
    bundle.project.entrypoints.clear();
    assert_fires(&bundle, "project.entrypoint_missing", E, "entrypoints");
    // With nothing to start there is one finding, not one per agent.
    assert_silent(&bundle, "agent.unreachable");
    assert_silent(&bundle, "evaluation.suite_missing");
    assert_silent(&base(), "project.entrypoint_missing");
}

#[test]
fn entrypoint_target_cannot_run() {
    let mut bundle = base();
    let empty = add_agent(
        &mut bundle,
        "Steps",
        AgentSpec::Sequential(SequentialAgentSpec { members: vec![] }),
    );
    start_at(&mut bundle, agent_ref(empty));
    let path = format!("entrypoints.{}.runnable", entrypoint(&bundle));
    assert_fires(&bundle, "entrypoint.target_cannot_run", E, &path);

    let mut bundle = base();
    let flow = add_workflow(&mut bundle, vec![], vec![]);
    start_at(&mut bundle, workflow_ref(flow));
    let path = format!("entrypoints.{}.runnable", entrypoint(&bundle));
    assert_fires(&bundle, "entrypoint.target_cannot_run", E, &path);

    let mut bundle = base();
    let flow = add_simple_workflow(&mut bundle);
    start_at(&mut bundle, workflow_ref(flow));
    assert_silent(&bundle, "entrypoint.target_cannot_run");
}

#[test]
fn entrypoint_activation_missing() {
    let mut bundle = base();
    let id = entrypoint(&bundle);
    bundle
        .project
        .entrypoints
        .get_mut(&id)
        .unwrap()
        .activations
        .clear();
    assert_fires(
        &bundle,
        "entrypoint.activation_missing",
        W,
        &format!("entrypoints.{id}.activations"),
    );
    assert_silent(&base(), "entrypoint.activation_missing");
}

#[test]
fn entrypoint_default_streaming_not_allowed() {
    let mut bundle = base();
    let id = entrypoint(&bundle);
    bundle
        .project
        .entrypoints
        .get_mut(&id)
        .unwrap()
        .invocation
        .default_streaming = InvocationStreamingMode::Tokens;
    assert_fires(
        &bundle,
        "entrypoint.default_streaming_not_allowed",
        E,
        &format!("entrypoints.{id}.invocation.default_streaming"),
    );
    assert_silent(&base(), "entrypoint.default_streaming_not_allowed");
}

#[test]
fn entrypoint_budget_missing() {
    let mut bundle = base();
    let id = entrypoint(&bundle);
    bundle
        .project
        .entrypoints
        .get_mut(&id)
        .unwrap()
        .invocation
        .max_tokens = None;
    assert_fires(
        &bundle,
        "entrypoint.budget_missing",
        W,
        &format!("entrypoints.{id}.invocation"),
    );
    bundle
        .project
        .entrypoints
        .get_mut(&id)
        .unwrap()
        .invocation
        .max_cost_micros = Some(50_000);
    assert_silent(&bundle, "entrypoint.budget_missing");
}

// ── Agents ──────────────────────────────────────────────────────────────

#[test]
fn agent_model_missing() {
    let mut bundle = base();
    let id = first_agent(&bundle);
    core(&mut bundle, id).model.model = "  ".into();
    assert_fires(
        &bundle,
        "agent.model_missing",
        E,
        &format!("agents.{id}.spec.model"),
    );

    let mut bundle = base();
    let mut spec = router_agent(&bundle, &["a"], true);
    if let AgentSpec::LlmConditional(router) = &mut spec {
        router.model.model = String::new();
    }
    let router = add_agent(&mut bundle, "Router", spec);
    assert_fires(
        &bundle,
        "agent.model_missing",
        E,
        &format!("agents.{router}.spec.model"),
    );
    assert_silent(&base(), "agent.model_missing");
}

#[test]
fn agent_instruction_empty() {
    let mut bundle = base();
    let id = first_agent(&bundle);
    core(&mut bundle, id).prompt.instruction = InstructionBinding::Static(" \n".into());
    assert_fires(
        &bundle,
        "agent.instruction_empty",
        W,
        &format!("agents.{id}.spec.instruction"),
    );
    assert_silent(&base(), "agent.instruction_empty");
}

#[test]
fn agent_name_empty() {
    let mut bundle = base();
    let id = first_agent(&bundle);
    bundle.project.agents.get_mut(&id).unwrap().name = " ".into();
    assert_fires(&bundle, "agent.name_empty", W, &format!("agents.{id}.name"));
    assert_silent(&base(), "agent.name_empty");
}

#[test]
fn agent_name_duplicate() {
    let mut bundle = base();
    let first = first_agent(&bundle);
    let second = add_llm(&mut bundle, "Assistant");
    assert_fires(
        &bundle,
        "agent.name_duplicate",
        W,
        &format!("agents.{first}.name"),
    );
    assert_fires(
        &bundle,
        "agent.name_duplicate",
        W,
        &format!("agents.{second}.name"),
    );
    bundle.project.agents.get_mut(&second).unwrap().name = "Reviewer".into();
    assert_silent(&bundle, "agent.name_duplicate");
}

#[test]
fn agent_unreachable() {
    let mut bundle = base();
    let spare = add_llm(&mut bundle, "Spare");
    assert_fires(&bundle, "agent.unreachable", W, &format!("agents.{spare}"));
    assert_eq!(fired(&bundle, "agent.unreachable").len(), 1);

    // Reached as a delegate, through a workflow step, or through a tool.
    let first = first_agent(&bundle);
    core(&mut bundle, first).delegates.push(agent_ref(spare));
    assert_silent(&bundle, "agent.unreachable");

    let mut bundle = base();
    let spare = add_llm(&mut bundle, "Spare");
    let step = node(
        "ask",
        WorkflowNodeSpec::Agent(AgentNodeSpec {
            agent: agent_ref(spare),
            input_mapping: BTreeMap::new(),
            output_mapping: BTreeMap::new(),
        }),
    );
    let edges = vec![entry(step.id), to_end(step.id)];
    let flow = add_workflow(&mut bundle, vec![step], edges);
    let tool = add_tool(&mut bundle, "Run flow");
    bundle.project.tools.get_mut(&tool).unwrap().spec = ToolSpec::WorkflowTool {
        workflow: workflow_ref(flow),
        node_id: None,
    };
    let agent = first_agent(&bundle);
    attach_tool(&mut bundle, agent, tool);
    assert_silent(&bundle, "agent.unreachable");
    assert_silent(&bundle, "workflow.unreachable");
}

#[test]
fn agent_single_member() {
    let mut bundle = base();
    let member = agent_ref(first_agent(&bundle));
    let sequence = add_agent(
        &mut bundle,
        "Steps",
        AgentSpec::Sequential(SequentialAgentSpec {
            members: vec![member.clone()],
        }),
    );
    let parallel = add_agent(
        &mut bundle,
        "Fan out",
        AgentSpec::Parallel(ParallelAgentSpec {
            members: vec![member.clone()],
            shared_state: SharedStatePolicy::Isolated,
        }),
    );
    // Repeating one member is what a loop is for.
    add_agent(
        &mut bundle,
        "Retry",
        AgentSpec::Loop(LoopAgentSpec {
            members: vec![member],
            max_iterations: 3,
        }),
    );
    assert_fires(
        &bundle,
        "agent.single_member",
        W,
        &format!("agents.{sequence}.spec.members"),
    );
    assert_fires(
        &bundle,
        "agent.single_member",
        W,
        &format!("agents.{parallel}.spec.members"),
    );
    assert_eq!(fired(&bundle, "agent.single_member").len(), 2);
}

#[test]
fn agent_member_duplicate() {
    let mut bundle = base();
    let first = agent_ref(first_agent(&bundle));
    let second = agent_ref(add_llm(&mut bundle, "Second"));
    let parallel = add_agent(
        &mut bundle,
        "Fan out",
        AgentSpec::Parallel(ParallelAgentSpec {
            members: vec![first.clone(), second.clone(), first.clone()],
            shared_state: SharedStatePolicy::Isolated,
        }),
    );
    assert_fires(
        &bundle,
        "agent.member_duplicate",
        W,
        &format!("agents.{parallel}.spec.members"),
    );
    bundle.project.agents.get_mut(&parallel).unwrap().spec =
        AgentSpec::Parallel(ParallelAgentSpec {
            members: vec![first, second],
            shared_state: SharedStatePolicy::Isolated,
        });
    assert_silent(&bundle, "agent.member_duplicate");
}

#[test]
fn agent_output_key_collision() {
    let mut bundle = base();
    let first = first_agent(&bundle);
    let second = add_llm(&mut bundle, "Second");
    for id in [first, second] {
        bundle
            .project
            .agents
            .get_mut(&id)
            .unwrap()
            .interface
            .output_key = Some("result".into());
    }
    let parallel = |shared_state| {
        AgentSpec::Parallel(ParallelAgentSpec {
            members: vec![agent_ref(first), agent_ref(second)],
            shared_state,
        })
    };
    let id = add_agent(&mut bundle, "Fan out", parallel(SharedStatePolicy::Shared));
    let message = assert_fires(
        &bundle,
        "agent.output_key_collision",
        W,
        &format!("agents.{id}.spec.members"),
    );
    assert!(message.contains("\"result\""), "{message}");

    // Members with their own state, or their own keys, do not collide.
    bundle.project.agents.get_mut(&id).unwrap().spec = parallel(SharedStatePolicy::Isolated);
    assert_silent(&bundle, "agent.output_key_collision");
    bundle.project.agents.get_mut(&id).unwrap().spec = parallel(SharedStatePolicy::Merge);
    bundle
        .project
        .agents
        .get_mut(&second)
        .unwrap()
        .interface
        .output_key = Some("other".into());
    assert_silent(&bundle, "agent.output_key_collision");
}

#[test]
fn agent_else_branch_missing() {
    let mut bundle = base();
    let target = agent_ref(first_agent(&bundle));
    let conditional = |if_false| {
        AgentSpec::Conditional(ConditionalAgentSpec {
            condition: ConditionSpec::Expression {
                expression: "state.urgent == true".into(),
            },
            if_true: target.clone(),
            if_false,
        })
    };
    let id = add_agent(&mut bundle, "Check", conditional(None));
    assert_fires(
        &bundle,
        "agent.else_branch_missing",
        W,
        &format!("agents.{id}.spec.if_false"),
    );
    bundle.project.agents.get_mut(&id).unwrap().spec = conditional(Some(target.clone()));
    assert_silent(&bundle, "agent.else_branch_missing");
}

#[test]
fn agent_default_route_missing() {
    let mut bundle = base();
    let spec = router_agent(&bundle, &["billing", "technical"], false);
    let id = add_agent(&mut bundle, "Router", spec);
    assert_fires(
        &bundle,
        "agent.default_route_missing",
        W,
        &format!("agents.{id}.spec.default_route"),
    );
    bundle.project.agents.get_mut(&id).unwrap().spec = router_agent(&bundle, &["billing"], true);
    assert_silent(&bundle, "agent.default_route_missing");
}

#[test]
fn agent_route_label_ambiguous() {
    let mut bundle = base();
    let spec = router_agent(&bundle, &["Billing", "billing ", "technical"], true);
    let id = add_agent(&mut bundle, "Router", spec);
    assert_fires(
        &bundle,
        "agent.route_label_ambiguous",
        W,
        &format!("agents.{id}.spec.routes.Billing"),
    );
    assert_eq!(fired(&bundle, "agent.route_label_ambiguous").len(), 2);
    bundle.project.agents.get_mut(&id).unwrap().spec =
        router_agent(&bundle, &["billing", "technical"], true);
    assert_silent(&bundle, "agent.route_label_ambiguous");
}

#[test]
fn agent_iteration_limit_zero() {
    let mut bundle = base();
    let id = first_agent(&bundle);
    core(&mut bundle, id).limits.max_iterations = 0;
    assert_fires(
        &bundle,
        "agent.iteration_limit_zero",
        E,
        &format!("agents.{id}.spec.limits.max_iterations"),
    );
    assert_silent(&base(), "agent.iteration_limit_zero");
}

#[test]
fn agent_tool_policy_unknown_tool() {
    let mut bundle = base();
    let id = first_agent(&bundle);
    let tool = add_tool(&mut bundle, "Lookup");
    core(&mut bundle, id).tool_reliability.confirmation =
        ConfirmationPolicy::Selected(BTreeSet::from([tool]));
    core(&mut bundle, id)
        .tool_reliability
        .per_tool_retry
        .insert(tool, RetryPolicy::default());
    assert_fires(
        &bundle,
        "agent.tool_policy_unknown_tool",
        W,
        &format!("agents.{id}.spec.tool_reliability"),
    );
    // Attached directly, or through a fixed toolset, the settings apply.
    attach_tool(&mut bundle, id, tool);
    assert_silent(&bundle, "agent.tool_policy_unknown_tool");
    core(&mut bundle, id).tools.clear();
    let toolset = add_toolset(
        &mut bundle,
        ToolsetSpec::Static {
            tools: vec![ToolRef {
                tool_id: tool,
                source: None,
            }],
        },
    );
    core(&mut bundle, id).toolsets.push(ToolsetRef::new(toolset));
    assert_silent(&bundle, "agent.tool_policy_unknown_tool");
}

#[test]
fn agent_transfer_peer_unknown() {
    let mut bundle = base();
    let id = first_agent(&bundle);
    core(&mut bundle, id)
        .transfer_policy
        .allowed_peers
        .insert(fresh());
    assert_fires(
        &bundle,
        "agent.transfer_peer_unknown",
        W,
        &format!("agents.{id}.spec.transfer_policy.allowed_peers"),
    );
    let peer = add_llm(&mut bundle, "Peer");
    core(&mut bundle, peer)
        .transfer_policy
        .allowed_peers
        .clear();
    core(&mut bundle, id).transfer_policy.allowed_peers = BTreeSet::from([peer]);
    assert_silent(&bundle, "agent.transfer_peer_unknown");
    assert_silent(&bundle, "agent.unreachable");
}

#[test]
fn agent_delegate_description_empty() {
    let mut bundle = base();
    let first = first_agent(&bundle);
    let helper = add_llm(&mut bundle, "Helper");
    core(&mut bundle, first).delegates.push(agent_ref(helper));
    assert_fires(
        &bundle,
        "agent.delegate_description_empty",
        W,
        &format!("agents.{helper}.description"),
    );
    // Only agents a model chooses between need one.
    assert_eq!(fired(&bundle, "agent.delegate_description_empty").len(), 1);
    bundle.project.agents.get_mut(&helper).unwrap().description =
        "Answers refund questions.".into();
    assert_silent(&bundle, "agent.delegate_description_empty");
}

#[test]
fn agent_remote_endpoint_empty() {
    let mut bundle = base();
    let remote = |url: &str| {
        AgentSpec::Remote(RemoteAgentSpec {
            protocol: RemoteAgentProtocol::A2a,
            endpoint: EndpointRequirement {
                url: url.into(),
                allowed_hosts: BTreeSet::new(),
            },
            auth: None,
            streaming: None,
            capability_contract: RemoteCapabilityContract {
                streaming: false,
                sessions: false,
                input_modalities: BTreeSet::new(),
                output_modalities: BTreeSet::new(),
            },
            timeout: DurationSpec { millis: 30_000 },
            retry: RetryPolicy::default(),
        })
    };
    let id = add_agent(&mut bundle, "Partner", remote(" "));
    assert_fires(
        &bundle,
        "agent.remote_endpoint_empty",
        E,
        &format!("agents.{id}.spec.endpoint.url"),
    );
    bundle.project.agents.get_mut(&id).unwrap().spec = remote("https://partner.example.com/a2a");
    assert_silent(&bundle, "agent.remote_endpoint_empty");
}

// ── Workflows ───────────────────────────────────────────────────────────

#[test]
fn workflow_unreachable() {
    let mut bundle = base();
    let flow = add_simple_workflow(&mut bundle);
    assert_fires(
        &bundle,
        "workflow.unreachable",
        W,
        &format!("workflows.{flow}"),
    );
    start_at(&mut bundle, workflow_ref(flow));
    assert_silent(&bundle, "workflow.unreachable");
}

#[test]
fn workflow_nodes_empty() {
    let mut bundle = base();
    let flow = add_workflow(&mut bundle, vec![], vec![]);
    assert_fires(
        &bundle,
        "workflow.nodes_empty",
        E,
        &format!("workflows.{flow}.spec.nodes"),
    );
    let mut bundle = base();
    add_simple_workflow(&mut bundle);
    assert_silent(&bundle, "workflow.nodes_empty");
}

#[test]
fn workflow_recursion_limit_zero() {
    let mut bundle = base();
    let flow = add_simple_workflow(&mut bundle);
    assert_silent(&bundle, "workflow.recursion_limit_zero");
    graph(&mut bundle, flow).execution.recursion_limit = 0;
    assert_fires(
        &bundle,
        "workflow.recursion_limit_zero",
        E,
        &format!("workflows.{flow}.spec.execution.recursion_limit"),
    );
}

#[test]
fn workflow_node_name_duplicate() {
    let mut bundle = base();
    let (first, second) = (
        node("step", WorkflowNodeSpec::Passthrough),
        node("step", WorkflowNodeSpec::Passthrough),
    );
    let (first_id, second_id) = (first.id, second.id);
    let edges = vec![
        entry(first_id),
        direct(first_id, second_id),
        to_end(second_id),
    ];
    let flow = add_workflow(&mut bundle, vec![first, second], edges);
    for step in [first_id, second_id] {
        assert_fires(
            &bundle,
            "workflow.node_name_duplicate",
            E,
            &format!("workflows.{flow}.spec.nodes.{step}.runtime_name"),
        );
    }
    graph(&mut bundle, flow)
        .nodes
        .get_mut(&second_id)
        .unwrap()
        .runtime_name = key("other");
    assert_silent(&bundle, "workflow.node_name_duplicate");
}

fn passthrough(name: &str) -> WorkflowNode {
    node(name, WorkflowNodeSpec::Passthrough)
}

fn action_step(name: &str, action: ActionSpec) -> WorkflowNode {
    node(name, WorkflowNodeSpec::Action(Box::new(action)))
}

#[test]
fn workflow_step_dead_end() {
    let mut bundle = base();
    let (first, last) = (passthrough("first"), passthrough("last"));
    let (a, b) = (first.id, last.id);
    let flow = add_workflow(&mut bundle, vec![first, last], vec![entry(a), direct(a, b)]);
    assert_fires(
        &bundle,
        "workflow.step_dead_end",
        W,
        &format!("workflows.{flow}.spec.nodes.{b}"),
    );
    assert_eq!(fired(&bundle, "workflow.step_dead_end").len(), 1);
    graph(&mut bundle, flow).edges.push(to_end(b));
    assert_silent(&bundle, "workflow.step_dead_end");
}

#[test]
fn workflow_router_default_missing() {
    let mut bundle = base();
    let (route, yes) = (passthrough("route"), passthrough("yes"));
    let (r, y) = (route.id, yes.id);
    let flow = add_workflow(
        &mut bundle,
        vec![route, yes],
        vec![
            entry(r),
            WorkflowEdge::Conditional {
                source: r,
                router: RouterSpec::BooleanField {
                    field: "ready".into(),
                },
                routes: BTreeMap::from([("true".to_string(), WorkflowTarget::Node(y))]),
            },
            to_end(y),
        ],
    );
    let path = format!("workflows.{flow}.spec.nodes.{r}");
    // A boolean router names both outcomes or fails validation; no default.
    assert_silent(&bundle, "workflow.router_default_missing");
    // Routing on text needs a default: any other text is an error.
    graph(&mut bundle, flow).edges[1] = WorkflowEdge::Conditional {
        source: r,
        router: RouterSpec::StateField {
            field: "route".into(),
        },
        routes: BTreeMap::from([("billing".to_string(), WorkflowTarget::Node(y))]),
    };
    assert_fires(&bundle, "workflow.router_default_missing", W, &path);
    if let WorkflowEdge::Conditional { routes, .. } = &mut graph(&mut bundle, flow).edges[1] {
        routes.insert("default".into(), WorkflowTarget::End);
    }
    assert_silent(&bundle, "workflow.router_default_missing");
}

#[test]
fn workflow_loop_exit_not_default() {
    let mut bundle = base();
    let (draft, check) = (passthrough("draft"), passthrough("check"));
    let (d, c) = (draft.id, check.id);
    let flow = add_workflow(
        &mut bundle,
        vec![draft, check],
        vec![
            entry(d),
            direct(d, c),
            WorkflowEdge::Conditional {
                source: c,
                router: RouterSpec::StateField {
                    field: "check".into(),
                },
                routes: BTreeMap::from([
                    ("approved".to_string(), WorkflowTarget::End),
                    ("default".to_string(), WorkflowTarget::Node(d)),
                ]),
            },
        ],
    );
    let message = assert_fires(
        &bundle,
        "workflow.loop_exit_not_default",
        W,
        &format!("workflows.{flow}.spec.nodes.{c}"),
    );
    assert!(message.contains("\"approved\""), "{message}");
    // The way out is the default; the way back is named.
    graph(&mut bundle, flow).edges[2] = WorkflowEdge::Conditional {
        source: c,
        router: RouterSpec::StateField {
            field: "check".into(),
        },
        routes: BTreeMap::from([
            ("default".to_string(), WorkflowTarget::End),
            ("revise".to_string(), WorkflowTarget::Node(d)),
        ]),
    };
    assert_silent(&bundle, "workflow.loop_exit_not_default");
    assert_silent(&bundle, "workflow.router_default_missing");
}

#[test]
fn workflow_entry_input_unsupported() {
    let mut bundle = base();
    let join = action_step("join", ActionSpec::Merge(ActionConfig::default()));
    let first = join.id;
    let flow = add_workflow(&mut bundle, vec![join], vec![entry(first), to_end(first)]);
    // Nothing runs the workflow yet, so nothing hands its first step a message.
    assert_silent(&bundle, "workflow.entry_input_unsupported");
    let runs = entrypoint(&bundle);
    bundle.project.entrypoints.get_mut(&runs).unwrap().runnable = workflow_ref(flow);
    let path = format!("workflows.{flow}.spec.nodes.{first}");
    let message = assert_fires(&bundle, "workflow.entry_input_unsupported", W, &path);
    assert!(message.contains("merge"), "{message}");
    // A trigger that waits for a webhook cannot take what a person types.
    let trigger = |mode: &str| {
        WorkflowNodeSpec::Action(Box::new(ActionSpec::Trigger(ActionConfig {
            values: BTreeMap::from([("mode".to_string(), json!(mode))]),
            ..ActionConfig::default()
        })))
    };
    graph(&mut bundle, flow).nodes.get_mut(&first).unwrap().spec = trigger("webhook");
    assert_fires(&bundle, "workflow.entry_input_unsupported", W, &path);
    graph(&mut bundle, flow).nodes.get_mut(&first).unwrap().spec = trigger("manual");
    assert_silent(&bundle, "workflow.entry_input_unsupported");
}

#[test]
fn workflow_cycle_without_exit() {
    let mut bundle = base();
    let steps: Vec<WorkflowNode> = ["start", "draft", "review", "publish"]
        .into_iter()
        .map(|name| node(name, WorkflowNodeSpec::Passthrough))
        .collect();
    let [start, draft, review, publish] = [steps[0].id, steps[1].id, steps[2].id, steps[3].id];
    // start -> draft <-> review, and publish (never reached from the loop) -> END.
    let edges = vec![
        entry(start),
        direct(start, draft),
        direct(draft, review),
        direct(review, draft),
        to_end(publish),
    ];
    let flow = add_workflow(&mut bundle, steps, edges);
    for step in [draft, review] {
        assert_fires(
            &bundle,
            "workflow.cycle_without_exit",
            E,
            &format!("workflows.{flow}.spec.nodes.{step}"),
        );
    }
    // The step that leads into the loop is not itself on it.
    assert_eq!(fired(&bundle, "workflow.cycle_without_exit").len(), 2);

    // A route out of the loop makes it a bounded revision loop.
    let edges = &mut graph(&mut bundle, flow).edges;
    edges[3] = WorkflowEdge::Conditional {
        source: review,
        router: RouterSpec::StateField {
            field: "verdict".into(),
        },
        routes: BTreeMap::from([
            ("revise".to_string(), WorkflowTarget::Node(draft)),
            ("approve".to_string(), WorkflowTarget::Node(publish)),
        ]),
    };
    assert_silent(&bundle, "workflow.cycle_without_exit");
}

#[test]
fn workflow_http_url_missing() {
    let mut bundle = base();
    let (flow, step) = add_http_workflow(&mut bundle, &[("method", "GET")]);
    assert_fires(
        &bundle,
        "workflow.http_url_missing",
        E,
        &format!("workflows.{flow}.spec.nodes.{step}.spec.values.url"),
    );
    let mut bundle = base();
    add_http_workflow(&mut bundle, &[("url", "https://api.example.com/orders")]);
    assert_silent(&bundle, "workflow.http_url_missing");
}

#[test]
fn workflow_http_private_address() {
    for url in [
        "http://localhost:8080/hook",
        "http://127.0.0.1/hook",
        "https://user:secret@10.0.0.7:8443/hook",
        "http://192.168.1.20/",
        "http://169.254.169.254/latest/meta-data",
        "http://[::1]:3000/",
        "http://db.localhost/",
    ] {
        let mut bundle = base();
        let (flow, step) = add_http_workflow(&mut bundle, &[("url", url)]);
        let message = assert_fires(
            &bundle,
            "workflow.http_private_address",
            W,
            &format!("workflows.{flow}.spec.nodes.{step}.spec.values.url"),
        );
        assert!(
            message.contains("HttpActionPolicy::allow_private_networks"),
            "{message}"
        );
    }
    for url in [
        "https://api.example.com/orders",
        "https://8.8.8.8/dns-query",
        "https://localhost.example.com/",
        "https://{{state.host}}/orders",
    ] {
        let mut bundle = base();
        add_http_workflow(&mut bundle, &[("url", url)]);
        assert_silent(&bundle, "workflow.http_private_address");
    }
}

// ── Teams ───────────────────────────────────────────────────────────────

#[test]
fn team_unreachable() {
    let mut bundle = base();
    let (team, ..) = add_team(&mut bundle, in_order);
    assert_fires(&bundle, "team.unreachable", W, &format!("teams.{team}"));
    start_at(&mut bundle, team_ref(team));
    assert_silent(&bundle, "team.unreachable");
    // The team's members keep the agent reachable.
    assert_silent(&bundle, "agent.unreachable");
    // A well-formed team raises nothing else.
    for code in [
        "team.topology_member_missing",
        "team.topology_empty",
        "team.route_label_duplicate",
        "team.member_unused",
        "team.budget_zero",
        "team.join_minimum_unreachable",
    ] {
        assert_silent(&bundle, code);
    }
}

fn supervised_by(coordinator: Uuid) -> TeamTopologyDefinition {
    TeamTopologyDefinition::Supervisor {
        coordinator,
        mode: SupervisorMode::Delegate,
    }
}

fn delegates(from: Uuid, to: Uuid) -> TeamRelationship {
    TeamRelationship {
        from,
        to,
        interaction: TeamInteraction::Delegate,
    }
}

#[test]
fn team_topology_unsupported() {
    let mut bundle = base();
    let (team, first, second) = add_team(&mut bundle, in_order);
    let message = assert_fires(
        &bundle,
        "team.topology_unsupported",
        E,
        &format!("teams.{team}.topology"),
    );
    assert!(message.contains("Sequential agent"), "{message}");
    let team = bundle.project.teams.get_mut(&team).unwrap();
    team.topology = supervised_by(first);
    team.relationships.push(delegates(first, second));
    assert_silent(&bundle, "team.topology_unsupported");
}

#[test]
fn team_member_not_reached() {
    let mut bundle = base();
    let (team, first, second) = add_team(&mut bundle, |first, _| supervised_by(first));
    assert_fires(
        &bundle,
        "team.member_not_reached",
        E,
        &format!("teams.{team}.members.{second}"),
    );
    bundle.project.teams.get_mut(&team).unwrap().relationships.push(delegates(first, second));
    assert_silent(&bundle, "team.member_not_reached");
}

#[test]
fn team_relationship_cycle() {
    let mut bundle = base();
    let (team, first, second) = add_team(&mut bundle, |first, _| supervised_by(first));
    let relationships = &mut bundle.project.teams.get_mut(&team).unwrap().relationships;
    relationships.push(delegates(first, second));
    assert_silent(&bundle, "team.relationship_cycle");
    bundle.project.teams.get_mut(&team).unwrap().relationships.push(delegates(second, first));
    assert_fires(
        &bundle,
        "team.relationship_cycle",
        E,
        &format!("teams.{team}.relationships"),
    );
}

#[test]
fn team_coordinator_not_model() {
    let mut bundle = base();
    let (team, first, second) = add_team(&mut bundle, |first, _| supervised_by(first));
    bundle.project.teams.get_mut(&team).unwrap().relationships.push(delegates(first, second));
    assert_silent(&bundle, "team.coordinator_not_model");
    let starter = first_agent(&bundle);
    let steps = add_agent(
        &mut bundle,
        "Steps",
        AgentSpec::Sequential(SequentialAgentSpec {
            members: vec![agent_ref(starter)],
        }),
    );
    bundle.project.teams.get_mut(&team).unwrap().members.get_mut(&first).unwrap().runnable =
        agent_ref(steps);
    assert_fires(
        &bundle,
        "team.coordinator_not_model",
        E,
        &format!("teams.{team}.members.{first}.runnable"),
    );
}

#[test]
fn team_member_kind_unsupported() {
    let mut bundle = base();
    let (team, first, second) = add_team(&mut bundle, |first, _| supervised_by(first));
    bundle.project.teams.get_mut(&team).unwrap().relationships.push(delegates(first, second));
    assert_silent(&bundle, "team.member_kind_unsupported");
    let flow = add_simple_workflow(&mut bundle);
    bundle.project.teams.get_mut(&team).unwrap().members.get_mut(&second).unwrap().runnable =
        workflow_ref(flow);
    assert_fires(
        &bundle,
        "team.member_kind_unsupported",
        E,
        &format!("teams.{team}.members.{second}.runnable"),
    );
}

#[test]
fn team_topology_member_missing() {
    let mut bundle = base();
    let (team, ..) = add_team(&mut bundle, |first, second| {
        TeamTopologyDefinition::Sequential {
            order: vec![first, second, fresh()],
        }
    });
    assert_fires(
        &bundle,
        "team.topology_member_missing",
        E,
        &format!("teams.{team}.topology"),
    );
}

#[test]
fn team_topology_empty() {
    let mut bundle = base();
    let (team, ..) = add_team(&mut bundle, |_, _| TeamTopologyDefinition::Sequential {
        order: vec![],
    });
    assert_fires(
        &bundle,
        "team.topology_empty",
        E,
        &format!("teams.{team}.topology"),
    );
    let (team, ..) = add_team(&mut bundle, |first, _| TeamTopologyDefinition::Router {
        router: first,
        routes: vec![],
    });
    assert_fires(
        &bundle,
        "team.topology_empty",
        E,
        &format!("teams.{team}.topology"),
    );
}

#[test]
fn team_route_label_duplicate() {
    let route = |label: &str, target| TeamRoute {
        label: label.into(),
        condition: ConditionSpec::Expression {
            expression: "state.topic == \"billing\"".into(),
        },
        target,
    };
    let mut bundle = base();
    let (team, ..) = add_team(&mut bundle, |first, second| {
        TeamTopologyDefinition::Router {
            router: first,
            routes: vec![route("billing", second), route("Billing", first)],
        }
    });
    assert_fires(
        &bundle,
        "team.route_label_duplicate",
        W,
        &format!("teams.{team}.topology"),
    );

    let mut bundle = base();
    add_team(&mut bundle, |first, second| {
        TeamTopologyDefinition::Router {
            router: first,
            routes: vec![route("billing", second), route("other", first)],
        }
    });
    assert_silent(&bundle, "team.route_label_duplicate");
}

#[test]
fn team_member_unused() {
    let mut bundle = base();
    let (team, _, second) = add_team(&mut bundle, |first, _| TeamTopologyDefinition::Sequential {
        order: vec![first],
    });
    assert_fires(
        &bundle,
        "team.member_unused",
        W,
        &format!("teams.{team}.members.{second}"),
    );
    assert_eq!(fired(&bundle, "team.member_unused").len(), 1);

    // A supervisor reaches its members through relationships.
    let mut bundle = base();
    let (team, first, second) =
        add_team(&mut bundle, |first, _| TeamTopologyDefinition::Supervisor {
            coordinator: first,
            mode: SupervisorMode::Delegate,
        });
    bundle
        .project
        .teams
        .get_mut(&team)
        .unwrap()
        .relationships
        .push(TeamRelationship {
            from: first,
            to: second,
            interaction: TeamInteraction::Delegate,
        });
    assert_silent(&bundle, "team.member_unused");
}

#[test]
fn team_budget_zero() {
    let mut bundle = base();
    let (team, ..) = add_team(&mut bundle, in_order);
    let policy = &mut bundle.project.teams.get_mut(&team).unwrap().policy;
    policy.max_concurrency = 0;
    policy.max_member_invocations = 0;
    assert_fires(
        &bundle,
        "team.budget_zero",
        E,
        &format!("teams.{team}.policy.max_concurrency"),
    );
    assert_fires(
        &bundle,
        "team.budget_zero",
        E,
        &format!("teams.{team}.policy.max_member_invocations"),
    );
}

#[test]
fn team_join_minimum_unreachable() {
    let mut bundle = base();
    let (team, ..) = add_team(&mut bundle, |first, second| {
        side_by_side(vec![first, second], ParallelCompletion::Minimum(3))
    });
    assert_fires(
        &bundle,
        "team.join_minimum_unreachable",
        E,
        &format!("teams.{team}.topology"),
    );
    let mut bundle = base();
    add_team(&mut bundle, |first, second| {
        side_by_side(vec![first, second], ParallelCompletion::Minimum(2))
    });
    assert_silent(&bundle, "team.join_minimum_unreachable");
}

// ── Tools, toolsets, guardrails, skills ─────────────────────────────────

#[test]
fn tool_unused() {
    let mut bundle = base();
    let tool = add_tool(&mut bundle, "Lookup");
    assert_fires(&bundle, "tool.unused", W, &format!("tools.{tool}"));
    let agent = first_agent(&bundle);
    attach_tool(&mut bundle, agent, tool);
    assert_silent(&bundle, "tool.unused");
}

#[test]
fn tool_description_empty() {
    let mut bundle = base();
    let tool = add_tool(&mut bundle, "Lookup");
    assert_silent(&bundle, "tool.description_empty");
    bundle.project.tools.get_mut(&tool).unwrap().description = String::new();
    assert_fires(
        &bundle,
        "tool.description_empty",
        W,
        &format!("tools.{tool}.description"),
    );
}

#[test]
fn toolset_unused() {
    let mut bundle = base();
    let tool = add_tool(&mut bundle, "Lookup");
    let toolset = add_toolset(
        &mut bundle,
        ToolsetSpec::Static {
            tools: vec![ToolRef {
                tool_id: tool,
                source: None,
            }],
        },
    );
    assert_fires(&bundle, "toolset.unused", W, &format!("toolsets.{toolset}"));
    // The tool is in a toolset, so it is the toolset that is reported.
    assert_silent(&bundle, "tool.unused");
    let agent = first_agent(&bundle);
    core(&mut bundle, agent).toolsets.push(ToolsetRef::new(toolset));
    assert_silent(&bundle, "toolset.unused");
}

fn add_mcp(bundle: &mut StudioProjectBundle, command: &str, arguments: &[&str]) -> Uuid {
    let toolset = add_toolset(
        bundle,
        ToolsetSpec::Mcp {
            command: command.into(),
            arguments: arguments.iter().map(|value| value.to_string()).collect(),
            credentials: vec![],
        },
    );
    let agent = first_agent(bundle);
    core(bundle, agent).toolsets.push(ToolsetRef::new(toolset));
    toolset
}

#[test]
fn toolset_mcp_command_has_arguments() {
    let mut bundle = base();
    let toolset = add_mcp(&mut bundle, "npx -y @acme/server", &[]);
    assert_fires(
        &bundle,
        "toolset.mcp_command_has_arguments",
        E,
        &format!("toolsets.{toolset}.spec.command"),
    );
    // One program name, or a path that happens to contain a space, is fine.
    for command in ["npx", "/Applications/My Tools/bin/server"] {
        let mut bundle = base();
        add_mcp(&mut bundle, command, &["-y", "@acme/server"]);
        assert_silent(&bundle, "toolset.mcp_command_has_arguments");
    }
}

#[test]
fn toolset_mcp_secret_in_arguments() {
    let mut bundle = base();
    let toolset = add_mcp(
        &mut bundle,
        "npx",
        &["-y", "@acme/server", "--token=ghp_0123456789abcdefghij"],
    );
    assert_fires(
        &bundle,
        "toolset.mcp_secret_in_arguments",
        W,
        &format!("toolsets.{toolset}.spec.arguments.2"),
    );
    let mut bundle = base();
    add_mcp(
        &mut bundle,
        "npx",
        &["-y", "@acme/server", "--root=/srv/data", "--token=$TOKEN"],
    );
    assert_silent(&bundle, "toolset.mcp_secret_in_arguments");
}

#[test]
fn agent_approval_without_tools() {
    let mut bundle = base();
    assert_silent(&bundle, "agent.approval_without_tools");
    let agent = first_agent(&bundle);
    core(&mut bundle, agent).tool_reliability.confirmation = ConfirmationPolicy::Always;
    assert_fires(
        &bundle,
        "agent.approval_without_tools",
        W,
        &format!("agents.{agent}.spec.tool_reliability.confirmation"),
    );
    // With a tool server to ask about, the setting means something.
    add_mcp(&mut bundle, "npx", &[]);
    assert_silent(&bundle, "agent.approval_without_tools");
}

#[test]
fn toolset_key_duplicate() {
    let mut bundle = base();
    add_mcp(&mut bundle, "npx", &[]);
    assert_silent(&bundle, "toolset.key_duplicate");
    // `add_toolset` gives every toolset the same key.
    let second = add_mcp(&mut bundle, "uvx", &[]);
    let first = *bundle
        .project
        .toolsets
        .keys()
        .find(|id| **id != second)
        .unwrap();
    let later = first.max(second);
    assert_fires(
        &bundle,
        "toolset.key_duplicate",
        E,
        &format!("toolsets.{later}.key"),
    );
}

#[test]
fn toolset_empty() {
    let mut bundle = base();
    let toolset = add_toolset(&mut bundle, ToolsetSpec::Static { tools: vec![] });
    assert_fires(
        &bundle,
        "toolset.empty",
        W,
        &format!("toolsets.{toolset}.spec.tools"),
    );
}

#[test]
fn toolset_mcp_command_empty() {
    let mcp = |command: &str| ToolsetSpec::Mcp {
        command: command.into(),
        arguments: vec![],
        credentials: vec![],
    };
    let mut bundle = base();
    let toolset = add_toolset(&mut bundle, mcp(" "));
    assert_fires(
        &bundle,
        "toolset.mcp_command_empty",
        E,
        &format!("toolsets.{toolset}.spec.command"),
    );
    bundle.project.toolsets.get_mut(&toolset).unwrap().spec = mcp("npx");
    assert_silent(&bundle, "toolset.mcp_command_empty");
    assert_silent(&bundle, "toolset.empty");
}

fn remote(url: &str, headers: Vec<McpHeader>) -> ToolsetSpec {
    ToolsetSpec::McpRemote {
        url: url.into(),
        headers,
    }
}

fn header(name: &str, credential: &str, prefix: &str) -> McpHeader {
    McpHeader {
        name: name.into(),
        credential: CredentialRequirementRef { key: key(credential) },
        prefix: prefix.into(),
    }
}

#[test]
fn toolset_mcp_url_checks() {
    let mut bundle = base();
    let toolset = add_toolset(&mut bundle, remote("  ", vec![]));
    let path = format!("toolsets.{toolset}.spec.url");
    assert_fires(&bundle, "toolset.mcp_url_empty", E, &path);

    bundle.project.toolsets.get_mut(&toolset).unwrap().spec = remote("mcp.example.com/v1", vec![]);
    assert_fires(&bundle, "toolset.mcp_url_invalid", E, &path);
    bundle.project.toolsets.get_mut(&toolset).unwrap().spec = remote("ftp://mcp.example.com", vec![]);
    assert_fires(&bundle, "toolset.mcp_url_invalid", E, &path);

    bundle.project.toolsets.get_mut(&toolset).unwrap().spec =
        remote("https://me:hunter22@mcp.example.com/v1", vec![]);
    assert_fires(&bundle, "toolset.mcp_url_has_credentials", E, &path);
    bundle.project.toolsets.get_mut(&toolset).unwrap().spec =
        remote("https://mcp.example.com/v1?api_key=abcd1234efgh", vec![]);
    assert_fires(&bundle, "toolset.mcp_url_has_credentials", E, &path);

    bundle.project.toolsets.get_mut(&toolset).unwrap().spec = remote("http://mcp.example.com/v1", vec![]);
    assert_fires(&bundle, "toolset.mcp_url_insecure", W, &path);

    // Plain http to this machine is fine; https anywhere is fine.
    for url in ["http://127.0.0.1:8798/mcp", "http://localhost:9000/mcp", "https://mcp.example.com/v1?region=eu"] {
        bundle.project.toolsets.get_mut(&toolset).unwrap().spec = remote(url, vec![]);
        for code in [
            "toolset.mcp_url_empty",
            "toolset.mcp_url_invalid",
            "toolset.mcp_url_has_credentials",
            "toolset.mcp_url_insecure",
        ] {
            assert_silent(&bundle, code);
        }
    }
}

#[test]
fn toolset_mcp_header_checks() {
    let mut bundle = base();
    declare_credential(&mut bundle, "mcp_token");
    let toolset = add_toolset(
        &mut bundle,
        remote("https://mcp.example.com/v1", vec![header("Bad Name", "mcp_token", "Bearer ")]),
    );
    assert_fires(
        &bundle,
        "toolset.mcp_header_invalid",
        E,
        &format!("toolsets.{toolset}.spec.headers.0.name"),
    );
    bundle.project.toolsets.get_mut(&toolset).unwrap().spec = remote(
        "https://mcp.example.com/v1",
        vec![header("Authorization", "mcp_token", "Bearer sk-live-0123456789abcdef")],
    );
    assert_fires(
        &bundle,
        "toolset.mcp_secret_in_header_prefix",
        W,
        &format!("toolsets.{toolset}.spec.headers.0.prefix"),
    );
    bundle.project.toolsets.get_mut(&toolset).unwrap().spec = remote(
        "https://mcp.example.com/v1",
        vec![header("Authorization", "mcp_token", "Bearer ")],
    );
    assert_silent(&bundle, "toolset.mcp_header_invalid");
    assert_silent(&bundle, "toolset.mcp_secret_in_header_prefix");
    // A header's credential counts as used, and an undeclared one is caught.
    assert_silent(&bundle, "requirement.credential_unused");
    bundle.project.toolsets.get_mut(&toolset).unwrap().spec = remote(
        "https://mcp.example.com/v1",
        vec![header("Authorization", "never_declared", "Bearer ")],
    );
    assert!(!fired(&bundle, "requirement.credential_undeclared").is_empty());
}

#[test]
fn agent_tool_confirmation_name_empty() {
    let mut bundle = base();
    let agent = first_agent(&bundle);
    let toolset = add_toolset(
        &mut bundle,
        ToolsetSpec::Mcp { command: "npx".into(), arguments: vec![], credentials: vec![] },
    );
    let mut reference = ToolsetRef::new(toolset);
    reference.confirmation = ToolsetConfirmation::Tools(["refund".to_string(), " ".to_string()].into_iter().collect());
    core(&mut bundle, agent).toolsets.push(reference);
    let index = core(&mut bundle, agent).toolsets.len() - 1;
    assert_fires(
        &bundle,
        "agent.tool_confirmation_name_empty",
        E,
        &format!("agents.{agent}.spec.config.core.toolsets.{index}.confirmation"),
    );
    core(&mut bundle, agent).toolsets[index].confirmation =
        ToolsetConfirmation::Tools(["refund".to_string()].into_iter().collect());
    assert_silent(&bundle, "agent.tool_confirmation_name_empty");
    core(&mut bundle, agent).toolsets[index].confirmation = ToolsetConfirmation::All;
    assert_silent(&bundle, "agent.tool_confirmation_name_empty");
}

#[test]
fn guardrail_unused() {
    let mut bundle = base();
    let id = fresh();
    bundle.project.guardrails.insert(
        id,
        GuardrailDefinition {
            id,
            name: "No secrets".into(),
            description: "Blocks secrets in answers.".into(),
            spec: GuardrailSpec::Builtin {
                adapter: key("pii"),
                config: BTreeMap::new(),
            },
            action: GuardrailAction::Block,
        },
    );
    assert_fires(&bundle, "guardrail.unused", W, &format!("guardrails.{id}"));
    let agent = first_agent(&bundle);
    core(&mut bundle, agent)
        .guardrails
        .output
        .push(GuardrailRef { guardrail_id: id });
    assert_silent(&bundle, "guardrail.unused");
}

#[test]
fn skill_unused() {
    let mut bundle = base();
    let id = fresh();
    bundle.project.skills.insert(
        id,
        SkillRequirement {
            id,
            package_id: fresh(),
            version: semver::Version::new(1, 0, 0),
            export: "refunds".into(),
            required: true,
            max_context_tokens: None,
        },
    );
    assert_fires(&bundle, "skill.unused", W, &format!("skills.{id}"));
    let agent = first_agent(&bundle);
    bundle
        .project
        .agents
        .get_mut(&agent)
        .unwrap()
        .skills
        .skills
        .push(id);
    assert_silent(&bundle, "skill.unused");
}

// ── Credentials and services ────────────────────────────────────────────

#[test]
fn requirement_credential_undeclared() {
    let mut bundle = base();
    let agent = first_agent(&bundle);
    core(&mut bundle, agent).model.credential = Some(CredentialRequirementRef {
        key: key("mistral_key"),
    });
    let message = assert_fires(
        &bundle,
        "requirement.credential_undeclared",
        E,
        &format!("agents.{agent}.spec.model.credential"),
    );
    assert!(message.contains("mistral_key"), "{message}");
    declare_credential(&mut bundle, "mistral_key");
    assert_silent(&bundle, "requirement.credential_undeclared");

    // Other places that name a credential.
    let mut bundle = base();
    let toolset = add_toolset(
        &mut bundle,
        ToolsetSpec::Mcp {
            command: "npx".into(),
            arguments: vec![],
            credentials: vec![CredentialRequirementRef {
                key: key("github_token"),
            }],
        },
    );
    assert_fires(
        &bundle,
        "requirement.credential_undeclared",
        E,
        &format!("toolsets.{toolset}.spec.credentials.0"),
    );

    // A tool's undeclared credential is already a structural finding.
    let mut bundle = base();
    let tool = add_tool(&mut bundle, "Lookup");
    bundle
        .project
        .tools
        .get_mut(&tool)
        .unwrap()
        .credential_requirements = vec![CredentialRequirementRef {
        key: key("orders_key"),
    }];
    assert_silent(&bundle, "requirement.credential_undeclared");
    assert_eq!(fired(&bundle, "requirement.credential_missing").len(), 1);
}

#[test]
fn requirement_credential_unused() {
    let mut bundle = base();
    assert_silent(&bundle, "requirement.credential_unused");
    declare_credential(&mut bundle, "spare_key");
    assert_fires(
        &bundle,
        "requirement.credential_unused",
        W,
        "credential_requirements.spare_key",
    );
    assert_eq!(fired(&bundle, "requirement.credential_unused").len(), 1);
    let tool = add_tool(&mut bundle, "Lookup");
    bundle
        .project
        .tools
        .get_mut(&tool)
        .unwrap()
        .credential_requirements = vec![CredentialRequirementRef {
        key: key("spare_key"),
    }];
    assert_silent(&bundle, "requirement.credential_unused");
}

#[test]
fn requirement_service_undeclared() {
    let mut bundle = base();
    let agent = first_agent(&bundle);
    bundle
        .project
        .agents
        .get_mut(&agent)
        .unwrap()
        .execution_requirements
        .services
        .insert(key("memory"));
    assert_fires(
        &bundle,
        "requirement.service_undeclared",
        E,
        &format!("agents.{agent}.execution_requirements.services"),
    );
    let flow = add_simple_workflow(&mut bundle);
    graph(&mut bundle, flow).checkpointing.service = Some(key("checkpoints"));
    assert_fires(
        &bundle,
        "requirement.service_undeclared",
        E,
        &format!("workflows.{flow}.spec.checkpointing.service"),
    );
    bundle
        .project
        .service_requirements
        .insert(key("memory"), ServiceRequirement::Memory { durable: true });
    bundle.project.service_requirements.insert(
        key("checkpoints"),
        ServiceRequirement::Checkpointer { durable: true },
    );
    assert_silent(&bundle, "requirement.service_undeclared");
    assert_silent(&bundle, "requirement.service_unused");
}

#[test]
fn requirement_service_unused() {
    let mut bundle = base();
    bundle
        .project
        .service_requirements
        .insert(key("cache"), ServiceRequirement::Cache { durable: false });
    assert_fires(
        &bundle,
        "requirement.service_unused",
        W,
        "service_requirements.cache",
    );
    assert_silent(&base(), "requirement.service_unused");
}

// ── Evaluation ──────────────────────────────────────────────────────────

#[test]
fn evaluation_suite_missing() {
    let mut bundle = untested();
    assert_fires(&bundle, "evaluation.suite_missing", W, "evaluation_suites");
    let id = entrypoint(&bundle);
    add_suite(&mut bundle, id, vec![case(says("Hello"))]);
    assert_eq!(check_bundle(&bundle), vec![]);
}

#[test]
fn evaluation_entrypoint_uncovered() {
    let mut bundle = base();
    let first = entrypoint(&bundle);
    let mut other = bundle.project.entrypoints[&first].clone();
    other.id = fresh();
    other.key = key("batch");
    other.name = "Batch".into();
    other.activations[0].id = fresh();
    let second = other.id;
    bundle.project.entrypoints.insert(second, other);
    add_suite(&mut bundle, first, vec![case(says("Hello"))]);
    assert_fires(
        &bundle,
        "evaluation.entrypoint_uncovered",
        W,
        &format!("entrypoints.{second}"),
    );
    assert_eq!(fired(&bundle, "evaluation.entrypoint_uncovered").len(), 1);
    add_suite(&mut bundle, second, vec![case(says("Done"))]);
    assert_silent(&bundle, "evaluation.entrypoint_uncovered");
}

#[test]
fn evaluation_case_checks_nothing() {
    let mut bundle = untested();
    let id = entrypoint(&bundle);
    add_suite(
        &mut bundle,
        id,
        vec![case(says("Hello")), case(EvaluationExpectation::default())],
    );
    assert_fires(
        &bundle,
        "evaluation.case_checks_nothing",
        W,
        "evaluation_suites.0.cases.1.expected",
    );
    assert_eq!(fired(&bundle, "evaluation.case_checks_nothing").len(), 1);
}

#[test]
fn evaluation_text_expectation_conflict() {
    let mut bundle = untested();
    let id = entrypoint(&bundle);
    let mut expected = says("refund");
    expected.excludes_text = vec!["sorry".into(), "refund".into()];
    add_suite(&mut bundle, id, vec![case(expected)]);
    assert_fires(
        &bundle,
        "evaluation.text_expectation_conflict",
        E,
        "evaluation_suites.0.cases.0.expected",
    );
    bundle.project.evaluation_suites[0].cases[0]
        .expected
        .excludes_text = vec!["sorry".into()];
    assert_silent(&bundle, "evaluation.text_expectation_conflict");
}

#[test]
fn evaluation_required_tool_unreachable() {
    let mut bundle = untested();
    let id = entrypoint(&bundle);
    let tool = add_tool(&mut bundle, "Lookup");
    let expected = EvaluationExpectation {
        required_tools: BTreeSet::from([tool]),
        ..EvaluationExpectation::default()
    };
    add_suite(&mut bundle, id, vec![case(expected)]);
    assert_fires(
        &bundle,
        "evaluation.required_tool_unreachable",
        W,
        "evaluation_suites.0.cases.0.expected.required_tools",
    );
    let agent = first_agent(&bundle);
    attach_tool(&mut bundle, agent, tool);
    assert_silent(&bundle, "evaluation.required_tool_unreachable");
}

// ── Built-in content and the catalog ────────────────────────────────────

#[test]
fn built_in_starters_and_templates_have_no_errors() {
    let mut bundles = Vec::new();
    for kind in [
        StarterKind::Agent,
        StarterKind::Workflow,
        StarterKind::Describe,
        StarterKind::BlankTeam,
    ] {
        let brief = matches!(kind, StarterKind::Describe).then_some("Summarise support tickets");
        let bundle = starter_bundle(fresh(), "Starter", kind, brief).expect("starter");
        bundles.push((format!("starter {kind:?}"), bundle));
    }
    let packages = builtin_packages().expect("templates");
    assert!(!packages.is_empty());
    for package in packages {
        let content = package.content.expect("built-in templates carry content");
        bundles.push((format!("template {}", package.name), content));
    }
    for (name, bundle) in &bundles {
        let findings = check_bundle(bundle);
        let errors: Vec<&Finding> = findings
            .iter()
            .filter(|finding| finding.severity == Severity::Error)
            .collect();
        assert!(errors.is_empty(), "{name} has errors: {errors:#?}");
        // Shown with `--nocapture`: the warnings built-in content raises today.
        let mut warnings = BTreeMap::<&str, usize>::new();
        for finding in &findings {
            *warnings.entry(finding.code.as_str()).or_default() += 1;
        }
        println!("{name}: {warnings:?}");
    }
}

fn is_rule_code(code: &str) -> bool {
    // ^[a-z]+(\.[a-z_]+)+$
    let mut parts = code.split('.');
    let namespace = parts.next().unwrap_or_default();
    let rest: Vec<&str> = parts.collect();
    !namespace.is_empty()
        && namespace.chars().all(|c| c.is_ascii_lowercase())
        && !rest.is_empty()
        && rest.iter().all(|part| {
            !part.is_empty() && part.chars().all(|c| c.is_ascii_lowercase() || c == '_')
        })
}

#[test]
fn catalog_codes_are_unique_and_well_formed() {
    assert!(is_rule_code("agent.instruction_empty"));
    for bad in [
        "agent", "Agent.x", "agent.", ".x", "agent.x1", "agent..x", "ag_ent.x",
    ] {
        assert!(!is_rule_code(bad), "{bad}");
    }
    let catalog = rule_catalog();
    assert!(!catalog.is_empty());
    let mut seen = BTreeSet::new();
    for rule in &catalog {
        assert!(is_rule_code(rule.code), "{} is not a rule code", rule.code);
        assert!(seen.insert(rule.code), "{} is listed twice", rule.code);
        assert!(rule.summary.ends_with('.'), "{}", rule.summary);
    }
}

#[test]
fn every_cataloged_rule_has_a_firing_test() {
    let source = include_str!("findings.rs");
    for rule in rule_catalog() {
        let call = format!("\"{}\",", rule.code);
        let fires = source.match_indices("assert_fires(").any(|(at, _)| {
            source[at..]
                .chars()
                .take(160)
                .collect::<String>()
                .contains(&call)
        });
        assert!(fires, "no test asserts that `{}` fires", rule.code);
    }
}

// ── Drawing forms and cards ─────────────────────────────────────────────

fn drawing() -> ToolsetSpec {
    ToolsetSpec::Builtin { adapter: key(GENUI_FORMS_ADAPTER), config: BTreeMap::new() }
}

/// The starter with its agent given the drawing toolset.
fn drawing_starter() -> StudioProjectBundle {
    let mut bundle = base();
    let toolset = add_toolset(&mut bundle, drawing());
    let agent = first_agent(&bundle);
    core(&mut bundle, agent).toolsets.push(ToolsetRef::new(toolset));
    bundle
}

#[test]
fn toolset_builtin_unknown() {
    let mut bundle = base();
    let toolset = add_toolset(
        &mut bundle,
        ToolsetSpec::Builtin { adapter: key("adk_surface_genui_charts"), config: BTreeMap::new() },
    );
    let agent = first_agent(&bundle);
    core(&mut bundle, agent).toolsets.push(ToolsetRef::new(toolset));
    assert_fires(
        &bundle,
        "toolset.builtin_unknown",
        E,
        &format!("toolsets.{toolset}.spec.adapter"),
    );
    assert_silent(&drawing_starter(), "toolset.builtin_unknown");
}

#[test]
fn agent_sampling_unsupported() {
    let mut bundle = base();
    let agent = first_agent(&bundle);
    core(&mut bundle, agent).model.provider = key("anthropic");
    core(&mut bundle, agent).model.model = "claude-sonnet-5-5".into();
    core(&mut bundle, agent).generation.temperature = Some(0.3);
    assert_fires(
        &bundle,
        "agent.sampling_unsupported",
        E,
        &format!("agents.{agent}.spec.config.core.generation.temperature"),
    );
    // Without it, or on a model that takes it, nothing to report.
    core(&mut bundle, agent).generation.temperature = None;
    assert_silent(&bundle, "agent.sampling_unsupported");
    core(&mut bundle, agent).model.model = "claude-sonnet-4-5".into();
    core(&mut bundle, agent).generation.temperature = Some(0.3);
    assert_silent(&bundle, "agent.sampling_unsupported");
}

#[test]
fn agent_web_search_provider_unsupported() {
    let search = || ToolsetSpec::Builtin { adapter: key(WEB_SEARCH_ADAPTER), config: BTreeMap::new() };
    let mut bundle = base();
    let toolset = add_toolset(&mut bundle, search());
    let agent = first_agent(&bundle);
    core(&mut bundle, agent).toolsets.push(ToolsetRef::new(toolset));
    core(&mut bundle, agent).model.provider = key("ollama");
    assert_fires(
        &bundle,
        "agent.web_search_provider_unsupported",
        E,
        &format!("agents.{agent}.spec.config.toolsets.0"),
    );
    // Anthropic, Gemini and OpenAI each have one.
    for provider in ["anthropic", "gemini", "openai"] {
        let mut bundle = base();
        let toolset = add_toolset(&mut bundle, search());
        let agent = first_agent(&bundle);
        core(&mut bundle, agent).toolsets.push(ToolsetRef::new(toolset));
        core(&mut bundle, agent).model.provider = key(provider);
        assert_silent(&bundle, "agent.web_search_provider_unsupported");
        assert_silent(&bundle, "toolset.builtin_unknown");
    }
}

#[test]
fn agent_draws_twice() {
    let mut bundle = drawing_starter();
    let charts = add_toolset(&mut bundle, ToolsetSpec::Builtin { adapter: key(INSIGHT_ADAPTER), config: BTreeMap::new() });
    let agent = first_agent(&bundle);
    assert_silent(&bundle, "agent.draws_twice");
    core(&mut bundle, agent).toolsets.push(ToolsetRef::new(charts));
    assert_fires(&bundle, "agent.draws_twice", E, &format!("agents.{agent}.spec.config.toolsets"));
}

#[test]
fn agent_draws_without_model_loop() {
    let mut bundle = base();
    let toolset = add_toolset(&mut bundle, drawing());
    let voice = add_agent(
        &mut bundle,
        "Voice",
        AgentSpec::Realtime(RealtimeAgentSpec {
            model: RealtimeModelRequirement {
                provider: key("openai"),
                model: "gpt-realtime".into(),
                credential: Some(CredentialRequirementRef { key: key("openai_key") }),
            },
            prompt: PromptPolicy {
                instruction: InstructionBinding::Static("Talk".into()),
                global_instruction: None,
            },
            voice: Some("alloy".into()),
            modalities: BTreeSet::from([RealtimeModality::Audio, RealtimeModality::Text]),
            vad: None,
            tools: vec![],
            toolsets: vec![ToolsetRef::new(toolset)],
            delegates: vec![],
            media: RealtimeMediaPolicy {
                input_audio_encoding: Some("pcm16".into()),
                output_audio_encoding: Some("pcm16".into()),
                transcription: true,
                interruption_detection: true,
                tool_choice: None,
                temperature: None,
                max_output_tokens: Some(100),
                cached_content_required: false,
                avatar: None,
            },
            provider_extensions: BTreeMap::new(),
        }),
    );
    assert_fires(
        &bundle,
        "agent.draws_without_model_loop",
        E,
        &format!("agents.{voice}.spec.config.toolsets.0"),
    );
    // An llm agent draws.
    assert_silent(&drawing_starter(), "agent.draws_without_model_loop");
}

#[test]
fn entrypoint_drawn_form_single_turn() {
    let mut bundle = drawing_starter();
    let id = entrypoint(&bundle);
    bundle.project.entrypoints.get_mut(&id).unwrap().activations[0].kind =
        ActivationKind::Manual { mode: ManualMode::SingleTurn };
    assert_fires(
        &bundle,
        "entrypoint.drawn_form_single_turn",
        W,
        &format!("entrypoints.{id}.activations"),
    );
    // A conversation takes the sent form in its next turn.
    assert_silent(&drawing_starter(), "entrypoint.drawn_form_single_turn");
    // Single turn without a drawing agent says nothing about forms.
    let mut plain = base();
    let id = entrypoint(&plain);
    plain.project.entrypoints.get_mut(&id).unwrap().activations[0].kind =
        ActivationKind::Manual { mode: ManualMode::SingleTurn };
    assert_silent(&plain, "entrypoint.drawn_form_single_turn");
}
