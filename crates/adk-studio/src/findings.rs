//! Findings for a canonical project: what would go wrong, decided before a run.
//!
//! One function, [`check_bundle`], answers for every surface. The canvas marks
//! nodes with these, `adk-studio check` prints them, and the MCP `studio_check`
//! tool returns them, so a person and a coding agent are always looking at the
//! same list with the same codes.

use adk_studio_core::{
    ActionSpec, ActivationKind, AgentDefinition, AgentSpec, ComponentSourceRef, ConfirmationPolicy,
    InstructionBinding, ModelAgentCore, ParallelCompletion, RouterSpec, RunnableRef,
    SharedStatePolicy, StableKey, StudioProjectBundle, StudioProjectDocument, TeamDefinition,
    TeamTopologyDefinition, ToolRef, ToolSpec, ToolsetRef, ToolsetSpec, ValidationSeverity,
    WorkflowEdge, WorkflowNodeSpec, WorkflowSpec, WorkflowTarget, validate_bundle,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// The project cannot be built or run until this is fixed.
    Error,
    /// The project runs, but probably not the way its author intends.
    Warning,
}

/// One thing to fix, addressed so a tool can point at it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// Stable identifier, safe to match on in scripts and agent prompts.
    pub code: String,
    pub severity: Severity,
    /// JSON-pointer-like path into `studio.project.json`.
    pub path: String,
    pub message: String,
}

/// Counts for a status line or an exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Summary {
    pub errors: usize,
    pub warnings: usize,
}

impl Summary {
    pub fn of(findings: &[Finding]) -> Self {
        let errors = findings
            .iter()
            .filter(|finding| finding.severity == Severity::Error)
            .count();
        Self {
            errors,
            warnings: findings.len() - errors,
        }
    }
}

/// One semantic rule, for documentation and the editor's "explain this finding".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RuleInfo {
    /// Stable identifier, the same string a [`Finding`] carries.
    pub code: &'static str,
    pub severity: Severity,
    /// What the rule looks for and why it matters, in one or two sentences.
    pub summary: &'static str,
}

const fn rule(code: &'static str, severity: Severity, summary: &'static str) -> RuleInfo {
    RuleInfo {
        code,
        severity,
        summary,
    }
}

/// Every semantic rule. A finding takes its severity from this table, so the
/// catalog and the findings cannot disagree.
const RULES: &[RuleInfo] = &[
    rule(
        "project.entrypoint_missing",
        Severity::Error,
        "The project has agents, workflows or teams but no entrypoint, so nothing can start it.",
    ),
    rule(
        "entrypoint.target_cannot_run",
        Severity::Error,
        "An entrypoint starts a composition agent with nothing inside it or a workflow with no steps, so every run fails at the first step.",
    ),
    rule(
        "entrypoint.activation_missing",
        Severity::Warning,
        "An entrypoint has no activation, so nothing ever triggers it.",
    ),
    rule(
        "entrypoint.default_streaming_not_allowed",
        Severity::Error,
        "An entrypoint's default streaming mode is not in its own list of allowed modes, so a run with default settings is refused.",
    ),
    rule(
        "entrypoint.budget_missing",
        Severity::Warning,
        "An entrypoint sets neither a token limit nor a cost limit, so one run can spend without a ceiling.",
    ),
    rule(
        "agent.model_missing",
        Severity::Error,
        "An agent that calls a model has no model selected, so it cannot be built.",
    ),
    rule(
        "agent.instruction_empty",
        Severity::Warning,
        "An agent that calls a model has a blank instruction, so the model has no guidance about its job.",
    ),
    rule(
        "agent.name_empty",
        Severity::Warning,
        "An agent has no name, so it cannot be told apart in traces or chosen by name.",
    ),
    rule(
        "agent.name_duplicate",
        Severity::Warning,
        "Two or more agents share a name, which is confusing in traces and to an agent that hands work over by name.",
    ),
    rule(
        "agent.unreachable",
        Severity::Warning,
        "No entrypoint leads to this agent, so it never runs.",
    ),
    rule(
        "agent.single_member",
        Severity::Warning,
        "A sequential or parallel agent has only one member, so it adds a layer without changing what runs.",
    ),
    rule(
        "agent.member_duplicate",
        Severity::Warning,
        "A parallel agent lists the same member more than once, so that member runs several times at once on the same input.",
    ),
    rule(
        "agent.output_key_collision",
        Severity::Warning,
        "Members of a parallel agent that share state write their results to the same output key, so one result overwrites another.",
    ),
    rule(
        "agent.else_branch_missing",
        Severity::Warning,
        "A conditional agent has no branch for a false condition, so nothing runs and no answer is produced in that case.",
    ),
    rule(
        "agent.default_route_missing",
        Severity::Warning,
        "A routing agent has no default route, so a request that matches no route stops the run.",
    ),
    rule(
        "agent.route_label_ambiguous",
        Severity::Warning,
        "Two route labels on a routing agent differ only by capital letters or spaces, so the model's choice between them is unreliable.",
    ),
    rule(
        "agent.iteration_limit_zero",
        Severity::Error,
        "An agent is allowed zero model turns, so every run stops with a limit error before it answers.",
    ),
    rule(
        "agent.tool_policy_unknown_tool",
        Severity::Warning,
        "An agent's retry or confirmation settings name a tool the agent does not have, so the setting never applies.",
    ),
    rule(
        "agent.transfer_peer_unknown",
        Severity::Warning,
        "An agent's list of agents it may hand over to names an agent that is not in the project.",
    ),
    rule(
        "agent.delegate_description_empty",
        Severity::Warning,
        "An agent that another agent can delegate to has no description, so the delegating model cannot tell when to choose it.",
    ),
    rule(
        "agent.remote_endpoint_empty",
        Severity::Error,
        "A remote agent has no address, so it cannot be called.",
    ),
    rule(
        "workflow.unreachable",
        Severity::Warning,
        "No entrypoint leads to this workflow, so it never runs.",
    ),
    rule(
        "workflow.nodes_empty",
        Severity::Error,
        "A workflow has no steps, so it has no starting point and cannot be built.",
    ),
    rule(
        "workflow.recursion_limit_zero",
        Severity::Error,
        "A workflow's step limit is zero, so every run stops before its first step.",
    ),
    rule(
        "workflow.node_name_duplicate",
        Severity::Error,
        "Two steps in one workflow share a runtime name, so one would replace the other when the workflow is built.",
    ),
    rule(
        "workflow.cycle_without_exit",
        Severity::Error,
        "A workflow step sits in a loop that has no way out, so a run that reaches it only stops when it hits the step limit.",
    ),
    rule(
        "workflow.step_dead_end",
        Severity::Warning,
        "Nothing leaves this step: the workflow stops there without saying it ends.",
    ),
    rule(
        "workflow.router_default_missing",
        Severity::Warning,
        "A step routes on the text in a state field and has no route labelled default, so any text no route names stops the run with an error.",
    ),
    rule(
        "workflow.loop_exit_not_default",
        Severity::Warning,
        "A step's default route leads back into its own loop, so a reply no route names (as the build's scripted check gives) goes round until the step limit and the build is refused.",
    ),
    rule(
        "workflow.entry_input_unsupported",
        Severity::Warning,
        "An entrypoint runs a workflow whose first step cannot take what the entrypoint delivers.",
    ),
    rule(
        "workflow.http_url_missing",
        Severity::Error,
        "An HTTP step has no address to call.",
    ),
    rule(
        "workflow.http_private_address",
        Severity::Warning,
        "An HTTP step calls localhost or a private network address, which ADK-Rust refuses unless HttpActionPolicy::allow_private_networks is set.",
    ),
    rule(
        "team.unreachable",
        Severity::Warning,
        "No entrypoint leads to this team, so it never runs.",
    ),
    rule(
        "team.topology_member_missing",
        Severity::Error,
        "A team's structure names a member that is not in the team.",
    ),
    rule(
        "team.topology_empty",
        Severity::Error,
        "A team's structure lists no members or routes, so there is nothing for it to run.",
    ),
    rule(
        "team.route_label_duplicate",
        Severity::Warning,
        "Two routes of a team router share a label, so only one of them can ever be chosen.",
    ),
    rule(
        "team.member_unused",
        Severity::Warning,
        "A team member is not part of the team's structure or relationships, so it never takes part.",
    ),
    rule(
        "team.budget_zero",
        Severity::Error,
        "A team allows zero member runs or zero members at a time, so no member can ever run.",
    ),
    rule(
        "team.join_minimum_unreachable",
        Severity::Error,
        "A parallel team waits for more members to finish than it has, so it can never complete.",
    ),
    rule(
        "team.topology_unsupported",
        Severity::Error,
        "A team is not a supervisor, and only supervisor teams are built: a Sequential or Parallel agent, or a workflow, does what the others would.",
    ),
    rule(
        "team.coordinator_not_model",
        Severity::Error,
        "A team's coordinator is not a model agent, so it cannot call or hand over to its members.",
    ),
    rule(
        "team.member_kind_unsupported",
        Severity::Error,
        "A team member is not one of the project's agents; workflows and teams cannot be members yet.",
    ),
    rule(
        "team.member_not_reached",
        Severity::Error,
        "No relationship from the coordinator leads to a team member, so the team cannot be built.",
    ),
    rule(
        "team.relationship_cycle",
        Severity::Error,
        "A team's relationships lead back to a member they started from, so the team cannot be built.",
    ),
    rule(
        "tool.unused",
        Severity::Warning,
        "No agent, toolset or workflow uses this tool.",
    ),
    rule(
        "tool.description_empty",
        Severity::Warning,
        "A tool has no description, so the model cannot tell when to call it.",
    ),
    rule(
        "agent.approval_without_tools",
        Severity::Warning,
        "The agent asks before using tools but has none to use.",
    ),
    rule(
        "toolset.unused",
        Severity::Warning,
        "No agent uses this toolset.",
    ),
    rule(
        "toolset.empty",
        Severity::Warning,
        "A toolset contains no tools, so attaching it gives an agent nothing.",
    ),
    rule(
        "toolset.builtin_unknown",
        Severity::Error,
        "A built-in toolset names an adapter this version of ADK-Rust does not provide.",
    ),
    rule(
        "agent.draws_without_model_loop",
        Severity::Error,
        "A realtime agent is given the drawing tools. Forms and cards are drawn by model agents (llm or code_act).",
    ),
    rule(
        "agent.draws_twice",
        Severity::Error,
        "An agent is given two drawing toolsets (forms, and charts and metrics). They share tool names; the charts one includes forms and cards.",
    ),
    rule(
        "agent.sampling_unsupported",
        Severity::Error,
        "An agent sets temperature, top_p or top_k for a Claude model that chooses its own sampling and refuses them (the Claude 5 family, Opus 4.7 and 4.8).",
    ),
    rule(
        "agent.web_search_provider_unsupported",
        Severity::Error,
        "An agent is given web search, but its model provider has no built-in web search. Anthropic, Gemini and OpenAI do.",
    ),
    rule(
        "entrypoint.drawn_form_single_turn",
        Severity::Warning,
        "An agent that draws forms is reached from a single-turn entrypoint, where a sent form has no next turn to come back to.",
    ),
    rule(
        "toolset.mcp_command_empty",
        Severity::Error,
        "An MCP toolset has no command to start its server.",
    ),
    rule(
        "toolset.mcp_command_has_arguments",
        Severity::Error,
        "An MCP server's command holds its arguments too. The command is started as one program name, so it would not be found.",
    ),
    rule(
        "toolset.mcp_secret_in_arguments",
        Severity::Warning,
        "An MCP server argument looks like a secret. Secrets belong in a credential slot, not in the project file.",
    ),
    rule(
        "toolset.mcp_url_empty",
        Severity::Error,
        "A remote tool server has no address to connect to.",
    ),
    rule(
        "toolset.mcp_url_invalid",
        Severity::Error,
        "A remote tool server's address is not an http or https URL.",
    ),
    rule(
        "toolset.mcp_url_has_credentials",
        Severity::Error,
        "A remote tool server's address carries a secret, which the shared project file would expose.",
    ),
    rule(
        "toolset.mcp_url_insecure",
        Severity::Warning,
        "A remote tool server on another machine is reached over plain http, so its credentials travel unencrypted.",
    ),
    rule(
        "toolset.mcp_header_invalid",
        Severity::Error,
        "A remote tool server has a header with no name or a name HTTP does not allow.",
    ),
    rule(
        "toolset.mcp_secret_in_header_prefix",
        Severity::Warning,
        "A remote tool server's header prefix looks like a secret; the secret belongs in its credential.",
    ),
    rule(
        "agent.tool_confirmation_name_empty",
        Severity::Error,
        "An agent asks before named tools of a server, and one name is blank, so it matches no tool.",
    ),
    rule(
        "toolset.key_duplicate",
        Severity::Error,
        "Two toolsets share a key, so their runtime bindings cannot be told apart.",
    ),
    rule(
        "guardrail.unused",
        Severity::Warning,
        "No agent or team applies this guardrail, so it protects nothing.",
    ),
    rule(
        "skill.unused",
        Severity::Warning,
        "No agent uses this skill.",
    ),
    rule(
        "requirement.credential_undeclared",
        Severity::Error,
        "Something in the project needs a credential that the project does not declare, so it cannot be supplied when the project runs.",
    ),
    rule(
        "requirement.credential_unused",
        Severity::Warning,
        "The project declares a credential that nothing uses, so people are asked for a secret that is not needed.",
    ),
    rule(
        "requirement.service_undeclared",
        Severity::Error,
        "Something in the project needs a service that the project does not declare, so it cannot be supplied when the project runs.",
    ),
    rule(
        "requirement.service_unused",
        Severity::Warning,
        "The project declares a service that nothing uses.",
    ),
    rule(
        "evaluation.suite_missing",
        Severity::Warning,
        "The project has no evaluation suite, so nothing shows that it works.",
    ),
    rule(
        "evaluation.entrypoint_uncovered",
        Severity::Warning,
        "The project has evaluation suites, but none of them tests this entrypoint.",
    ),
    rule(
        "evaluation.case_checks_nothing",
        Severity::Warning,
        "An evaluation case has no expectations, so it passes whatever the project answers.",
    ),
    rule(
        "evaluation.text_expectation_conflict",
        Severity::Error,
        "An evaluation case requires and forbids the same text, so it can never pass.",
    ),
    rule(
        "evaluation.required_tool_unreachable",
        Severity::Warning,
        "An evaluation case requires a tool that no agent behind the tested entrypoint has, so the case cannot pass.",
    ),
];

/// Every semantic rule [`check_bundle`] applies on top of structural validation.
pub fn rule_catalog() -> Vec<RuleInfo> {
    RULES.to_vec()
}

/// Every finding for the bundle, errors first, then by path.
pub fn check_bundle(bundle: &StudioProjectBundle) -> Vec<Finding> {
    let structural = validate_bundle(bundle);
    // A document over the size limits is reported with only its limit findings;
    // the semantic rules scale with document size and are skipped as well.
    let over_limit = structural.iter().any(|finding| {
        finding.code == "document.component_limit_exceeded"
            || finding.code == "workflow.graph_limit_exceeded"
    });
    let mut findings: Vec<Finding> = structural
        .into_iter()
        .map(|finding| Finding {
            code: finding.code,
            severity: match finding.severity {
                ValidationSeverity::Error => Severity::Error,
                _ => Severity::Warning,
            },
            path: finding.path,
            message: finding.message,
        })
        .collect();
    if !over_limit {
        findings.extend(semantic_findings(&bundle.project));
    }
    findings.sort_by(|left, right| {
        (left.severity, &left.path, &left.code).cmp(&(right.severity, &right.path, &right.code))
    });
    findings
}

/// Collects semantic findings, taking each severity from [`RULES`].
#[derive(Default)]
struct Report {
    findings: Vec<Finding>,
}

impl Report {
    fn add(&mut self, code: &'static str, path: impl Into<String>, message: impl Into<String>) {
        let cataloged = RULES.iter().find(|rule| rule.code == code);
        debug_assert!(cataloged.is_some(), "rule `{code}` is not in the catalog");
        self.findings.push(Finding {
            code: code.into(),
            severity: cataloged.map_or(Severity::Warning, |rule| rule.severity),
            path: path.into(),
            message: message.into(),
        });
    }
}

fn semantic_findings(document: &StudioProjectDocument) -> Vec<Finding> {
    let mut report = Report::default();
    let graph = ReferenceGraph::new(document);
    check_entrypoints(document, &mut report);
    check_agents(document, &mut report);
    check_workflows(document, &mut report);
    check_teams(document, &mut report);
    check_tools(document, &mut report);
    check_drawing(document, &mut report);
    check_web_search(document, &mut report);
    check_sampling(document, &mut report);
    check_reachability(document, &graph, &mut report);
    check_requirements(document, &mut report);
    check_evaluation(document, &graph, &mut report);
    report.findings
}

/// Agents given the drawing tools: only model loops can draw, and a drawn
/// form is sent back in a later turn, which a single-turn entrypoint lacks.
fn check_drawing(document: &StudioProjectDocument, report: &mut Report) {
    let drawing = |toolset_id: &Uuid| {
        document.toolsets.get(toolset_id).and_then(|toolset| match &toolset.spec {
            ToolsetSpec::Builtin { adapter, .. } if adk_studio_core::DRAWING_ADAPTERS.contains(&adapter.as_str()) => {
                Some(adapter.as_str())
            }
            _ => None,
        })
    };
    let draws = |toolset_id: &Uuid| drawing(toolset_id).is_some();
    let mut any_draws = false;
    for agent in document.agents.values() {
        let (_, toolsets) = attached_tools(&agent.spec);
        let Some(index) = toolsets.iter().position(|reference| draws(&reference.toolset_id)) else {
            continue;
        };
        any_draws = true;
        // Both give the same tool names: the agent has one set of render tools.
        let kinds: BTreeSet<&str> = toolsets.iter().filter_map(|reference| drawing(&reference.toolset_id)).collect();
        if kinds.len() > 1 {
            report.add(
                "agent.draws_twice",
                format!("agents.{}.spec.config.toolsets", agent.id),
                format!(
                    "{} is given both the forms drawing tools and the charts drawing tools. Charts and metrics include forms and cards: keep only that one.",
                    named("agent", &agent.name)
                ),
            );
        }
        if matches!(agent.spec, AgentSpec::Realtime(_)) {
            report.add(
                "agent.draws_without_model_loop",
                format!("agents.{}.spec.config.toolsets.{index}", agent.id),
                format!(
                    "{} is a realtime agent, which speaks rather than draws. Give the drawing tools to an llm or code_act agent instead.",
                    named("agent", &agent.name)
                ),
            );
        }
    }
    if !any_draws {
        return;
    }
    for (id, entrypoint) in &document.entrypoints {
        let single_turn = entrypoint.activations.iter().any(|activation| {
            matches!(
                activation.kind,
                adk_studio_core::ActivationKind::Manual { mode: adk_studio_core::ManualMode::SingleTurn }
            )
        });
        if single_turn {
            report.add(
                "entrypoint.drawn_form_single_turn",
                format!("entrypoints.{id}.activations"),
                format!(
                    "{} answers in a single turn, but an agent in this project draws forms. A sent form comes back in the next turn, so make the entrypoint a conversation.",
                    named("entrypoint", &entrypoint.name)
                ),
            );
        }
    }
}

/// Agents given web search: it is the model provider's own search, so the
/// agent must call a model whose provider has one.
fn check_web_search(document: &StudioProjectDocument, report: &mut Report) {
    let searches = |toolset_id: &Uuid| {
        document.toolsets.get(toolset_id).is_some_and(|toolset| {
            matches!(&toolset.spec, ToolsetSpec::Builtin { adapter, .. } if adapter.as_str() == adk_studio_core::WEB_SEARCH_ADAPTER)
        })
    };
    for agent in document.agents.values() {
        let (_, toolsets) = attached_tools(&agent.spec);
        let Some(index) = toolsets.iter().position(|reference| searches(&reference.toolset_id)) else {
            continue;
        };
        let provider = match model_core(&agent.spec) {
            Some(core) => core.model.provider.as_str().to_string(),
            None => "realtime".to_string(),
        };
        if !adk_studio_core::WEB_SEARCH_PROVIDERS.contains(&provider.as_str()) {
            report.add(
                "agent.web_search_provider_unsupported",
                format!("agents.{}.spec.config.toolsets.{index}", agent.id),
                format!(
                    "{} searches the web, but `{provider}` has no built-in web search. Use an Anthropic, Gemini or OpenAI model, or give it a search tool server instead.",
                    named("agent", &agent.name)
                ),
            );
        }
    }
}

/// Claude models that choose their own sampling and refuse a temperature,
/// top_p or top_k: the call fails before the model sees it. The same list as
/// adk-model's Anthropic client.
pub fn rejects_sampling(provider: &str, model: &str) -> bool {
    let model = model.trim().trim_start_matches("anthropic/");
    provider == "anthropic"
        && [
            "claude-fable-5",
            "claude-mythos-5",
            "claude-mythos-preview",
            "claude-opus-5",
            "claude-opus-4-8",
            "claude-opus-4-7",
            "claude-sonnet-5",
            "claude-haiku-5",
        ]
        .iter()
        .any(|prefix| model.starts_with(prefix))
}

fn check_sampling(document: &StudioProjectDocument, report: &mut Report) {
    for agent in document.agents.values() {
        let Some(core) = model_core(&agent.spec) else {
            continue;
        };
        if !rejects_sampling(core.model.provider.as_str(), &core.model.model) {
            continue;
        }
        let generation = &core.generation;
        let set: Vec<&str> = [
            ("temperature", generation.temperature.is_some()),
            ("top_p", generation.top_p.is_some()),
            ("top_k", generation.top_k.is_some()),
        ]
        .into_iter()
        .filter_map(|(name, set)| set.then_some(name))
        .collect();
        let Some(first) = set.first() else {
            continue;
        };
        report.add(
            "agent.sampling_unsupported",
            format!("agents.{}.spec.config.core.generation.{first}", agent.id),
            format!(
                "{} sets {} for {}, which chooses its own sampling and refuses the call. Clear {}.",
                named("agent", &agent.name),
                set.join(" and "),
                core.model.model,
                if set.len() == 1 { "it" } else { "them" }
            ),
        );
    }
}

/// "The agent "Writer"" or, for a blank name, "This agent".
fn named(kind: &str, name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        format!("This {kind}")
    } else {
        format!("The {kind} \"{name}\"")
    }
}

fn model_core(spec: &AgentSpec) -> Option<&ModelAgentCore> {
    match spec {
        AgentSpec::Llm(spec) => Some(&spec.core),
        AgentSpec::CodeAct(spec) => Some(&spec.core),
        _ => None,
    }
}

/// The model name and instruction of an agent that calls a model itself.
fn model_and_instruction(spec: &AgentSpec) -> Option<(&str, &InstructionBinding)> {
    match spec {
        AgentSpec::Llm(spec) => Some((&spec.core.model.model, &spec.core.prompt.instruction)),
        AgentSpec::CodeAct(spec) => Some((&spec.core.model.model, &spec.core.prompt.instruction)),
        AgentSpec::Realtime(spec) => Some((&spec.model.model, &spec.prompt.instruction)),
        AgentSpec::LlmConditional(spec) => Some((&spec.model.model, &spec.instruction)),
        _ => None,
    }
}

fn attached_tools(spec: &AgentSpec) -> (&[ToolRef], &[ToolsetRef]) {
    match spec {
        AgentSpec::Llm(spec) => (&spec.core.tools, &spec.core.toolsets),
        AgentSpec::CodeAct(spec) => (&spec.core.tools, &spec.core.toolsets),
        AgentSpec::Realtime(spec) => (&spec.tools, &spec.toolsets),
        _ => (&[], &[]),
    }
}

fn is_local_tool(reference: &ToolRef) -> bool {
    match &reference.source {
        None => true,
        Some(ComponentSourceRef::Local { component_id }) => *component_id == reference.tool_id,
        Some(ComponentSourceRef::Package { .. }) => false,
    }
}

/// Project tools an agent can call: attached directly or through a fixed toolset.
fn agent_tool_ids(document: &StudioProjectDocument, agent: &AgentDefinition) -> BTreeSet<Uuid> {
    let (tools, toolsets) = attached_tools(&agent.spec);
    let mut ids: BTreeSet<Uuid> = tools
        .iter()
        .filter(|reference| is_local_tool(reference))
        .map(|reference| reference.tool_id)
        .collect();
    for reference in toolsets {
        if let Some(ToolsetSpec::Static { tools }) = document
            .toolsets
            .get(&reference.toolset_id)
            .map(|toolset| &toolset.spec)
        {
            ids.extend(
                tools
                    .iter()
                    .filter(|reference| is_local_tool(reference))
                    .map(|reference| reference.tool_id),
            );
        }
    }
    ids
}

fn agent_children(agent: &AgentDefinition) -> Vec<&RunnableRef> {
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

/// Which components each component refers to. Component ids are unique across
/// kinds (structural validation reports any clash), so one id space is enough.
struct ReferenceGraph {
    outgoing: BTreeMap<Uuid, Vec<Uuid>>,
}

impl ReferenceGraph {
    fn new(document: &StudioProjectDocument) -> Self {
        let mut outgoing = BTreeMap::<Uuid, Vec<Uuid>>::new();
        for (id, agent) in &document.agents {
            let targets = outgoing.entry(*id).or_default();
            targets.extend(
                agent_children(agent)
                    .into_iter()
                    .filter_map(RunnableRef::local_id),
            );
            let (tools, toolsets) = attached_tools(&agent.spec);
            targets.extend(
                tools
                    .iter()
                    .filter(|reference| is_local_tool(reference))
                    .map(|reference| reference.tool_id),
            );
            targets.extend(toolsets.iter().map(|reference| reference.toolset_id));
            if let Some(core) = model_core(&agent.spec) {
                targets.extend(core.transfer_policy.allowed_peers.iter().copied());
            }
        }
        for (id, workflow) in &document.workflows {
            let targets = outgoing.entry(*id).or_default();
            let WorkflowSpec::Declarative(graph) = &workflow.spec else {
                continue;
            };
            for node in graph.nodes.values() {
                match &node.spec {
                    WorkflowNodeSpec::Agent(spec) => targets.extend(spec.agent.local_id()),
                    WorkflowNodeSpec::Team(spec) => targets.extend(spec.team.local_id()),
                    WorkflowNodeSpec::Subgraph(spec) => targets.extend(spec.workflow.local_id()),
                    WorkflowNodeSpec::Function(spec) => {
                        targets.extend(spec.allowed_children.iter().copied());
                    }
                    WorkflowNodeSpec::Action(_) | WorkflowNodeSpec::Passthrough => {}
                }
            }
            for edge in &graph.edges {
                if let WorkflowEdge::Conditional {
                    router: RouterSpec::ToolCallPresence { tool_id },
                    ..
                } = edge
                {
                    targets.push(*tool_id);
                }
            }
        }
        for (id, team) in &document.teams {
            outgoing.entry(*id).or_default().extend(
                team.members
                    .values()
                    .filter_map(|member| member.runnable.local_id()),
            );
        }
        for (id, tool) in &document.tools {
            let target = match &tool.spec {
                ToolSpec::AgentTool { runnable } => runnable.local_id(),
                ToolSpec::WorkflowTool { workflow, .. } => workflow.local_id(),
                ToolSpec::Builtin { .. } | ToolSpec::Extension { .. } => None,
            };
            outgoing.entry(*id).or_default().extend(target);
        }
        for (id, toolset) in &document.toolsets {
            if let ToolsetSpec::Static { tools } = &toolset.spec {
                outgoing.entry(*id).or_default().extend(
                    tools
                        .iter()
                        .filter(|reference| is_local_tool(reference))
                        .map(|reference| reference.tool_id),
                );
            }
        }
        Self { outgoing }
    }

    /// Everything reachable from the roots, the roots included.
    fn reachable(&self, roots: impl IntoIterator<Item = Uuid>) -> BTreeSet<Uuid> {
        let mut seen = BTreeSet::new();
        let mut queue: Vec<Uuid> = roots.into_iter().collect();
        while let Some(id) = queue.pop() {
            if seen.insert(id) {
                queue.extend(self.outgoing.get(&id).into_iter().flatten().copied());
            }
        }
        seen
    }
}

fn check_entrypoints(document: &StudioProjectDocument, report: &mut Report) {
    let has_runnables =
        !(document.agents.is_empty() && document.workflows.is_empty() && document.teams.is_empty());
    if document.entrypoints.is_empty() && has_runnables {
        report.add(
            "project.entrypoint_missing",
            "entrypoints",
            "Nothing can start this project. Add an entrypoint that points at the agent, workflow or team that should receive requests.",
        );
    }
    for (id, entrypoint) in &document.entrypoints {
        let path = format!("entrypoints.{id}");
        let subject = named("entrypoint", &entrypoint.name);
        if entrypoint.activations.is_empty() {
            report.add(
                "entrypoint.activation_missing",
                format!("{path}.activations"),
                format!(
                    "{subject} has no activation, so nothing ever triggers it. Add one, such as manual, API or schedule."
                ),
            );
        }
        if !entrypoint
            .invocation
            .allowed_streaming
            .contains(&entrypoint.invocation.default_streaming)
        {
            report.add(
                "entrypoint.default_streaming_not_allowed",
                format!("{path}.invocation.default_streaming"),
                format!(
                    "{subject} uses a default streaming mode that is not in its list of allowed modes. Add the default mode to the allowed list or choose an allowed mode as the default."
                ),
            );
        }
        if entrypoint.invocation.max_tokens.is_none()
            && entrypoint.invocation.max_cost_micros.is_none()
        {
            report.add(
                "entrypoint.budget_missing",
                format!("{path}.invocation"),
                format!(
                    "{subject} has no token limit and no cost limit, so a single run can spend without a ceiling. Set one of them."
                ),
            );
        }
        let Some(target) = entrypoint.runnable.local_id() else {
            continue;
        };
        let empty_target = match &entrypoint.runnable {
            RunnableRef::Agent(_) => document.agents.get(&target).and_then(|agent| {
                let empty = match &agent.spec {
                    AgentSpec::Sequential(spec) => spec.members.is_empty(),
                    AgentSpec::Parallel(spec) => spec.members.is_empty(),
                    AgentSpec::Loop(spec) => spec.members.is_empty(),
                    AgentSpec::LlmConditional(spec) => {
                        spec.routes.is_empty() && spec.default_route.is_none()
                    }
                    _ => false,
                };
                empty.then(|| {
                    format!(
                        "{} has nothing inside it",
                        lower_first(&named("agent", &agent.name))
                    )
                })
            }),
            RunnableRef::Workflow(_) => document.workflows.get(&target).and_then(|workflow| {
                matches!(&workflow.spec, WorkflowSpec::Declarative(graph) if graph.nodes.is_empty())
                    .then(|| {
                        format!(
                            "{} has no steps",
                            lower_first(&named("workflow", &workflow.name))
                        )
                    })
            }),
            RunnableRef::Team(_) => None,
        };
        if let Some(reason) = empty_target {
            report.add(
                "entrypoint.target_cannot_run",
                format!("{path}.runnable"),
                format!(
                    "{subject} cannot run because {reason}. Fill it in or point the entrypoint at something that can run."
                ),
            );
        }
    }
}

fn check_agents(document: &StudioProjectDocument, report: &mut Report) {
    let mut names = BTreeMap::<&str, Vec<Uuid>>::new();
    let mut delegates = BTreeSet::<Uuid>::new();
    for (id, agent) in &document.agents {
        if !agent.name.trim().is_empty() {
            names.entry(agent.name.trim()).or_default().push(*id);
        }
        if let AgentSpec::Llm(_) | AgentSpec::CodeAct(_) | AgentSpec::Realtime(_) = &agent.spec {
            delegates.extend(
                agent_children(agent)
                    .into_iter()
                    .filter(|reference| matches!(reference, RunnableRef::Agent(_)))
                    .filter_map(RunnableRef::local_id),
            );
        }
    }
    for (name, ids) in &names {
        if ids.len() < 2 {
            continue;
        }
        for id in ids {
            report.add(
                "agent.name_duplicate",
                format!("agents.{id}.name"),
                format!(
                    "{} agents are named \"{name}\". Give each one its own name so traces are clear and an agent that hands work over by name picks the right one.",
                    ids.len()
                ),
            );
        }
    }

    for (id, agent) in &document.agents {
        let path = format!("agents.{id}");
        let subject = named("agent", &agent.name);
        if agent.name.trim().is_empty() {
            report.add(
                "agent.name_empty",
                format!("{path}.name"),
                "This agent has no name. Give it one so it can be told apart in traces and chosen by other agents.",
            );
        }
        if let Some((model, instruction)) = model_and_instruction(&agent.spec) {
            if model.trim().is_empty() {
                report.add(
                    "agent.model_missing",
                    format!("{path}.spec.model"),
                    format!("{subject} has no model selected. Choose a model so it can run."),
                );
            }
            let blank = match instruction {
                InstructionBinding::Static(text) | InstructionBinding::Template(text) => {
                    text.trim().is_empty()
                }
                InstructionBinding::Extension(_) => false,
            };
            if blank {
                report.add(
                    "agent.instruction_empty",
                    format!("{path}.spec.instruction"),
                    format!(
                        "{subject} has a blank instruction, so the model has no guidance about its job. Write what it should do."
                    ),
                );
            }
        }
        if delegates.contains(id) && agent.description.trim().is_empty() {
            report.add(
                "agent.delegate_description_empty",
                format!("{path}.description"),
                format!(
                    "{subject} can be delegated to but has no description, so the delegating model cannot tell when to choose it. Describe what it is for."
                ),
            );
        }
        if let Some(core) = model_core(&agent.spec) {
            check_model_core(document, agent, core, &path, &subject, report);
        }
        match &agent.spec {
            AgentSpec::Sequential(spec) if spec.members.len() == 1 => report.add(
                "agent.single_member",
                format!("{path}.spec.members"),
                format!(
                    "{subject} runs steps in order but has only one member. Add another member or use that member directly."
                ),
            ),
            AgentSpec::Parallel(spec) => {
                if spec.members.len() == 1 {
                    report.add(
                        "agent.single_member",
                        format!("{path}.spec.members"),
                        format!(
                            "{subject} runs members side by side but has only one. Add another member or use that member directly."
                        ),
                    );
                }
                let distinct: BTreeSet<String> =
                    spec.members.iter().map(|member| format!("{member:?}")).collect();
                if distinct.len() < spec.members.len() {
                    report.add(
                        "agent.member_duplicate",
                        format!("{path}.spec.members"),
                        format!(
                            "{subject} lists the same member more than once, so that member runs several times at once on the same input. Remove the repeats."
                        ),
                    );
                }
                if spec.shared_state != SharedStatePolicy::Isolated {
                    let mut writers = BTreeMap::<&str, BTreeSet<Uuid>>::new();
                    for member in &spec.members {
                        let RunnableRef::Agent(_) = member else {
                            continue;
                        };
                        let Some(member_id) = member.local_id() else {
                            continue;
                        };
                        let key = document
                            .agents
                            .get(&member_id)
                            .and_then(|member| member.interface.output_key.as_deref())
                            .filter(|key| !key.trim().is_empty());
                        if let Some(key) = key {
                            writers.entry(key).or_default().insert(member_id);
                        }
                    }
                    for (key, members) in writers {
                        if members.len() > 1 {
                            report.add(
                                "agent.output_key_collision",
                                format!("{path}.spec.members"),
                                format!(
                                    "{} members of {} save their result under \"{key}\", so one overwrites another. Give each member its own output key.",
                                    members.len(),
                                    lower_first(&subject)
                                ),
                            );
                        }
                    }
                }
            }
            AgentSpec::Conditional(spec) if spec.if_false.is_none() => report.add(
                "agent.else_branch_missing",
                format!("{path}.spec.if_false"),
                format!(
                    "{subject} has nothing to run when its condition is false, so it produces no answer in that case. Add a branch for the false case."
                ),
            ),
            AgentSpec::LlmConditional(spec) => {
                if !spec.routes.is_empty() && spec.default_route.is_none() {
                    report.add(
                        "agent.default_route_missing",
                        format!("{path}.spec.default_route"),
                        format!(
                            "{subject} has no default route, so a request that matches none of its routes stops the run. Choose a default route."
                        ),
                    );
                }
                let mut normalized = BTreeMap::<String, Vec<&String>>::new();
                for label in spec.routes.keys() {
                    if !label.trim().is_empty() {
                        normalized
                            .entry(label.trim().to_lowercase())
                            .or_default()
                            .push(label);
                    }
                }
                for labels in normalized.values().filter(|labels| labels.len() > 1) {
                    for label in labels {
                        report.add(
                            "agent.route_label_ambiguous",
                            format!("{path}.spec.routes.{label}"),
                            format!(
                                "{subject} has route labels that differ only by capital letters or spaces ({}), so the model's choice between them is unreliable. Rename them so each is clearly different.",
                                labels
                                    .iter()
                                    .map(|label| format!("\"{label}\""))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ),
                        );
                    }
                }
            }
            AgentSpec::Remote(spec) if spec.endpoint.url.trim().is_empty() => report.add(
                "agent.remote_endpoint_empty",
                format!("{path}.spec.endpoint.url"),
                format!("{subject} is a remote agent with no address. Enter the URL it is served at."),
            ),
            _ => {}
        }
    }
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn check_model_core(
    document: &StudioProjectDocument,
    agent: &AgentDefinition,
    core: &ModelAgentCore,
    path: &str,
    subject: &str,
    report: &mut Report,
) {
    if core.limits.max_iterations == 0 {
        report.add(
            "agent.iteration_limit_zero",
            format!("{path}.spec.limits.max_iterations"),
            format!(
                "{subject} is allowed zero model turns, so every run stops with a limit error before it answers. Set the limit to at least 1."
            ),
        );
    }
    let attached = agent_tool_ids(document, agent);
    let mut configured: BTreeSet<Uuid> = core
        .tool_reliability
        .per_tool_retry
        .keys()
        .copied()
        .collect();
    if let ConfirmationPolicy::Selected(tools) = &core.tool_reliability.confirmation {
        configured.extend(tools.iter().copied());
    }
    let (own_tools, own_toolsets) = attached_tools(&agent.spec);
    if core.tool_reliability.confirmation != ConfirmationPolicy::Never
        && own_tools.is_empty()
        && own_toolsets.is_empty()
    {
        report.add(
            "agent.approval_without_tools",
            format!("{path}.spec.tool_reliability.confirmation"),
            format!(
                "{subject} is set to ask before using tools, but it has no tools, so it will never ask. Give it a tool server or turn the setting off."
            ),
        );
    }
    let unknown = configured.difference(&attached).count();
    if unknown > 0 {
        report.add(
            "agent.tool_policy_unknown_tool",
            format!("{path}.spec.tool_reliability"),
            format!(
                "{subject} has retry or confirmation settings for {unknown} {} it does not have, so those settings never apply. Attach the {} or remove the settings.",
                if unknown == 1 { "tool" } else { "tools" },
                if unknown == 1 { "tool" } else { "tools" },
            ),
        );
    }
    let missing_peers = core
        .transfer_policy
        .allowed_peers
        .iter()
        .filter(|peer| !document.agents.contains_key(peer))
        .count();
    if missing_peers > 0 {
        report.add(
            "agent.transfer_peer_unknown",
            format!("{path}.spec.transfer_policy.allowed_peers"),
            format!(
                "{subject} may hand over to {missing_peers} {} not in this project. Remove the stale entries or add the missing agents.",
                if missing_peers == 1 { "agent that is" } else { "agents that are" },
            ),
        );
    }
}

fn check_workflows(document: &StudioProjectDocument, report: &mut Report) {
    for (id, workflow) in &document.workflows {
        let path = format!("workflows.{id}");
        let subject = named("workflow", &workflow.name);
        let WorkflowSpec::Declarative(graph) = &workflow.spec else {
            continue;
        };
        if graph.nodes.is_empty() {
            report.add(
                "workflow.nodes_empty",
                format!("{path}.spec.nodes"),
                format!(
                    "{subject} has no steps, so it has nowhere to start. Add at least one step."
                ),
            );
        }
        if graph.execution.recursion_limit == 0 {
            report.add(
                "workflow.recursion_limit_zero",
                format!("{path}.spec.execution.recursion_limit"),
                format!(
                    "{subject} has a step limit of zero, so every run stops before its first step. Set the limit to at least 1."
                ),
            );
        }
        let mut runtime_names = BTreeMap::<&StableKey, Vec<Uuid>>::new();
        for (node_id, node) in &graph.nodes {
            runtime_names
                .entry(&node.runtime_name)
                .or_default()
                .push(*node_id);
        }
        for (runtime_name, nodes) in runtime_names {
            if nodes.len() < 2 {
                continue;
            }
            for node_id in nodes {
                report.add(
                    "workflow.node_name_duplicate",
                    format!("{path}.spec.nodes.{node_id}.runtime_name"),
                    format!(
                        "More than one step in {} uses the runtime name \"{runtime_name}\", so one would replace the other. Give each step its own runtime name.",
                        lower_first(&subject)
                    ),
                );
            }
        }
        check_workflow_paths(document, *id, &path, graph, report);
        for node_id in nodes_without_exit(graph) {
            let step = graph
                .nodes
                .get(&node_id)
                .map(|node| named("step", &node.name))
                .unwrap_or_else(|| "This step".into());
            report.add(
                "workflow.cycle_without_exit",
                format!("{path}.spec.nodes.{node_id}"),
                format!(
                    "{step} is in a loop with no way out, so a run that reaches it only stops when it hits the step limit. Add a route from the loop to the end of the workflow."
                ),
            );
        }
        for (node_id, node) in &graph.nodes {
            let WorkflowNodeSpec::Action(action) = &node.spec else {
                continue;
            };
            let ActionSpec::Http(config) = action.as_ref() else {
                continue;
            };
            let url_path = format!("{path}.spec.nodes.{node_id}.spec.values.url");
            let step = named("step", &node.name);
            let url = config
                .values
                .get("url")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|url| !url.is_empty());
            let Some(url) = url else {
                let mapped = config
                    .input_mapping
                    .iter()
                    .any(|(field, source)| field == "url" || source == "url");
                if !mapped {
                    report.add(
                        "workflow.http_url_missing",
                        url_path,
                        format!("{step} makes an HTTP request but has no URL. Enter the address it should call."),
                    );
                }
                continue;
            };
            if let Some(host) = url_host(url).filter(|host| is_non_public_host(host)) {
                report.add(
                    "workflow.http_private_address",
                    url_path,
                    format!(
                        "{step} calls \"{host}\", a local or private network address. ADK-Rust refuses such addresses unless the runtime sets HttpActionPolicy::allow_private_networks, so use a public address or make sure that setting is on where this runs."
                    ),
                );
            }
        }
    }
}

/// Where a run can go: steps nothing leaves, text routes without a default,
/// and a first step that cannot take what an entrypoint hands it. A workflow
/// with no start, or a step the start never reaches, is reported by
/// structural validation (`workflow.entry_missing`, `workflow.node_unreachable`).
fn check_workflow_paths(
    document: &StudioProjectDocument,
    workflow_id: Uuid,
    path: &str,
    graph: &adk_studio_core::DeclarativeGraphSpec,
    report: &mut Report,
) {
    let step_name = |id: &Uuid| {
        graph
            .nodes
            .get(id)
            .map(|node| named("step", &node.name))
            .unwrap_or_else(|| "This step".into())
    };
    let action = |id: &Uuid| match graph.nodes.get(id).map(|node| &node.spec) {
        Some(WorkflowNodeSpec::Action(action)) => Some(action.as_ref()),
        _ => None,
    };
    let mut entries = Vec::new();
    let mut leaves = BTreeSet::new();
    for edge in &graph.edges {
        match edge {
            WorkflowEdge::Entry { targets } => entries.extend(targets.iter().copied()),
            WorkflowEdge::Direct { source, .. } | WorkflowEdge::Conditional { source, .. } => {
                leaves.insert(*source);
            }
        }
    }
    // A switch step declares its own branches, so something always leaves it.
    leaves.extend(
        graph
            .nodes
            .keys()
            .filter(|id| matches!(action(id), Some(ActionSpec::Switch(_)))),
    );
    for id in graph.nodes.keys().filter(|id| !leaves.contains(id)) {
        report.add(
            "workflow.step_dead_end",
            format!("{path}.spec.nodes.{id}"),
            format!(
                "Nothing leaves {}, so the workflow stops there. Connect it to the next step, or to the end if that is where the workflow finishes.",
                lower_first(&step_name(id))
            ),
        );
    }
    for edge in &graph.edges {
        let WorkflowEdge::Conditional {
            source,
            router,
            routes,
        } = edge
        else {
            continue;
        };
        // Boolean, iteration and error routers must name both of their
        // outcomes exactly, which structural validation checks.
        let RouterSpec::StateField { field } = router else {
            continue;
        };
        if let Some(WorkflowTarget::Node(back)) = routes.get("default") {
            // Any unexpected reply goes round again. The build's provider-free
            // check gives a scripted reply no route names, so its run loops to
            // the step limit and the build is refused.
            if reaches(graph, *back, *source) {
                let exits: Vec<String> = routes
                    .iter()
                    .filter(|(label, target)| *label != "default" && !matches!(target, WorkflowTarget::Node(node) if reaches(graph, *node, *source)))
                    .map(|(label, _)| format!("\"{label}\""))
                    .collect();
                report.add(
                    "workflow.loop_exit_not_default",
                    format!("{path}.spec.nodes.{source}"),
                    format!(
                        "Any reply in \"{field}\" other than {} sends the run back to {} again, so the build's scripted check, whose reply names no route, loops until the step limit and the build is refused. Make the way out the route labelled \"default\" and label the way back.",
                        if exits.is_empty() { "the ones it names".to_string() } else { exits.join(" or ") },
                        lower_first(&step_name(back))
                    ),
                );
            }
            continue;
        }
        if routes.contains_key("default") {
            continue;
        }
        report.add(
            "workflow.router_default_missing",
            format!("{path}.spec.nodes.{source}"),
            format!(
                "{} routes on the text in \"{field}\", and any text no route names stops the run with an error. Add a route labelled \"default\" for everything else.",
                step_name(source)
            ),
        );
    }
    // What an entrypoint hands the workflow's first step.
    let runs_this = RunnableRef::Workflow(ComponentSourceRef::Local {
        component_id: workflow_id,
    });
    for entrypoint in document.entrypoints.values() {
        if entrypoint.runnable != runs_this {
            continue;
        }
        let manual = entrypoint
            .activations
            .iter()
            .any(|activation| matches!(activation.kind, ActivationKind::Manual { .. }));
        for target in entries.iter().filter(|target| graph.nodes.contains_key(target)) {
            let reason = match action(target) {
                Some(ActionSpec::Merge(_)) => Some(
                    "a merge joins branches, and at the start no branch has run".to_string(),
                ),
                Some(ActionSpec::Trigger(config)) if manual => config
                    .values
                    .get("mode")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|mode| !mode.is_empty() && *mode != "manual")
                    .map(|mode| {
                        format!(
                            "it waits for a {mode} trigger, and the entrypoint delivers what a person types"
                        )
                    }),
                _ => None,
            };
            if let Some(reason) = reason {
                report.add(
                    "workflow.entry_input_unsupported",
                    format!("{path}.spec.nodes.{target}"),
                    format!(
                        "{} runs {}, which starts with {}: {reason}. Start the workflow with a step that takes the message, such as an agent.",
                        named("entrypoint", &entrypoint.name),
                        lower_first(&named("workflow", &document.workflows[&workflow_id].name)),
                        lower_first(&step_name(target))
                    ),
                );
            }
        }
    }
}

/// Whether a run at `from` can come to `to` along the workflow's connections.
fn reaches(graph: &adk_studio_core::DeclarativeGraphSpec, from: Uuid, to: Uuid) -> bool {
    let mut seen = BTreeSet::new();
    let mut queue = vec![from];
    while let Some(node) = queue.pop() {
        if node == to {
            return true;
        }
        if !seen.insert(node) {
            continue;
        }
        for edge in &graph.edges {
            match edge {
                WorkflowEdge::Direct {
                    source,
                    target: WorkflowTarget::Node(target),
                } if *source == node => queue.push(*target),
                WorkflowEdge::Conditional { source, routes, .. } if *source == node => {
                    queue.extend(routes.values().filter_map(|target| match target {
                        WorkflowTarget::Node(target) => Some(*target),
                        WorkflowTarget::End => None,
                    }));
                }
                _ => {}
            }
        }
    }
    false
}

/// Steps on a loop that a run can enter from the start but never leave: no
/// path from them reaches the end of the workflow or a step with no way onward.
fn nodes_without_exit(graph: &adk_studio_core::DeclarativeGraphSpec) -> Vec<Uuid> {
    let mut successors = BTreeMap::<Uuid, BTreeSet<Uuid>>::new();
    let mut can_finish = BTreeSet::<Uuid>::new();
    let mut entries = Vec::new();
    let mut note =
        |source: Uuid, target: &WorkflowTarget, can_finish: &mut BTreeSet<Uuid>| match target {
            WorkflowTarget::Node(target) => {
                successors.entry(source).or_default().insert(*target);
            }
            WorkflowTarget::End => {
                can_finish.insert(source);
            }
        };
    for edge in &graph.edges {
        match edge {
            WorkflowEdge::Entry { targets } => entries.extend(targets.iter().copied()),
            WorkflowEdge::Direct { source, target } => note(*source, target, &mut can_finish),
            WorkflowEdge::Conditional { source, routes, .. } => {
                for target in routes.values() {
                    note(*source, target, &mut can_finish);
                }
            }
        }
    }
    let mut reachable = BTreeSet::new();
    let mut queue = entries;
    while let Some(node) = queue.pop() {
        if graph.nodes.contains_key(&node) && reachable.insert(node) {
            queue.extend(successors.get(&node).into_iter().flatten().copied());
        }
    }
    // A step with no outgoing edge, or one that points at a missing step
    // (reported structurally), is not a loop.
    for node in &reachable {
        let onward = successors.get(node);
        if onward.is_none_or(|targets| {
            targets
                .iter()
                .any(|target| !graph.nodes.contains_key(target))
        }) {
            can_finish.insert(*node);
        }
    }
    loop {
        let before = can_finish.len();
        for node in &reachable {
            if !can_finish.contains(node)
                && successors
                    .get(node)
                    .is_some_and(|targets| targets.iter().any(|target| can_finish.contains(target)))
            {
                can_finish.insert(*node);
            }
        }
        if can_finish.len() == before {
            break;
        }
    }
    // Of the steps that cannot finish, report those that are on a loop rather
    // than every step that merely leads into one.
    let trapped: BTreeSet<Uuid> = reachable
        .into_iter()
        .filter(|node| !can_finish.contains(node))
        .collect();
    trapped
        .iter()
        .copied()
        .filter(|node| {
            let mut seen = BTreeSet::new();
            let mut queue: Vec<Uuid> = successors
                .get(node)
                .into_iter()
                .flatten()
                .copied()
                .collect();
            while let Some(next) = queue.pop() {
                if next == *node {
                    return true;
                }
                if trapped.contains(&next) && seen.insert(next) {
                    queue.extend(successors.get(&next).into_iter().flatten().copied());
                }
            }
            false
        })
        .collect()
}

/// The host of an absolute URL, lower-cased, without port, brackets or a
/// trailing dot. `None` when there is no host or it is a template placeholder.
fn url_host(url: &str) -> Option<String> {
    let (_, rest) = url.trim().split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = match host_port.strip_prefix('[') {
        Some(bracketed) => bracketed.split_once(']')?.0,
        None => match host_port.rsplit_once(':') {
            Some((host, port)) if port.chars().all(|c| c.is_ascii_digit()) => host,
            _ => host_port,
        },
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty() && !host.contains(['{', '}'])).then_some(host)
}

/// Mirrors the default refusal of the ADK-Rust HTTP action policy for hosts
/// that can be judged without a name lookup: `localhost` names and literal
/// loopback, private, link-local, shared, unspecified or multicast addresses.
fn is_non_public_host(host: &str) -> bool {
    match host.parse::<IpAddr>() {
        Ok(address) => is_non_public_address(address),
        Err(_) => host == "localhost" || host.ends_with(".localhost"),
    }
}

fn is_non_public_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || (octets[0] == 100 && (64..=127).contains(&octets[1]))
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_non_public_address(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || first & 0xfe00 == 0xfc00
                || first & 0xffc0 == 0xfe80
        }
    }
}

fn topology_members(topology: &TeamTopologyDefinition) -> Vec<Uuid> {
    match topology {
        TeamTopologyDefinition::Supervisor { coordinator, .. } => vec![*coordinator],
        TeamTopologyDefinition::Sequential { order } => order.clone(),
        TeamTopologyDefinition::Parallel { members, .. } => members.clone(),
        TeamTopologyDefinition::Router { router, routes } => std::iter::once(*router)
            .chain(routes.iter().map(|route| route.target))
            .collect(),
        TeamTopologyDefinition::Graph { entry, exits } => std::iter::once(*entry)
            .chain(exits.iter().copied())
            .collect(),
    }
}

fn check_teams(document: &StudioProjectDocument, report: &mut Report) {
    for (id, team) in &document.teams {
        check_team(team, &format!("teams.{id}"), report);
        check_supervisor(document, team, &format!("teams.{id}"), report);
    }
}

/// What ADK-Rust needs to build a team: a supervisor whose coordinator is a
/// model agent, whose members are agents, every one reached from the
/// coordinator, and no relationship loop.
fn check_supervisor(
    document: &StudioProjectDocument,
    team: &TeamDefinition,
    path: &str,
    report: &mut Report,
) {
    let subject = named("team", &team.name);
    let TeamTopologyDefinition::Supervisor { coordinator, .. } = &team.topology else {
        let kind = match &team.topology {
            TeamTopologyDefinition::Sequential { .. } => "a sequential team: use a Sequential agent",
            TeamTopologyDefinition::Parallel { .. } => "a parallel team: use a Parallel agent",
            TeamTopologyDefinition::Router { .. } => "a router team: use a workflow with a router, or an LLM-Conditional agent",
            TeamTopologyDefinition::Graph { .. } => "a graph team: use a workflow",
            TeamTopologyDefinition::Supervisor { .. } => unreachable!("matched above"),
        };
        report.add(
            "team.topology_unsupported",
            format!("{path}.topology"),
            format!(
                "{subject} is {kind} instead, or make it a supervisor. ADK-Rust builds supervisor teams only."
            ),
        );
        return;
    };
    for (member_id, member) in &team.members {
        let RunnableRef::Agent(ComponentSourceRef::Local { component_id }) = &member.runnable else {
            report.add(
                "team.member_kind_unsupported",
                format!("{path}.members.{member_id}.runnable"),
                format!(
                    "{} in {} is not one of the project's agents, and only agents can be members yet. Make an agent the member.",
                    named("member", &member.name),
                    lower_first(&subject)
                ),
            );
            continue;
        };
        if member_id == coordinator
            && document.agents.get(component_id).is_some_and(|agent| {
                !matches!(agent.spec, AgentSpec::Llm(_) | AgentSpec::CodeAct(_))
            })
        {
            report.add(
                "team.coordinator_not_model",
                format!("{path}.members.{member_id}.runnable"),
                format!(
                    "{} coordinates {} but is not a model agent, so it cannot call or hand over to the others. Make an LLM agent the coordinator.",
                    named("member", &member.name),
                    lower_first(&subject)
                ),
            );
        }
    }
    let mut reached = BTreeSet::from([*coordinator]);
    let mut queue = vec![*coordinator];
    while let Some(from) = queue.pop() {
        for relationship in team.relationships.iter().filter(|edge| edge.from == from) {
            if reached.insert(relationship.to) {
                queue.push(relationship.to);
            }
        }
    }
    for (member_id, member) in &team.members {
        if !reached.contains(member_id) {
            report.add(
                "team.member_not_reached",
                format!("{path}.members.{member_id}"),
                format!(
                    "Nothing the coordinator of {} reaches leads to {}, so the team cannot be built. Connect the coordinator to it, or remove it.",
                    lower_first(&subject),
                    lower_first(&named("member", &member.name))
                ),
            );
        }
    }
    let leads_back = team.relationships.iter().find(|edge| {
        let mut seen = BTreeSet::new();
        let mut queue = vec![edge.to];
        while let Some(at) = queue.pop() {
            if at == edge.from {
                return true;
            }
            if seen.insert(at) {
                queue.extend(team.relationships.iter().filter(|next| next.from == at).map(|next| next.to));
            }
        }
        false
    });
    if let Some(edge) = leads_back {
        report.add(
            "team.relationship_cycle",
            format!("{path}.relationships"),
            format!(
                "The relationships of {} lead from {} back to it, so the team cannot be built. Remove one of them.",
                lower_first(&subject),
                lower_first(&named(
                    "member",
                    team.members.get(&edge.from).map_or("", |member| member.name.as_str())
                ))
            ),
        );
    }
}

fn check_team(team: &TeamDefinition, path: &str, report: &mut Report) {
    let subject = named("team", &team.name);
    let in_topology = topology_members(&team.topology);
    let missing = in_topology
        .iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|member| !team.members.contains_key(member))
        .count();
    if missing > 0 {
        report.add(
            "team.topology_member_missing",
            format!("{path}.topology"),
            format!(
                "{subject} has a structure that names {missing} {} not in the team. Add the missing members or remove them from the structure.",
                if missing == 1 { "member that is" } else { "members that are" },
            ),
        );
    }
    let empty = match &team.topology {
        TeamTopologyDefinition::Sequential { order } => order
            .is_empty()
            .then_some("no members in its running order"),
        TeamTopologyDefinition::Parallel { members, .. } => members
            .is_empty()
            .then_some("no members to run side by side"),
        TeamTopologyDefinition::Router { routes, .. } => {
            routes.is_empty().then_some("a router with no routes")
        }
        TeamTopologyDefinition::Supervisor { .. } | TeamTopologyDefinition::Graph { .. } => None,
    };
    if let Some(reason) = empty {
        report.add(
            "team.topology_empty",
            format!("{path}.topology"),
            format!("{subject} has {reason}, so there is nothing for it to run. Add them."),
        );
    }
    if let TeamTopologyDefinition::Router { routes, .. } = &team.topology {
        let mut labels = BTreeMap::<String, usize>::new();
        for route in routes {
            *labels.entry(route.label.trim().to_lowercase()).or_default() += 1;
        }
        for (label, count) in labels {
            if count > 1 {
                report.add(
                    "team.route_label_duplicate",
                    format!("{path}.topology"),
                    format!(
                        "{subject} has {count} routes labelled \"{label}\", so only one of them can ever be chosen. Give each route its own label."
                    ),
                );
            }
        }
    }
    if let TeamTopologyDefinition::Parallel { members, join } = &team.topology
        && let ParallelCompletion::Minimum(minimum) = join.completion
        && minimum as usize > members.len()
    {
        report.add(
            "team.join_minimum_unreachable",
            format!("{path}.topology"),
            format!(
                "{subject} waits for {minimum} members to finish but runs only {}, so it can never complete. Lower the minimum or add members.",
                members.len()
            ),
        );
    }
    let mut taking_part: BTreeSet<Uuid> = in_topology.into_iter().collect();
    taking_part.insert(team.policy.root_member);
    for relationship in &team.relationships {
        taking_part.insert(relationship.from);
        taking_part.insert(relationship.to);
    }
    for (member_id, member) in &team.members {
        if !taking_part.contains(member_id) {
            report.add(
                "team.member_unused",
                format!("{path}.members.{member_id}"),
                format!(
                    "{} is in {} but not in its structure or relationships, so it never takes part. Connect it or remove it.",
                    named("member", &member.name),
                    lower_first(&subject)
                ),
            );
        }
    }
    for (field, value, meaning) in [
        (
            "max_member_invocations",
            team.policy.max_member_invocations,
            "allows zero member runs",
        ),
        (
            "max_concurrency",
            team.policy.max_concurrency,
            "allows zero members to run at a time",
        ),
    ] {
        if value == 0 {
            report.add(
                "team.budget_zero",
                format!("{path}.policy.{field}"),
                format!(
                    "{subject} {meaning}, so no member can ever run. Set the limit to at least 1."
                ),
            );
        }
    }
}

fn check_tools(document: &StudioProjectDocument, report: &mut Report) {
    let mut used_tools = BTreeSet::<Uuid>::new();
    let mut used_toolsets = BTreeSet::<Uuid>::new();
    let mut used_guardrails = BTreeSet::<Uuid>::new();
    let mut used_skills = BTreeSet::<Uuid>::new();
    for agent in document.agents.values() {
        let (tools, toolsets) = attached_tools(&agent.spec);
        used_tools.extend(
            tools
                .iter()
                .filter(|reference| is_local_tool(reference))
                .map(|reference| reference.tool_id),
        );
        used_toolsets.extend(toolsets.iter().map(|reference| reference.toolset_id));
        for (index, reference) in toolsets.iter().enumerate() {
            if let adk_studio_core::ToolsetConfirmation::Tools(names) = &reference.confirmation
                && names.iter().any(|name| name.trim().is_empty())
            {
                report.add(
                    "agent.tool_confirmation_name_empty",
                    format!(
                        "agents.{}.spec.config.core.toolsets.{index}.confirmation",
                        agent.id
                    ),
                    format!(
                        "{} asks before named tools of a server and one of the names is blank, so it matches nothing. Remove it or enter the tool's name as the server lists it.",
                        named("agent", &agent.name)
                    ),
                );
            }
        }
        if let Some(core) = model_core(&agent.spec) {
            used_guardrails.extend(
                core.guardrails
                    .input
                    .iter()
                    .chain(&core.guardrails.output)
                    .map(|reference| reference.guardrail_id),
            );
        }
        used_skills.extend(agent.skills.skills.iter().copied());
    }
    for team in document.teams.values() {
        used_guardrails.extend(
            team.guardrails
                .iter()
                .map(|reference| reference.guardrail_id),
        );
    }
    for toolset in document.toolsets.values() {
        if let ToolsetSpec::Static { tools } = &toolset.spec {
            used_tools.extend(
                tools
                    .iter()
                    .filter(|reference| is_local_tool(reference))
                    .map(|reference| reference.tool_id),
            );
        }
    }
    for workflow in document.workflows.values() {
        let WorkflowSpec::Declarative(graph) = &workflow.spec else {
            continue;
        };
        for edge in &graph.edges {
            if let WorkflowEdge::Conditional {
                router: RouterSpec::ToolCallPresence { tool_id },
                ..
            } = edge
            {
                used_tools.insert(*tool_id);
            }
        }
    }

    for (id, tool) in &document.tools {
        let subject = named("tool", &tool.name);
        if !used_tools.contains(id) {
            report.add(
                "tool.unused",
                format!("tools.{id}"),
                format!("{subject} is not used by any agent. Attach it to an agent or remove it."),
            );
        }
        if tool.description.trim().is_empty() {
            report.add(
                "tool.description_empty",
                format!("tools.{id}.description"),
                format!(
                    "{subject} has no description, so the model cannot tell when to call it. Describe what it does and when to use it."
                ),
            );
        }
    }
    for (id, toolset) in &document.toolsets {
        let subject = named("toolset", &toolset.name);
        if !used_toolsets.contains(id) {
            report.add(
                "toolset.unused",
                format!("toolsets.{id}"),
                format!("{subject} is not used by any agent. Attach it to an agent or remove it."),
            );
        }
        match &toolset.spec {
            ToolsetSpec::Static { tools } if tools.is_empty() => report.add(
                "toolset.empty",
                format!("toolsets.{id}.spec.tools"),
                format!("{subject} contains no tools, so attaching it gives an agent nothing. Add tools to it."),
            ),
            ToolsetSpec::Mcp { command, .. } if command.trim().is_empty() => report.add(
                "toolset.mcp_command_empty",
                format!("toolsets.{id}.spec.command"),
                format!("{subject} has no command to start its MCP server. Enter the command."),
            ),
            ToolsetSpec::Builtin { adapter, .. }
                if !adk_studio_core::BUILTIN_TOOLSET_ADAPTERS.contains(&adapter.as_str()) =>
            {
                report.add(
                    "toolset.builtin_unknown",
                    format!("toolsets.{id}.spec.adapter"),
                    format!(
                        "{subject} names the built-in adapter `{adapter}`, which this version does not provide. The ones available are `{}` (forms and cards), `{}` (charts, metrics, forms and cards) and `{}` (web search).",
                        adk_studio_core::GENUI_FORMS_ADAPTER,
                        adk_studio_core::INSIGHT_ADAPTER,
                        adk_studio_core::WEB_SEARCH_ADAPTER
                    ),
                );
            }
            ToolsetSpec::McpRemote { url, headers } => {
                check_remote_url(report, &subject, *id, url);
                for (index, header) in headers.iter().enumerate() {
                    let name = header.name.trim();
                    if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)) {
                        report.add(
                            "toolset.mcp_header_invalid",
                            format!("toolsets.{id}.spec.headers.{index}.name"),
                            format!(
                                "{subject} has a header named \"{}\", which HTTP does not allow. Use a name such as Authorization or X-Api-Key.",
                                header.name
                            ),
                        );
                    }
                    if looks_like_secret(header.prefix.trim()) || header.prefix.trim().len() > 24 {
                        report.add(
                            "toolset.mcp_secret_in_header_prefix",
                            format!("toolsets.{id}.spec.headers.{index}.prefix"),
                            format!(
                                "{subject} has a {name} header whose fixed part looks like a secret, and the project file is shared. Keep only a word such as `Bearer ` there; the secret goes in the credential."
                            ),
                        );
                    }
                }
            }
            ToolsetSpec::Mcp {
                command, arguments, ..
            } => {
                if command_holds_arguments(command) {
                    let program = command.split_whitespace().next().unwrap_or_default();
                    report.add(
                        "toolset.mcp_command_has_arguments",
                        format!("toolsets.{id}.spec.command"),
                        format!(
                            "{subject} has the command `{command}`, which is started as one program name and would not be found. Keep `{program}` as the command and move the rest into its arguments."
                        ),
                    );
                }
                for (index, argument) in arguments.iter().enumerate() {
                    if looks_like_secret(argument) {
                        report.add(
                            "toolset.mcp_secret_in_arguments",
                            format!("toolsets.{id}.spec.arguments.{index}"),
                            format!(
                                "{subject} has an argument that looks like a secret, and the project file is shared. Name a credential on the server instead; it reaches the server as an environment variable at run time."
                            ),
                        );
                    }
                }
            }
            _ => {}
        }
    }
    let mut keys = BTreeMap::<&str, Uuid>::new();
    for (id, toolset) in &document.toolsets {
        if let Some(first) = keys.insert(toolset.key.as_str(), *id) {
            let other = document
                .toolsets
                .get(&first)
                .map(|other| other.name.as_str())
                .unwrap_or_default();
            report.add(
                "toolset.key_duplicate",
                format!("toolsets.{id}.key"),
                format!(
                    "{} uses the key `{}`, which {} already uses. Give each toolset its own key.",
                    named("toolset", &toolset.name),
                    toolset.key,
                    lower_first(&named("toolset", other)),
                ),
            );
        }
    }
    for (id, guardrail) in &document.guardrails {
        if !used_guardrails.contains(id) {
            report.add(
                "guardrail.unused",
                format!("guardrails.{id}"),
                format!(
                    "{} is not applied by any agent or team, so it protects nothing. Attach it or remove it.",
                    named("guardrail", &guardrail.name)
                ),
            );
        }
    }
    for id in document.skills.keys() {
        if !used_skills.contains(id) {
            report.add(
                "skill.unused",
                format!("skills.{id}"),
                "This skill is not used by any agent. Attach it to an agent or remove it.",
            );
        }
    }
}

/// A command like `npx -y some-server`: several words, the first a bare
/// program name. A path may contain spaces, so one that starts as a path is
/// left alone.
fn command_holds_arguments(command: &str) -> bool {
    let command = command.trim();
    let mut words = command.split_whitespace();
    let program = words.next().unwrap_or_default();
    words.next().is_some() && !program.contains(['/', '\\'])
}

/// A well-known token prefix, or a `--token=value` style flag with a value.
/// Checks on a remote tool server's address. The address is in the shared
/// project file, so it must carry no secret, and a token sent to another
/// machine should not travel in the clear.
fn check_remote_url(report: &mut Report, subject: &str, id: Uuid, url: &str) {
    let path = format!("toolsets.{id}.spec.url");
    let url = url.trim();
    if url.is_empty() {
        report.add(
            "toolset.mcp_url_empty",
            path,
            format!("{subject} has no address. Enter its MCP endpoint, such as https://mcp.example.com/mcp."),
        );
        return;
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        report.add(
            "toolset.mcp_url_invalid",
            path,
            format!("{subject} has the address `{url}`, which is not a URL. Enter it with https://."),
        );
        return;
    };
    let scheme = scheme.to_ascii_lowercase();
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if !matches!(scheme.as_str(), "http" | "https") || authority.is_empty() {
        report.add(
            "toolset.mcp_url_invalid",
            path,
            format!("{subject} has the address `{url}`. A remote MCP server is reached at an http or https address."),
        );
        return;
    }
    let query_secret = rest
        .split_once('?')
        .map(|(_, query)| query)
        .unwrap_or_default()
        .split('&')
        .any(looks_like_secret);
    if authority.contains('@') || query_secret {
        report.add(
            "toolset.mcp_url_has_credentials",
            path.clone(),
            format!(
                "{subject} has a secret in its address, and the project file is shared. Remove it and add a header whose value comes from a credential instead."
            ),
        );
    }
    let host = authority.rsplit('@').next().unwrap_or_default();
    let host = if host.starts_with('[') {
        host.split(']').next().unwrap_or_default().trim_start_matches('[')
    } else {
        host.split(':').next().unwrap_or_default()
    };
    let loopback = host.eq_ignore_ascii_case("localhost")
        || host.starts_with("127.")
        || host == "::1";
    if scheme == "http" && !loopback {
        report.add(
            "toolset.mcp_url_insecure",
            path,
            format!(
                "{subject} is reached at http://{host}, so its credentials and every tool call travel unencrypted. Use https."
            ),
        );
    }
}

fn looks_like_secret(argument: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "sk-",
        "ghp_",
        "gho_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "AKIA",
        "AIza",
        "Bearer ",
    ];
    const FLAGS: &[&str] = &[
        "token", "secret", "password", "api-key", "api_key", "apikey",
    ];
    let value = argument
        .split_once('=')
        .map_or(argument, |(_, value)| value);
    if PREFIXES.iter().any(|prefix| value.starts_with(prefix)) && value.len() >= 16 {
        return true;
    }
    argument.split_once('=').is_some_and(|(flag, value)| {
        let flag = flag.to_ascii_lowercase();
        value.len() >= 8 && !value.starts_with('$') && FLAGS.iter().any(|name| flag.ends_with(name))
    })
}

fn check_reachability(
    document: &StudioProjectDocument,
    graph: &ReferenceGraph,
    report: &mut Report,
) {
    // With no entrypoint at all, `project.entrypoint_missing` already says so once.
    if document.entrypoints.is_empty() {
        return;
    }
    let reachable = graph.reachable(
        document
            .entrypoints
            .values()
            .filter_map(|entrypoint| entrypoint.runnable.local_id()),
    );
    let advice = "Connect it to something an entrypoint starts, or remove it.";
    for (id, agent) in &document.agents {
        if !reachable.contains(id) {
            report.add(
                "agent.unreachable",
                format!("agents.{id}"),
                format!(
                    "{} is never reached from an entrypoint, so it never runs. {advice}",
                    named("agent", &agent.name)
                ),
            );
        }
    }
    for (id, workflow) in &document.workflows {
        if !reachable.contains(id) {
            report.add(
                "workflow.unreachable",
                format!("workflows.{id}"),
                format!(
                    "{} is never reached from an entrypoint, so it never runs. {advice}",
                    named("workflow", &workflow.name)
                ),
            );
        }
    }
    for (id, team) in &document.teams {
        if !reachable.contains(id) {
            report.add(
                "team.unreachable",
                format!("teams.{id}"),
                format!(
                    "{} is never reached from an entrypoint, so it never runs. {advice}",
                    named("team", &team.name)
                ),
            );
        }
    }
}

/// One place that needs a named credential or service.
struct RequirementUse<'a> {
    key: &'a StableKey,
    path: String,
    /// Structural validation already reports this place when the key is undeclared.
    checked_structurally: bool,
}

fn need<'a>(list: &mut Vec<RequirementUse<'a>>, key: &'a StableKey, path: String) {
    list.push(RequirementUse {
        key,
        path,
        checked_structurally: false,
    });
}

fn check_requirements(document: &StudioProjectDocument, report: &mut Report) {
    let mut credentials = Vec::<RequirementUse>::new();
    let mut services = Vec::<RequirementUse>::new();

    if let Some(reference) = document
        .settings
        .default_model
        .as_ref()
        .and_then(|model| model.credential.as_ref())
    {
        need(
            &mut credentials,
            &reference.key,
            "settings.default_model.credential".into(),
        );
    }
    for (id, agent) in &document.agents {
        let path = format!("agents.{id}");
        let model_credential = match &agent.spec {
            AgentSpec::Llm(spec) => spec.core.model.credential.as_ref(),
            AgentSpec::CodeAct(spec) => spec.core.model.credential.as_ref(),
            AgentSpec::Realtime(spec) => spec.model.credential.as_ref(),
            AgentSpec::LlmConditional(spec) => spec.model.credential.as_ref(),
            _ => None,
        };
        if let Some(reference) = model_credential {
            need(
                &mut credentials,
                &reference.key,
                format!("{path}.spec.model.credential"),
            );
        }
        if let AgentSpec::Remote(spec) = &agent.spec
            && let Some(reference) = &spec.auth
        {
            need(
                &mut credentials,
                &reference.key,
                format!("{path}.spec.auth"),
            );
        }
        for key in &agent.execution_requirements.credentials {
            need(
                &mut credentials,
                key,
                format!("{path}.execution_requirements.credentials"),
            );
        }
        for key in &agent.execution_requirements.services {
            need(
                &mut services,
                key,
                format!("{path}.execution_requirements.services"),
            );
        }
    }
    for (id, workflow) in &document.workflows {
        let path = format!("workflows.{id}");
        for key in &workflow.execution_requirements.credentials {
            need(
                &mut credentials,
                key,
                format!("{path}.execution_requirements.credentials"),
            );
        }
        for key in &workflow.execution_requirements.services {
            need(
                &mut services,
                key,
                format!("{path}.execution_requirements.services"),
            );
        }
        let checkpointing = match &workflow.spec {
            WorkflowSpec::Declarative(graph) => &graph.checkpointing,
            WorkflowSpec::Functional(spec) => &spec.checkpointing,
        };
        if let Some(key) = &checkpointing.service {
            need(
                &mut services,
                key,
                format!("{path}.spec.checkpointing.service"),
            );
        }
        let WorkflowSpec::Declarative(graph) = &workflow.spec else {
            continue;
        };
        for (node_id, node) in &graph.nodes {
            let node_path = format!("{path}.spec.nodes.{node_id}");
            if let Some(cache) = &node.graph_policy.cache {
                need(
                    &mut services,
                    &cache.service,
                    format!("{node_path}.graph_policy.cache.service"),
                );
            }
            if let WorkflowNodeSpec::Action(action) = &node.spec {
                for (name, reference) in &action_config(action).credentials {
                    need(
                        &mut credentials,
                        &reference.key,
                        format!("{node_path}.spec.credentials.{name}"),
                    );
                }
            }
        }
    }
    for (id, tool) in &document.tools {
        for reference in &tool.credential_requirements {
            credentials.push(RequirementUse {
                key: &reference.key,
                path: format!("tools.{id}"),
                checked_structurally: true,
            });
        }
    }
    for (id, toolset) in &document.toolsets {
        match &toolset.spec {
            ToolsetSpec::Mcp {
                credentials: needed,
                ..
            } => {
                for (index, reference) in needed.iter().enumerate() {
                    need(
                        &mut credentials,
                        &reference.key,
                        format!("toolsets.{id}.spec.credentials.{index}"),
                    );
                }
            }
            ToolsetSpec::McpRemote { headers, .. } => {
                for (index, header) in headers.iter().enumerate() {
                    need(
                        &mut credentials,
                        &header.credential.key,
                        format!("toolsets.{id}.spec.headers.{index}.credential"),
                    );
                }
            }
            _ => {}
        }
    }
    for (id, pipeline) in &document.retrieval_pipelines {
        if let Some(reference) = &pipeline.embedding_model.credential {
            need(
                &mut credentials,
                &reference.key,
                format!("retrieval_pipelines.{id}.embedding_model.credential"),
            );
        }
        services.push(RequirementUse {
            key: &pipeline.index_service,
            path: format!("retrieval_pipelines.{id}.index_service"),
            checked_structurally: true,
        });
    }
    for (id, entrypoint) in &document.entrypoints {
        for (index, activation) in entrypoint.activations.iter().enumerate() {
            if let ActivationKind::Webhook(webhook) = &activation.kind
                && let Some(reference) = &webhook.verification
            {
                need(
                    &mut credentials,
                    &reference.key,
                    format!("entrypoints.{id}.activations.{index}.verification"),
                );
            }
        }
    }

    for usage in &credentials {
        if !usage.checked_structurally && !document.credential_requirements.contains_key(usage.key)
        {
            report.add(
                "requirement.credential_undeclared",
                usage.path.clone(),
                format!(
                    "This needs the credential \"{}\", which the project does not declare. Add it to the project's credential requirements or choose a declared one.",
                    usage.key
                ),
            );
        }
    }
    for usage in &services {
        if !usage.checked_structurally && !document.service_requirements.contains_key(usage.key) {
            report.add(
                "requirement.service_undeclared",
                usage.path.clone(),
                format!(
                    "This needs the service \"{}\", which the project does not declare. Add it to the project's service requirements or choose a declared one.",
                    usage.key
                ),
            );
        }
    }
    let used_credentials: BTreeSet<&StableKey> =
        credentials.iter().map(|usage| usage.key).collect();
    for key in document.credential_requirements.keys() {
        if !used_credentials.contains(key) {
            report.add(
                "requirement.credential_unused",
                format!("credential_requirements.{key}"),
                format!(
                    "The credential \"{key}\" is declared but nothing uses it, so people are asked for a secret that is not needed. Remove it or attach it to what needs it."
                ),
            );
        }
    }
    let used_services: BTreeSet<&StableKey> = services.iter().map(|usage| usage.key).collect();
    for key in document.service_requirements.keys() {
        if !used_services.contains(key) {
            report.add(
                "requirement.service_unused",
                format!("service_requirements.{key}"),
                format!(
                    "The service \"{key}\" is declared but nothing uses it. Remove it or name it where it is needed."
                ),
            );
        }
    }
}

fn action_config(action: &ActionSpec) -> &adk_studio_core::ActionConfig {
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

fn check_evaluation(document: &StudioProjectDocument, graph: &ReferenceGraph, report: &mut Report) {
    if document.entrypoints.is_empty() {
        return;
    }
    if document.evaluation_suites.is_empty() {
        report.add(
            "evaluation.suite_missing",
            "evaluation_suites",
            "This project has no evaluation suite, so nothing shows that it works. Add a suite with at least one case for each entrypoint.",
        );
        return;
    }
    let covered: BTreeSet<Uuid> = document
        .evaluation_suites
        .iter()
        .map(|suite| suite.entrypoint_id)
        .collect();
    for (id, entrypoint) in &document.entrypoints {
        if !covered.contains(id) {
            report.add(
                "evaluation.entrypoint_uncovered",
                format!("entrypoints.{id}"),
                format!(
                    "{} is not tested by any evaluation suite. Add a suite for it.",
                    named("entrypoint", &entrypoint.name)
                ),
            );
        }
    }
    let mut reachable_by_entrypoint = BTreeMap::<Uuid, Option<BTreeSet<Uuid>>>::new();
    for (suite_index, suite) in document.evaluation_suites.iter().enumerate() {
        let reachable = reachable_by_entrypoint
            .entry(suite.entrypoint_id)
            .or_insert_with(|| {
                document
                    .entrypoints
                    .get(&suite.entrypoint_id)
                    .and_then(|entrypoint| entrypoint.runnable.local_id())
                    .map(|root| graph.reachable([root]))
            })
            .as_ref();
        for (case_index, case) in suite.cases.iter().enumerate() {
            let path = format!("evaluation_suites.{suite_index}.cases.{case_index}.expected");
            let subject = named("case", &case.name);
            let expected = &case.expected;
            if !expected.output_schema_valid
                && expected.contains_text.is_empty()
                && expected.excludes_text.is_empty()
                && expected.required_tools.is_empty()
                && expected.forbidden_tools.is_empty()
                && expected.judge.is_none()
            {
                report.add(
                    "evaluation.case_checks_nothing",
                    path.clone(),
                    format!(
                        "{subject} has no expectations, so it passes whatever the project answers. Add text it should contain, a tool it should call or a judge."
                    ),
                );
            }
            if let Some(text) = expected
                .contains_text
                .iter()
                .find(|text| expected.excludes_text.contains(text))
            {
                report.add(
                    "evaluation.text_expectation_conflict",
                    path.clone(),
                    format!(
                        "{subject} both requires and forbids the text \"{text}\", so it can never pass. Remove it from one of the two lists."
                    ),
                );
            }
            let Some(reachable) = reachable else {
                continue;
            };
            let unreachable = expected
                .required_tools
                .iter()
                .filter(|tool| document.tools.contains_key(tool) && !reachable.contains(tool))
                .count();
            if unreachable > 0 {
                report.add(
                    "evaluation.required_tool_unreachable",
                    format!("{path}.required_tools"),
                    format!(
                        "{subject} requires {unreachable} {} that no agent behind its entrypoint has, so it cannot pass. Attach the {} to an agent or drop the requirement.",
                        if unreachable == 1 { "tool" } else { "tools" },
                        if unreachable == 1 { "tool" } else { "tools" },
                    ),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_are_read_out_of_urls() {
        assert_eq!(
            url_host("http://LocalHost:8080/x").as_deref(),
            Some("localhost")
        );
        assert_eq!(
            url_host("https://user:pw@10.0.0.5/x?y").as_deref(),
            Some("10.0.0.5")
        );
        assert_eq!(url_host("http://[::1]:9000/").as_deref(), Some("::1"));
        assert_eq!(
            url_host("https://example.com.").as_deref(),
            Some("example.com")
        );
        assert_eq!(url_host("https://{{host}}/x"), None);
        assert_eq!(url_host("/relative"), None);
    }

    #[test]
    fn local_and_private_hosts_are_recognised() {
        for host in [
            "localhost",
            "api.localhost",
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
        ] {
            assert!(is_non_public_host(host), "{host}");
        }
        for host in [
            "example.com",
            "8.8.8.8",
            "172.32.0.1",
            "2606:4700::1111",
            "localhost.example.com",
        ] {
            assert!(!is_non_public_host(host), "{host}");
        }
    }

    #[test]
    fn every_finding_code_is_cataloged_once() {
        let codes: BTreeSet<_> = RULES.iter().map(|rule| rule.code).collect();
        assert_eq!(codes.len(), RULES.len());
    }
}
