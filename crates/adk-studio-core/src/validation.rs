//! Infrastructure-free structural and reference validation.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Stable validation severity for UI, CLI, and API consumers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidationSeverity {
    Error,
    Warning,
}

/// One stable-code validation finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationFinding {
    pub code: String,
    pub severity: ValidationSeverity,
    pub path: String,
    pub message: String,
}

/// Most components of one kind (agents, workflows, tools, entrypoints, …) a
/// single project document may hold.
pub const MAX_COMPONENTS_PER_KIND: usize = 1_000;

/// Most nodes, or most edges, one declarative workflow may hold.
pub const MAX_WORKFLOW_GRAPH_ELEMENTS: usize = 2_000;

/// Validate identity, key namespaces, and all authored local references.
///
/// A document over the size limits is reported with only its limit findings:
/// the remaining checks scale with document size and are not worth running on
/// something that cannot be saved.
pub fn validate_document(document: &StudioProjectDocument) -> Vec<ValidationFinding> {
    let mut findings = size_limit_findings(document);
    if !findings.is_empty() {
        return findings;
    }
    validate_map_ids(&document.agents, "agents", |value| value.id, &mut findings);
    validate_map_ids(
        &document.workflows,
        "workflows",
        |value| value.id,
        &mut findings,
    );
    validate_map_ids(&document.teams, "teams", |value| value.id, &mut findings);
    validate_map_ids(&document.tools, "tools", |value| value.id, &mut findings);
    validate_map_ids(
        &document.toolsets,
        "toolsets",
        |value| value.id,
        &mut findings,
    );
    validate_map_ids(&document.skills, "skills", |value| value.id, &mut findings);
    validate_map_ids(
        &document.guardrails,
        "guardrails",
        |value| value.id,
        &mut findings,
    );
    validate_map_ids(
        &document.retrieval_pipelines,
        "retrieval_pipelines",
        |value| value.id,
        &mut findings,
    );
    validate_map_ids(
        &document.extensions,
        "extensions",
        |value| value.id,
        &mut findings,
    );
    validate_map_ids(
        &document.entrypoints,
        "entrypoints",
        |value| value.id,
        &mut findings,
    );
    validate_global_ids(document, &mut findings);
    validate_unique_project_keys(document, &mut findings);

    for (key, requirement) in &document.credential_requirements {
        if key != &requirement.key {
            findings.push(error(
                "identity.map_key_mismatch",
                format!("credential_requirements.{key}.key"),
                format!(
                    "map key `{key}` does not match embedded key `{}`",
                    requirement.key
                ),
            ));
        }
    }

    for key in document.vendor_extensions.keys() {
        if !is_namespaced(key) {
            findings.push(error(
                "extension.namespace_invalid",
                format!("vendor_extensions.{key}"),
                "vendor extension keys must be namespaced as `vendor.name`",
            ));
        }
    }

    for (id, agent) in &document.agents {
        validate_agent(document, agent, &format!("agents.{id}"), &mut findings);
    }
    for (id, workflow) in &document.workflows {
        validate_workflow(
            document,
            workflow,
            &format!("workflows.{id}"),
            &mut findings,
        );
    }
    for (id, team) in &document.teams {
        validate_team(document, team, &format!("teams.{id}"), &mut findings);
    }
    for (id, tool) in &document.tools {
        validate_tool(document, tool, &format!("tools.{id}"), &mut findings);
    }
    for (id, toolset) in &document.toolsets {
        if let ToolsetSpec::Static { tools } = &toolset.spec {
            for (index, reference) in tools.iter().enumerate() {
                if tool_ref_is_local(reference) && !document.tools.contains_key(&reference.tool_id)
                {
                    findings.push(dangling(
                        format!("toolsets.{id}.spec.tools.{index}"),
                        "tool",
                        reference.tool_id,
                    ));
                }
            }
        }
    }
    for (id, guardrail) in &document.guardrails {
        if let GuardrailSpec::Extension { extension } = &guardrail.spec {
            validate_extension_ref(
                document,
                extension,
                &format!("guardrails.{id}.spec"),
                &mut findings,
            );
        }
    }
    for (id, pipeline) in &document.retrieval_pipelines {
        if !document
            .service_requirements
            .contains_key(&pipeline.index_service)
        {
            findings.push(error(
                "requirement.service_missing",
                format!("retrieval_pipelines.{id}.index_service"),
                format!(
                    "service requirement `{}` is not defined",
                    pipeline.index_service
                ),
            ));
        }
    }
    for (id, entrypoint) in &document.entrypoints {
        validate_runnable(
            document,
            &entrypoint.runnable,
            &format!("entrypoints.{id}.runnable"),
            &mut findings,
        );
    }
    for (index, suite) in document.evaluation_suites.iter().enumerate() {
        let suite_path = format!("evaluation_suites.{index}");
        if !document.entrypoints.contains_key(&suite.entrypoint_id) {
            findings.push(dangling(
                format!("{suite_path}.entrypoint_id"),
                "entrypoint",
                suite.entrypoint_id,
            ));
        }
        if suite.cases.is_empty() {
            findings.push(error(
                "evaluation.suite_empty",
                format!("{suite_path}.cases"),
                "evaluation suite must contain at least one case",
            ));
        }
        let mut case_ids = BTreeSet::new();
        for (case_index, case) in suite.cases.iter().enumerate() {
            let case_path = format!("{suite_path}.cases.{case_index}");
            if !case_ids.insert(case.id) {
                findings.push(error(
                    "identity.duplicate",
                    format!("{case_path}.id"),
                    format!("evaluation case id `{}` is used more than once", case.id),
                ));
            }
            for tool_id in case
                .expected
                .required_tools
                .union(&case.expected.forbidden_tools)
            {
                if !document.tools.contains_key(tool_id) {
                    findings.push(dangling(
                        format!("{case_path}.expected.tools"),
                        "tool",
                        *tool_id,
                    ));
                }
            }
            for tool_id in case
                .expected
                .required_tools
                .intersection(&case.expected.forbidden_tools)
            {
                findings.push(error(
                    "evaluation.tool_expectation_conflict",
                    format!("{case_path}.expected"),
                    format!("tool `{tool_id}` is both required and forbidden"),
                ));
            }
            if let Some(scripted) = &case.scripted {
                for (call_index, call) in scripted.tool_calls.iter().enumerate() {
                    if !document.tools.contains_key(&call.tool_id) {
                        findings.push(dangling(
                            format!("{case_path}.scripted.tool_calls.{call_index}.tool_id"),
                            "tool",
                            call.tool_id,
                        ));
                    }
                }
            }
        }
    }
    validate_agent_composition(document, &mut findings);
    validate_workflow_composition(document, &mut findings);

    findings.sort_by(|left, right| left.code.cmp(&right.code).then(left.path.cmp(&right.path)));
    findings
}

/// Validate the project and its separate presentation envelope together.
pub fn validate_bundle(bundle: &StudioProjectBundle) -> Vec<ValidationFinding> {
    let mut findings = validate_document(&bundle.project);
    if bundle.project.project_id != bundle.layout.project_id {
        findings.push(error(
            "layout.project_mismatch",
            "layout.project_id",
            format!(
                "layout project `{}` does not match executable project `{}`",
                bundle.layout.project_id, bundle.project.project_id
            ),
        ));
    }
    if bundle.project.schema_version != bundle.layout.schema_version {
        findings.push(error(
            "layout.schema_version_mismatch",
            "layout.schema_version",
            format!(
                "layout schema `{}` does not match executable schema `{}`",
                bundle.layout.schema_version, bundle.project.schema_version
            ),
        ));
    }
    findings.sort_by(|left, right| left.code.cmp(&right.code).then(left.path.cmp(&right.path)));
    findings
}

fn size_limit_findings(document: &StudioProjectDocument) -> Vec<ValidationFinding> {
    let counts = [
        ("agents", document.agents.len()),
        ("workflows", document.workflows.len()),
        ("teams", document.teams.len()),
        ("tools", document.tools.len()),
        ("toolsets", document.toolsets.len()),
        ("skills", document.skills.len()),
        ("guardrails", document.guardrails.len()),
        ("retrieval_pipelines", document.retrieval_pipelines.len()),
        ("extensions", document.extensions.len()),
        ("service_requirements", document.service_requirements.len()),
        (
            "credential_requirements",
            document.credential_requirements.len(),
        ),
        ("entrypoints", document.entrypoints.len()),
        ("evaluation_suites", document.evaluation_suites.len()),
        ("vendor_extensions", document.vendor_extensions.len()),
    ];
    let mut findings = counts
        .into_iter()
        .filter(|(_, count)| *count > MAX_COMPONENTS_PER_KIND)
        .map(|(path, count)| {
            error(
                "document.component_limit_exceeded",
                path,
                format!("{count} {path} exceed the limit of {MAX_COMPONENTS_PER_KIND} per project"),
            )
        })
        .collect::<Vec<_>>();
    for (id, workflow) in &document.workflows {
        let WorkflowSpec::Declarative(graph) = &workflow.spec else {
            continue;
        };
        for (part, count) in [("nodes", graph.nodes.len()), ("edges", graph.edges.len())] {
            if count > MAX_WORKFLOW_GRAPH_ELEMENTS {
                findings.push(error(
                    "workflow.graph_limit_exceeded",
                    format!("workflows.{id}.spec.{part}"),
                    format!(
                        "{count} workflow {part} exceed the limit of \
                         {MAX_WORKFLOW_GRAPH_ELEMENTS} per workflow"
                    ),
                ));
            }
        }
    }
    findings
}

fn validate_map_ids<T>(
    values: &BTreeMap<Uuid, T>,
    path: &str,
    id: impl Fn(&T) -> Uuid,
    findings: &mut Vec<ValidationFinding>,
) {
    for (key, value) in values {
        let embedded = id(value);
        if *key != embedded {
            findings.push(error(
                "identity.map_key_mismatch",
                format!("{path}.{key}.id"),
                format!("map key `{key}` does not match embedded id `{embedded}`"),
            ));
        }
    }
}

fn validate_global_ids(document: &StudioProjectDocument, findings: &mut Vec<ValidationFinding>) {
    let mut owners: BTreeMap<Uuid, &'static str> = BTreeMap::new();
    let groups: [(&str, Vec<Uuid>); 10] = [
        ("agents", document.agents.keys().copied().collect()),
        ("workflows", document.workflows.keys().copied().collect()),
        ("teams", document.teams.keys().copied().collect()),
        ("tools", document.tools.keys().copied().collect()),
        ("toolsets", document.toolsets.keys().copied().collect()),
        ("skills", document.skills.keys().copied().collect()),
        ("guardrails", document.guardrails.keys().copied().collect()),
        (
            "retrieval_pipelines",
            document.retrieval_pipelines.keys().copied().collect(),
        ),
        ("extensions", document.extensions.keys().copied().collect()),
        (
            "entrypoints",
            document.entrypoints.keys().copied().collect(),
        ),
    ];
    for (owner, ids) in groups {
        for id in ids {
            if let Some(previous) = owners.insert(id, owner) {
                findings.push(error(
                    "identity.duplicate",
                    format!("{owner}.{id}"),
                    format!("id `{id}` is already owned by `{previous}`"),
                ));
            }
        }
    }
}

fn validate_unique_project_keys(
    document: &StudioProjectDocument,
    findings: &mut Vec<ValidationFinding>,
) {
    let mut entrypoint_keys = BTreeSet::new();
    let mut evaluation_ids = BTreeSet::new();
    for (id, entrypoint) in &document.entrypoints {
        if !entrypoint_keys.insert(entrypoint.key.clone()) {
            findings.push(error(
                "identity.duplicate_key",
                format!("entrypoints.{id}.key"),
                format!("entrypoint key `{}` is used more than once", entrypoint.key),
            ));
        }
        let mut activation_ids = BTreeSet::new();
        let mut activation_keys = BTreeSet::new();
        for (index, activation) in entrypoint.activations.iter().enumerate() {
            if !activation_ids.insert(activation.id) {
                findings.push(error(
                    "identity.duplicate",
                    format!("entrypoints.{id}.activations.{index}.id"),
                    format!("activation id `{}` is used more than once", activation.id),
                ));
            }
            if !activation_keys.insert(activation.key.clone()) {
                findings.push(error(
                    "identity.duplicate_key",
                    format!("entrypoints.{id}.activations.{index}.key"),
                    format!("activation key `{}` is used more than once", activation.key),
                ));
            }
        }
    }
    for (index, suite) in document.evaluation_suites.iter().enumerate() {
        if !evaluation_ids.insert(suite.id) {
            findings.push(error(
                "identity.duplicate",
                format!("evaluation_suites.{index}.id"),
                format!("evaluation suite id `{}` is used more than once", suite.id),
            ));
        }
    }
}

fn validate_agent(
    document: &StudioProjectDocument,
    agent: &AgentDefinition,
    path: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    match &agent.spec {
        AgentSpec::Llm(spec) => validate_model_core(document, &spec.core, path, findings),
        AgentSpec::CodeAct(spec) => validate_model_core(document, &spec.core, path, findings),
        AgentSpec::Realtime(spec) => {
            for (index, reference) in spec.tools.iter().enumerate() {
                validate_tool_ref(
                    document,
                    reference,
                    &format!("{path}.spec.tools.{index}"),
                    findings,
                );
            }
            for (index, reference) in spec.toolsets.iter().enumerate() {
                validate_toolset_ref(
                    document,
                    reference,
                    &format!("{path}.spec.toolsets.{index}"),
                    findings,
                );
            }
            for (index, reference) in spec.delegates.iter().enumerate() {
                validate_runnable(
                    document,
                    reference,
                    &format!("{path}.spec.delegates.{index}"),
                    findings,
                );
            }
        }
        AgentSpec::Sequential(spec) => {
            validate_nonempty_members(&spec.members, path, findings);
            validate_runnables(document, &spec.members, path, findings);
        }
        AgentSpec::Parallel(spec) => {
            validate_nonempty_members(&spec.members, path, findings);
            validate_runnables(document, &spec.members, path, findings);
        }
        AgentSpec::Loop(spec) => {
            validate_nonempty_members(&spec.members, path, findings);
            validate_runnables(document, &spec.members, path, findings);
            if spec.max_iterations == 0 {
                findings.push(error(
                    "agent.loop_bound_invalid",
                    format!("{path}.spec.max_iterations"),
                    "loop maximum iterations must be greater than zero",
                ));
            }
        }
        AgentSpec::Conditional(spec) => {
            if matches!(&spec.condition, ConditionSpec::Expression { expression } if expression.trim().is_empty())
            {
                findings.push(error(
                    "agent.condition_empty",
                    format!("{path}.spec.condition"),
                    "conditional expression cannot be empty",
                ));
            }
            validate_runnable(
                document,
                &spec.if_true,
                &format!("{path}.spec.if_true"),
                findings,
            );
            if let Some(reference) = &spec.if_false {
                validate_runnable(
                    document,
                    reference,
                    &format!("{path}.spec.if_false"),
                    findings,
                );
            }
        }
        AgentSpec::LlmConditional(spec) => {
            if spec.routes.is_empty() {
                findings.push(error(
                    "agent.routes_empty",
                    format!("{path}.spec.routes"),
                    "LLM-Conditional requires at least one route",
                ));
            }
            for label in spec.routes.keys() {
                if label.trim().is_empty() {
                    findings.push(error(
                        "agent.route_label_empty",
                        format!("{path}.spec.routes"),
                        "LLM-Conditional route labels cannot be empty",
                    ));
                }
            }
            for (label, reference) in &spec.routes {
                validate_runnable(
                    document,
                    reference,
                    &format!("{path}.spec.routes.{label}"),
                    findings,
                );
            }
            if let Some(reference) = &spec.default_route {
                validate_runnable(
                    document,
                    reference,
                    &format!("{path}.spec.default_route"),
                    findings,
                );
            }
        }
        AgentSpec::Custom(spec) => validate_runnables(document, &spec.sub_agents, path, findings),
        AgentSpec::Remote(_) => {}
    }
    for skill in &agent.skills.skills {
        if !document.skills.contains_key(skill) {
            findings.push(dangling(format!("{path}.skills"), "skill", *skill));
        }
    }
}

fn validate_nonempty_members(
    members: &[RunnableRef],
    path: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    if members.is_empty() {
        findings.push(error(
            "agent.members_empty",
            format!("{path}.spec.members"),
            "composition agent requires at least one member",
        ));
    }
}

fn validate_agent_composition(
    document: &StudioProjectDocument,
    findings: &mut Vec<ValidationFinding>,
) {
    report_cycles(
        document.agents.keys().copied(),
        |id| {
            document
                .agents
                .get(&id)
                .map(agent_child_refs)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|child| match child {
                    RunnableRef::Agent(ComponentSourceRef::Local { component_id }) => {
                        Some(*component_id)
                    }
                    _ => None,
                })
                .collect()
        },
        |id, cycle| {
            findings.push(error(
                "agent.composition_cycle",
                format!("agents.{id}.spec"),
                format!("agent composition cycle: {}", cycle.join(" -> ")),
            ));
        },
    );
}

/// One vertex being explored by [`report_cycles`]: its children and how many
/// of them have been looked at.
struct DepthFirstFrame {
    id: Uuid,
    children: Vec<Uuid>,
    next: usize,
}

/// Report every back edge of a directed reference graph as a cycle.
///
/// The walk is iterative: a delegation chain as long as a request body allows
/// must not be able to exhaust the thread's stack. Vertices are explored in
/// `roots` order and children in declaration order, so findings are stable.
/// `on_cycle` receives the vertex whose reference closes the cycle and the
/// cycle's path, starting and ending at the repeated vertex.
fn report_cycles(
    roots: impl Iterator<Item = Uuid>,
    children_of: impl Fn(Uuid) -> Vec<Uuid>,
    mut on_cycle: impl FnMut(Uuid, &[String]),
) {
    const ON_PATH: u8 = 1;
    const DONE: u8 = 2;
    let mut states = BTreeMap::<Uuid, u8>::new();
    for root in roots {
        if states.contains_key(&root) {
            continue;
        }
        states.insert(root, ON_PATH);
        let mut stack = vec![DepthFirstFrame {
            id: root,
            children: children_of(root),
            next: 0,
        }];
        while let Some(frame) = stack.last_mut() {
            let Some(child) = frame.children.get(frame.next).copied() else {
                states.insert(frame.id, DONE);
                stack.pop();
                continue;
            };
            frame.next += 1;
            let id = frame.id;
            match states.get(&child).copied() {
                None => {
                    states.insert(child, ON_PATH);
                    stack.push(DepthFirstFrame {
                        id: child,
                        children: children_of(child),
                        next: 0,
                    });
                }
                Some(ON_PATH) => {
                    let start = stack
                        .iter()
                        .position(|candidate| candidate.id == child)
                        .unwrap_or(0);
                    let mut cycle = stack[start..]
                        .iter()
                        .map(|frame| frame.id.to_string())
                        .collect::<Vec<_>>();
                    cycle.push(child.to_string());
                    on_cycle(id, &cycle);
                }
                Some(_) => {}
            }
        }
    }
}

fn agent_child_refs(agent: &AgentDefinition) -> Vec<&RunnableRef> {
    match &agent.spec {
        AgentSpec::Llm(spec) => spec.core.delegates.iter().collect(),
        AgentSpec::CodeAct(spec) => spec.core.delegates.iter().collect(),
        AgentSpec::Realtime(spec) => spec.delegates.iter().collect(),
        AgentSpec::Sequential(spec) => spec.members.iter().collect(),
        AgentSpec::Parallel(spec) => spec.members.iter().collect(),
        AgentSpec::Loop(spec) => spec.members.iter().collect(),
        AgentSpec::Conditional(spec) => std::iter::once(&spec.if_true)
            .chain(spec.if_false.iter())
            .collect(),
        AgentSpec::LlmConditional(spec) => spec
            .routes
            .values()
            .chain(spec.default_route.iter())
            .collect(),
        AgentSpec::Custom(spec) => spec.sub_agents.iter().collect(),
        AgentSpec::Remote(_) => vec![],
    }
}

fn validate_model_core(
    document: &StudioProjectDocument,
    core: &ModelAgentCore,
    path: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    for (index, reference) in core.tools.iter().enumerate() {
        validate_tool_ref(
            document,
            reference,
            &format!("{path}.spec.tools.{index}"),
            findings,
        );
    }
    for (index, reference) in core.toolsets.iter().enumerate() {
        validate_toolset_ref(
            document,
            reference,
            &format!("{path}.spec.toolsets.{index}"),
            findings,
        );
    }
    for (index, reference) in core.delegates.iter().enumerate() {
        validate_runnable(
            document,
            reference,
            &format!("{path}.spec.delegates.{index}"),
            findings,
        );
    }
    for reference in core.guardrails.input.iter().chain(&core.guardrails.output) {
        if !document.guardrails.contains_key(&reference.guardrail_id) {
            findings.push(dangling(
                format!("{path}.spec.guardrails"),
                "guardrail",
                reference.guardrail_id,
            ));
        }
    }
}

fn validate_workflow(
    document: &StudioProjectDocument,
    workflow: &WorkflowDefinition,
    path: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    let WorkflowSpec::Declarative(graph) = &workflow.spec else {
        return;
    };
    validate_map_ids(
        &graph.nodes,
        &format!("{path}.spec.nodes"),
        |value| value.id,
        findings,
    );
    for (channel, definition) in &graph.state.channels {
        let compatible = match definition.reducer {
            StateReducer::Append | StateReducer::MessageMerge => definition
                .default
                .as_ref()
                .is_none_or(serde_json::Value::is_array),
            StateReducer::NumericSum => definition
                .default
                .as_ref()
                .is_none_or(serde_json::Value::is_number),
            StateReducer::Overwrite | StateReducer::Extension { .. } => true,
        };
        if !compatible {
            findings.push(error(
                "workflow.reducer_default_mismatch",
                format!("{path}.spec.state.channels.{channel}.default"),
                "channel default is incompatible with its reducer",
            ));
        }
    }
    for (node_id, node) in &graph.nodes {
        let node_path = format!("{path}.spec.nodes.{node_id}.spec");
        match &node.spec {
            WorkflowNodeSpec::Agent(spec) => {
                if !matches!(spec.agent, RunnableRef::Agent(_)) {
                    findings.push(kind_mismatch(&node_path, "agent"));
                }
                validate_runnable(document, &spec.agent, &node_path, findings);
            }
            WorkflowNodeSpec::Team(spec) => {
                if !matches!(spec.team, RunnableRef::Team(_)) {
                    findings.push(kind_mismatch(&node_path, "team"));
                }
                validate_runnable(document, &spec.team, &node_path, findings);
            }
            WorkflowNodeSpec::Subgraph(spec) => {
                if !matches!(spec.workflow, RunnableRef::Workflow(_)) {
                    findings.push(kind_mismatch(&node_path, "workflow"));
                }
                validate_runnable(document, &spec.workflow, &node_path, findings);
            }
            WorkflowNodeSpec::Function(spec) => {
                validate_extension_ref(document, &spec.extension, &node_path, findings);
            }
            WorkflowNodeSpec::Action(_) | WorkflowNodeSpec::Passthrough => {}
        }
    }
    for (index, edge) in graph.edges.iter().enumerate() {
        let edge_path = format!("{path}.spec.edges.{index}");
        match edge {
            WorkflowEdge::Entry { targets } => {
                for target in targets {
                    validate_node_id(&graph.nodes, *target, &edge_path, findings);
                }
            }
            WorkflowEdge::Direct { source, target } => {
                validate_node_id(&graph.nodes, *source, &edge_path, findings);
                validate_target(&graph.nodes, target, &edge_path, findings);
            }
            WorkflowEdge::Conditional {
                source,
                router,
                routes,
            } => {
                validate_node_id(&graph.nodes, *source, &edge_path, findings);
                for target in routes.values() {
                    validate_target(&graph.nodes, target, &edge_path, findings);
                }
                validate_router_contract(document, graph, router, routes, &edge_path, findings);
            }
        }
    }
    validate_graph_topology(graph, path, findings);
}

fn validate_router_contract(
    document: &StudioProjectDocument,
    graph: &DeclarativeGraphSpec,
    router: &RouterSpec,
    routes: &BTreeMap<String, WorkflowTarget>,
    path: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    let require_channel = |field: &str, findings: &mut Vec<ValidationFinding>| {
        if !graph.state.channels.contains_key(field) {
            findings.push(error(
                "workflow.router_channel_missing",
                format!("{path}.router"),
                format!("router reads undeclared state channel `{field}`"),
            ));
        }
    };
    let require_routes = |expected: &[&str], findings: &mut Vec<ValidationFinding>| {
        let actual = routes.keys().map(String::as_str).collect::<BTreeSet<_>>();
        let expected = expected.iter().copied().collect::<BTreeSet<_>>();
        if actual != expected {
            findings.push(error(
                "workflow.router_routes_mismatch",
                format!("{path}.routes"),
                format!(
                    "router requires exactly these route keys: {}",
                    expected.into_iter().collect::<Vec<_>>().join(", ")
                ),
            ));
        }
    };

    match router {
        RouterSpec::StateField { field } => require_channel(field, findings),
        RouterSpec::BooleanField { field } => {
            require_channel(field, findings);
            require_routes(&["false", "true"], findings);
        }
        RouterSpec::ToolCallPresence { tool_id } => {
            require_channel("messages", findings);
            require_routes(&["false", "true"], findings);
            if !document.tools.contains_key(tool_id) {
                findings.push(dangling(format!("{path}.router.tool_id"), "tool", *tool_id));
            }
        }
        RouterSpec::MaximumIterations { maximum } => {
            require_channel("iteration", findings);
            require_routes(&["continue", "done"], findings);
            if *maximum == 0 {
                findings.push(error(
                    "workflow.router_maximum_invalid",
                    format!("{path}.router.maximum"),
                    "maximum iterations must be greater than zero",
                ));
            }
        }
        RouterSpec::ErrorPresence => {
            require_channel("error", findings);
            require_routes(&["false", "true"], findings);
        }
        RouterSpec::Expression { .. } | RouterSpec::Extension { .. } => {}
    }
}

fn validate_graph_topology(
    graph: &DeclarativeGraphSpec,
    path: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    let mut entries = BTreeSet::new();
    let mut adjacency = BTreeMap::<Uuid, BTreeSet<Uuid>>::new();
    let mut incoming = BTreeMap::<Uuid, u32>::new();
    let mut has_end = false;
    for (index, edge) in graph.edges.iter().enumerate() {
        let edge_path = format!("{path}.spec.edges.{index}");
        match edge {
            WorkflowEdge::Entry { targets } => {
                if targets.is_empty() {
                    findings.push(error(
                        "workflow.entry_empty",
                        edge_path,
                        "entry edge must select at least one node",
                    ));
                }
                for target in targets {
                    entries.insert(*target);
                    *incoming.entry(*target).or_default() += 1;
                }
            }
            WorkflowEdge::Direct { source, target } => match target {
                WorkflowTarget::Node(target) => {
                    adjacency.entry(*source).or_default().insert(*target);
                    *incoming.entry(*target).or_default() += 1;
                }
                WorkflowTarget::End => has_end = true,
            },
            WorkflowEdge::Conditional { source, routes, .. } => {
                if routes.is_empty() {
                    findings.push(error(
                        "workflow.conditional_routes_empty",
                        edge_path,
                        "conditional edge must declare at least one route",
                    ));
                }
                for target in routes.values() {
                    match target {
                        WorkflowTarget::Node(target) => {
                            adjacency.entry(*source).or_default().insert(*target);
                            *incoming.entry(*target).or_default() += 1;
                        }
                        WorkflowTarget::End => has_end = true,
                    }
                }
            }
        }
    }
    if !graph.nodes.is_empty() && entries.is_empty() {
        findings.push(error(
            "workflow.entry_missing",
            format!("{path}.spec.edges"),
            "declarative workflow has nodes but no entry edge",
        ));
    }
    if !graph.nodes.is_empty() && !has_end {
        findings.push(error(
            "workflow.terminal_missing",
            format!("{path}.spec.edges"),
            "declarative workflow has no explicit route to END",
        ));
    }
    let mut reachable = entries.clone();
    let mut queue = entries.into_iter().collect::<Vec<_>>();
    while let Some(source) = queue.pop() {
        for target in adjacency.get(&source).into_iter().flatten() {
            if reachable.insert(*target) {
                queue.push(*target);
            }
        }
    }
    for node_id in graph.nodes.keys() {
        if !reachable.contains(node_id) {
            findings.push(error(
                "workflow.node_unreachable",
                format!("{path}.spec.nodes.{node_id}"),
                "workflow node is not reachable from START",
            ));
        }
        let predecessor_count = incoming.get(node_id).copied().unwrap_or_default();
        let fan_in = &graph.nodes[node_id].graph_policy.fan_in;
        if predecessor_count > 1 && fan_in.is_none() {
            findings.push(error(
                "workflow.fan_in_ambiguous",
                format!("{path}.spec.nodes.{node_id}.graph_policy.fan_in"),
                "node has multiple predecessors and requires an explicit fan-in policy",
            ));
        }
        if fan_in
            .as_ref()
            .and_then(|policy| policy.minimum_predecessors)
            > Some(predecessor_count)
        {
            findings.push(error(
                "workflow.fan_in_minimum_invalid",
                format!("{path}.spec.nodes.{node_id}.graph_policy.fan_in.minimum_predecessors"),
                "minimum predecessors exceeds the node's predecessor count",
            ));
        }
    }
}

fn validate_workflow_composition(
    document: &StudioProjectDocument,
    findings: &mut Vec<ValidationFinding>,
) {
    report_cycles(
        document.workflows.keys().copied(),
        |id| {
            document
                .workflows
                .get(&id)
                .and_then(|workflow| match &workflow.spec {
                    WorkflowSpec::Declarative(graph) => Some(
                        graph
                            .nodes
                            .values()
                            .filter_map(|node| match &node.spec {
                                WorkflowNodeSpec::Subgraph(SubgraphNodeSpec {
                                    workflow:
                                        RunnableRef::Workflow(ComponentSourceRef::Local {
                                            component_id,
                                        }),
                                    ..
                                }) => Some(*component_id),
                                _ => None,
                            })
                            .collect::<Vec<_>>(),
                    ),
                    WorkflowSpec::Functional(_) => None,
                })
                .unwrap_or_default()
        },
        |id, cycle| {
            findings.push(error(
                "workflow.definition_cycle",
                format!("workflows.{id}.spec"),
                format!("recursive workflow definition: {}", cycle.join(" -> ")),
            ));
        },
    );
}

fn validate_team(
    document: &StudioProjectDocument,
    team: &TeamDefinition,
    path: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    validate_map_ids(
        &team.members,
        &format!("{path}.members"),
        |value| value.id,
        findings,
    );
    for (id, member) in &team.members {
        validate_runnable(
            document,
            &member.runnable,
            &format!("{path}.members.{id}.runnable"),
            findings,
        );
    }
    for (index, relationship) in team.relationships.iter().enumerate() {
        for member in [relationship.from, relationship.to] {
            if !team.members.contains_key(&member) {
                findings.push(dangling(
                    format!("{path}.relationships.{index}"),
                    "team member",
                    member,
                ));
            }
        }
    }
    if !team.members.contains_key(&team.policy.root_member) {
        findings.push(dangling(
            format!("{path}.policy.root_member"),
            "team member",
            team.policy.root_member,
        ));
    }
}

fn validate_tool(
    document: &StudioProjectDocument,
    tool: &ToolDefinition,
    path: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    match &tool.spec {
        ToolSpec::Extension { extension } => {
            validate_extension_ref(document, extension, path, findings)
        }
        ToolSpec::AgentTool { runnable } => validate_runnable(document, runnable, path, findings),
        ToolSpec::WorkflowTool { workflow, .. } => {
            if !matches!(workflow, RunnableRef::Workflow(_)) {
                findings.push(kind_mismatch(path, "workflow"));
            }
            validate_runnable(document, workflow, path, findings);
        }
        ToolSpec::Builtin { .. } => {}
    }
    for reference in &tool.credential_requirements {
        if !document
            .credential_requirements
            .contains_key(&reference.key)
        {
            findings.push(error(
                "requirement.credential_missing",
                path,
                format!("credential requirement `{}` is not defined", reference.key),
            ));
        }
    }
}

fn validate_runnables(
    document: &StudioProjectDocument,
    references: &[RunnableRef],
    path: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    for (index, reference) in references.iter().enumerate() {
        validate_runnable(
            document,
            reference,
            &format!("{path}.members.{index}"),
            findings,
        );
    }
}

fn validate_runnable(
    document: &StudioProjectDocument,
    reference: &RunnableRef,
    path: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    match reference {
        RunnableRef::Agent(ComponentSourceRef::Local { component_id })
            if !document.agents.contains_key(component_id) =>
        {
            findings.push(dangling(path, "agent", *component_id));
        }
        RunnableRef::Workflow(ComponentSourceRef::Local { component_id })
            if !document.workflows.contains_key(component_id) =>
        {
            findings.push(dangling(path, "workflow", *component_id));
        }
        RunnableRef::Team(ComponentSourceRef::Local { component_id })
            if !document.teams.contains_key(component_id) =>
        {
            findings.push(dangling(path, "team", *component_id));
        }
        _ => {}
    }
}

fn validate_tool_ref(
    document: &StudioProjectDocument,
    reference: &ToolRef,
    path: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    if tool_ref_is_local(reference) && !document.tools.contains_key(&reference.tool_id) {
        findings.push(dangling(path, "tool", reference.tool_id));
    }
}

fn tool_ref_is_local(reference: &ToolRef) -> bool {
    match &reference.source {
        None => true,
        Some(ComponentSourceRef::Local { component_id }) => *component_id == reference.tool_id,
        Some(ComponentSourceRef::Package { .. }) => false,
    }
}

fn validate_toolset_ref(
    document: &StudioProjectDocument,
    reference: &ToolsetRef,
    path: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    if !document.toolsets.contains_key(&reference.toolset_id) {
        findings.push(dangling(path, "toolset", reference.toolset_id));
    }
}

fn validate_extension_ref(
    document: &StudioProjectDocument,
    reference: &ExtensionRef,
    path: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    let exists = document.extensions.values().any(|requirement| {
        requirement.package_id == reference.package_id
            && requirement.version == reference.version
            && requirement.exports.contains(&reference.export)
    });
    if !exists {
        findings.push(error(
            "reference.extension_missing",
            path,
            format!(
                "extension export `{}` at {} is not required by this project",
                reference.export, reference.version
            ),
        ));
    }
}

fn validate_node_id(
    nodes: &BTreeMap<Uuid, WorkflowNode>,
    id: Uuid,
    path: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    if !nodes.contains_key(&id) {
        findings.push(dangling(path, "workflow node", id));
    }
}

fn validate_target(
    nodes: &BTreeMap<Uuid, WorkflowNode>,
    target: &WorkflowTarget,
    path: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    if let WorkflowTarget::Node(id) = target {
        validate_node_id(nodes, *id, path, findings);
    }
}

fn is_namespaced(value: &str) -> bool {
    let Some((vendor, key)) = value.split_once('.') else {
        return false;
    };
    !vendor.is_empty() && !key.is_empty() && !key.contains('.')
}

fn error(
    code: impl Into<String>,
    path: impl Into<String>,
    message: impl Into<String>,
) -> ValidationFinding {
    ValidationFinding {
        code: code.into(),
        severity: ValidationSeverity::Error,
        path: path.into(),
        message: message.into(),
    }
}

fn dangling(path: impl Into<String>, kind: &str, id: Uuid) -> ValidationFinding {
    error(
        "reference.dangling",
        path,
        format!("{kind} `{id}` is not defined in this project"),
    )
}

fn kind_mismatch(path: impl Into<String>, expected: &str) -> ValidationFinding {
    error(
        "reference.kind_mismatch",
        path,
        format!("this reference must select a {expected}"),
    )
}
