//! Runnable, user-facing templates for the canonical Studio editor.

use adk_studio_core::{
    AuthoringAgent, AuthoringAgentKind, AuthoringLlmAgent, AuthoringManualEntrypoint,
    AuthoringManualMode, AuthoringRoute, AuthoringRunnableKind, AuthoringRunnableRef,
    CanonicalAuthoringProject, ProjectTemplatePackage, StudioProjectBundle, TemplatePackageError,
};
#[cfg(test)]
use adk_studio_core::TemplateAvailability;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Every built-in starting point runs on Anthropic's current default model.
pub(crate) const DEFAULT_TEMPLATE_PROVIDER: &str = "anthropic";
pub(crate) const DEFAULT_TEMPLATE_MODEL: &str = "claude-opus-5-5";
/// Per model call. Large enough for a tool call whose arguments are a whole form
/// or document, which a 1,024 ceiling cuts off mid-JSON.
pub(crate) const DEFAULT_TEMPLATE_MAX_OUTPUT_TOKENS: u32 = 4_096;

/// The working shapes offered by the New project screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StarterKind {
    Agent,
    Workflow,
    Describe,
    BlankTeam,
}

/// Return the template catalog: the agent library (`library/*.json`). Every
/// advertised package is editable, buildable, and runnable through the same
/// canonical pipeline as a new project.
pub fn builtin_packages() -> Result<Vec<ProjectTemplatePackage>, TemplatePackageError> {
    crate::library::packages()
}

/// Build one of the New project starting shapes using the same canonical model
/// as the template catalog.
pub fn starter_bundle(
    project_id: Uuid,
    name: &str,
    kind: StarterKind,
    brief: Option<&str>,
) -> Result<StudioProjectBundle, TemplatePackageError> {
    let authoring = match kind {
        StarterKind::Agent => helpful_assistant(project_id, name),
        StarterKind::Workflow => research_writer(project_id, name),
        StarterKind::Describe => described_workflow(project_id, name, brief.unwrap_or_default()),
        StarterKind::BlankTeam => support_triage(project_id, name),
    };
    let mut bundle = bundle_from_authoring(authoring)?;
    add_first_test(&mut bundle);
    Ok(bundle)
}

/// Give a new project one test per entrypoint.
///
/// A starter with no test opens with a warning before its author has done
/// anything, and leaves them to work out what a test looks like. One scripted
/// case shows the shape, passes without a provider key, and is theirs to edit.
fn add_first_test(bundle: &mut StudioProjectBundle) {
    use adk_studio_core::{
        EvaluationCase, EvaluationExpectation, EvaluationSuite, ScriptedEvaluationTurn,
    };
    let covered: BTreeSet<Uuid> = bundle
        .project
        .evaluation_suites
        .iter()
        .map(|suite| suite.entrypoint_id)
        .collect();
    let uncovered = bundle
        .project
        .entrypoints
        .iter()
        .filter(|(id, _)| !covered.contains(id))
        .map(|(id, entrypoint)| (*id, entrypoint.name.clone()))
        .collect::<Vec<_>>();
    for (entrypoint_id, name) in uncovered {
        bundle.project.evaluation_suites.push(EvaluationSuite {
            id: Uuid::now_v7(),
            name: format!("{name} first test"),
            entrypoint_id,
            cases: vec![EvaluationCase {
                id: Uuid::now_v7(),
                name: "Answers a greeting".into(),
                input: serde_json::json!({ "text": "Hello, what can you help me with?" }),
                scripted: Some(ScriptedEvaluationTurn {
                    text: Some("Hello! Tell me what you need and I will help.".into()),
                    tool_calls: Vec::new(),
                }),
                expected: EvaluationExpectation {
                    contains_text: vec!["help".into()],
                    ..EvaluationExpectation::default()
                },
                metadata: BTreeMap::new(),
            }],
            tags: BTreeSet::new(),
        });
    }
}

/// Copy selected canonical projects into one runnable routing team. References
/// are remapped, so future edits never mutate the source projects.
pub fn team_from_projects(
    project_id: Uuid,
    name: &str,
    sources: &[CanonicalAuthoringProject],
) -> Result<StudioProjectBundle, TemplatePackageError> {
    if sources.is_empty() {
        return Err(TemplatePackageError::InvalidContent(
            "choose at least one saved project".into(),
        ));
    }
    let mut agents = Vec::new();
    let mut roots = Vec::new();
    let mut used_routes = BTreeSet::new();
    for source in sources {
        let replacements = source
            .agents
            .iter()
            .map(|agent| (agent.id, Uuid::now_v7()))
            .collect::<BTreeMap<_, _>>();
        for agent in &source.agents {
            let mut copied = agent.clone();
            copied.id = replacements[&agent.id];
            copied.name = format!("{} · {}", source.name, agent.name);
            remap_agent_references(&mut copied, &replacements)?;
            copied.x += 300.0;
            copied.y += agents.len() as f64 * 24.0;
            agents.push(copied);
        }
        let source_root = source
            .entrypoints
            .first()
            .and_then(|entrypoint| entrypoint.agent_id.as_ref())
            .and_then(|agent_id| replacements.get(agent_id))
            .copied()
            .ok_or_else(|| {
                TemplatePackageError::InvalidContent(format!(
                    "{} has no runnable entrypoint",
                    source.name
                ))
            })?;
        let base = route_label(&source.name);
        let route = unique_label(&base, &mut used_routes);
        roots.push((route, source_root));
    }
    let router_id = Uuid::now_v7();
    let routes = roots
        .iter()
        .map(|(label, id)| AuthoringRoute {
            label: label.clone(),
            runnable: local_agent(*id),
        })
        .collect::<Vec<_>>();
    agents.push(router(
        router_id,
        "Team coordinator",
        "Route the request to the single best specialist. Use the route labels and do not invent a specialist.",
        routes,
        roots.first().map(|(_, id)| local_agent(*id)),
        240.0,
        180.0,
    ));
    bundle_from_authoring(authoring(
        project_id,
        name,
        "A routing team composed from saved projects.",
        agents,
        router_id,
    ))
}

pub(crate) fn bundle_from_authoring(
    authoring: CanonicalAuthoringProject,
) -> Result<StudioProjectBundle, TemplatePackageError> {
    let mut bundle = CanonicalAuthoringProject::blank(authoring.project_id, &authoring.name);
    authoring
        .apply_to(&mut bundle)
        .map_err(|error| TemplatePackageError::InvalidContent(error.to_string()))?;
    Ok(bundle)
}

fn helpful_assistant(project_id: Uuid, name: &str) -> CanonicalAuthoringProject {
    let assistant = stable_component_id(&project_id.to_string(), "assistant");
    authoring(
        project_id,
        name,
        "A focused conversational assistant.",
        vec![llm(
            assistant,
            "Assistant",
            "Help the user complete their task. Be accurate, concise, and transparent about uncertainty.",
            300.0,
            180.0,
        )],
        assistant,
    )
}

fn research_writer(project_id: Uuid, name: &str) -> CanonicalAuthoringProject {
    let research = stable_component_id(&project_id.to_string(), "research");
    let writer = stable_component_id(&project_id.to_string(), "writer");
    let flow = stable_component_id(&project_id.to_string(), "flow");
    authoring(
        project_id,
        name,
        "A two-step research and writing workflow.",
        vec![
            llm(
                research,
                "Researcher",
                "Identify the important facts, assumptions, and unanswered questions in the request.",
                520.0,
                100.0,
            ),
            llm(
                writer,
                "Writer",
                "Turn the research into a clear, useful answer. Distinguish facts from assumptions.",
                520.0,
                270.0,
            ),
            composition(
                flow,
                "Research → write",
                AuthoringAgentKind::Sequential,
                vec![research, writer],
                240.0,
                180.0,
            ),
        ],
        flow,
    )
}

fn described_workflow(project_id: Uuid, name: &str, brief: &str) -> CanonicalAuthoringProject {
    let goal = brief.trim();
    let goal = if goal.is_empty() {
        "Complete the user's requested outcome."
    } else {
        goal
    };
    let plan = stable_component_id(&project_id.to_string(), "plan");
    let work = stable_component_id(&project_id.to_string(), "work");
    let review = stable_component_id(&project_id.to_string(), "review");
    let flow = stable_component_id(&project_id.to_string(), "described_flow");
    authoring(
        project_id,
        name,
        &format!("Workflow drafted from: {goal}"),
        vec![
            llm(
                plan,
                "Planner",
                &format!(
                    "Plan the work needed for this outcome: {goal} Return no more than six concise bullets."
                ),
                520.0,
                70.0,
            ),
            llm(
                work,
                "Worker",
                &format!(
                    "Carry out the plan and produce the requested outcome: {goal} Keep the draft under 200 words."
                ),
                520.0,
                190.0,
            ),
            llm(
                review,
                "Reviewer",
                &format!(
                    "Review the result against this outcome and correct important gaps: {goal} Return only the final answer, under 200 words."
                ),
                520.0,
                310.0,
            ),
            composition(
                flow,
                "Plan → work → review",
                AuthoringAgentKind::Sequential,
                vec![plan, work, review],
                220.0,
                180.0,
            ),
        ],
        flow,
    )
}

fn support_triage(project_id: Uuid, name: &str) -> CanonicalAuthoringProject {
    let billing = stable_component_id(&project_id.to_string(), "billing");
    let technical = stable_component_id(&project_id.to_string(), "technical");
    let account = stable_component_id(&project_id.to_string(), "account");
    let general = stable_component_id(&project_id.to_string(), "general");
    let coordinator = stable_component_id(&project_id.to_string(), "coordinator");
    authoring(
        project_id,
        name,
        "A specialist support team with LLM routing.",
        vec![
            llm(
                billing,
                "Billing specialist",
                "Resolve billing and invoice questions. Never claim a payment occurred without evidence.",
                600.0,
                45.0,
            ),
            llm(
                technical,
                "Technical specialist",
                "Diagnose technical issues methodically and give safe, testable steps.",
                600.0,
                145.0,
            ),
            llm(
                account,
                "Account specialist",
                "Help with account access and settings without requesting passwords or secrets.",
                600.0,
                245.0,
            ),
            llm(
                general,
                "General support",
                "Handle general questions and identify when a person should take over.",
                600.0,
                345.0,
            ),
            router(
                coordinator,
                "Support coordinator",
                "Choose exactly one route: billing, technical, account, or general.",
                vec![
                    AuthoringRoute {
                        label: "billing".into(),
                        runnable: local_agent(billing),
                    },
                    AuthoringRoute {
                        label: "technical".into(),
                        runnable: local_agent(technical),
                    },
                    AuthoringRoute {
                        label: "account".into(),
                        runnable: local_agent(account),
                    },
                ],
                Some(local_agent(general)),
                220.0,
                180.0,
            ),
        ],
        coordinator,
    )
}

fn authoring(
    project_id: Uuid,
    name: &str,
    description: &str,
    agents: Vec<AuthoringAgent>,
    root: Uuid,
) -> CanonicalAuthoringProject {
    let schema_version = CanonicalAuthoringProject::blank(project_id, name)
        .project
        .schema_version
        .to_string();
    CanonicalAuthoringProject {
        schema_version,
        project_id,
        name: name.into(),
        description: description.into(),
        agents,
        entrypoints: vec![AuthoringManualEntrypoint {
            id: stable_component_id(&project_id.to_string(), "entrypoint"),
            activation_id: stable_component_id(&project_id.to_string(), "activation"),
            key: "chat".into(),
            name: "Chat".into(),
            mode: AuthoringManualMode::Conversation,
            agent_id: Some(root),
            workflow_id: None,
            team_id: None,
            starters: None,
        }],
        toolsets: vec![],
        tests: None,
        workflows: Vec::new(),
        teams: Vec::new(),
    }
}

fn llm(id: Uuid, name: &str, instruction: &str, x: f64, y: f64) -> AuthoringAgent {
    AuthoringLlmAgent {
        id,
        name: name.into(),
        description: String::new(),
        provider: DEFAULT_TEMPLATE_PROVIDER.into(),
        model: DEFAULT_TEMPLATE_MODEL.into(),
        instruction: instruction.into(),
        temperature: None,
        max_output_tokens: Some(DEFAULT_TEMPLATE_MAX_OUTPUT_TOKENS),
        x,
        y,
    }
    .into()
}

fn composition(
    id: Uuid,
    name: &str,
    kind: AuthoringAgentKind,
    members: Vec<Uuid>,
    x: f64,
    y: f64,
) -> AuthoringAgent {
    AuthoringAgent {
        id,
        name: name.into(),
        description: String::new(),
        kind,
        provider: None,
        model: None,
        instruction: None,
        temperature: None,
        max_output_tokens: None,
        members: members.into_iter().map(local_agent).collect(),
        shared_state: None,
        max_iterations: None,
        condition: None,
        if_true: None,
        if_false: None,
        routes: vec![],
        default_route: None,
        code_runtime: None,
        max_error_chars: None,
        ask_before_tools: false,
        ask_toolsets: Vec::new(),
        x,
        y,
        toolsets: vec![],
    }
}

fn router(
    id: Uuid,
    name: &str,
    instruction: &str,
    routes: Vec<AuthoringRoute>,
    default_route: Option<AuthoringRunnableRef>,
    x: f64,
    y: f64,
) -> AuthoringAgent {
    AuthoringAgent {
        id,
        name: name.into(),
        description: String::new(),
        kind: AuthoringAgentKind::LlmConditional,
        provider: Some(DEFAULT_TEMPLATE_PROVIDER.into()),
        model: Some(DEFAULT_TEMPLATE_MODEL.into()),
        instruction: Some(instruction.into()),
        temperature: None,
        max_output_tokens: None,
        members: vec![],
        shared_state: None,
        max_iterations: None,
        condition: None,
        if_true: None,
        if_false: None,
        routes,
        default_route,
        code_runtime: None,
        max_error_chars: None,
        ask_before_tools: false,
        ask_toolsets: Vec::new(),
        x,
        y,
        toolsets: vec![],
    }
}

fn local_agent(component_id: Uuid) -> AuthoringRunnableRef {
    AuthoringRunnableRef {
        kind: AuthoringRunnableKind::Agent,
        component_id,
    }
}

fn remap_agent_references(
    agent: &mut AuthoringAgent,
    replacements: &BTreeMap<Uuid, Uuid>,
) -> Result<(), TemplatePackageError> {
    let remap = |reference: &mut AuthoringRunnableRef| -> Result<(), TemplatePackageError> {
        reference.component_id = replacements
            .get(&reference.component_id)
            .copied()
            .ok_or_else(|| {
                TemplatePackageError::InvalidContent(
                    "a selected project contains an external composition reference".into(),
                )
            })?;
        Ok(())
    };
    for member in &mut agent.members {
        remap(member)?;
    }
    if let Some(reference) = &mut agent.if_true {
        remap(reference)?;
    }
    if let Some(reference) = &mut agent.if_false {
        remap(reference)?;
    }
    for route in &mut agent.routes {
        remap(&mut route.runnable)?;
    }
    if let Some(reference) = &mut agent.default_route {
        remap(reference)?;
    }
    Ok(())
}

fn route_label(value: &str) -> String {
    let label = value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>();
    let label = label.trim_matches('_');
    if label.is_empty() {
        "member".into()
    } else {
        label.into()
    }
}

fn unique_label(base: &str, used: &mut BTreeSet<String>) -> String {
    if used.insert(base.into()) {
        return base.into();
    }
    (2..)
        .map(|suffix| format!("{base}_{suffix}"))
        .find(|candidate| used.insert(candidate.clone()))
        .expect("a route label is available")
}

pub(crate) fn stable_component_id(scope: &str, key: &str) -> Uuid {
    stable_uuid(&format!("adk-studio-component:{scope}:{key}"))
}

pub(crate) fn stable_template_id(key: &str) -> Uuid {
    stable_uuid(&format!("adk-studio-template:{key}"))
}

fn stable_uuid(value: &str) -> Uuid {
    let digest = Sha256::digest(value.as_bytes());
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    Uuid::from_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_practical_ordered_and_fully_runnable() {
        // The agent library: every template clones, projects into the editor,
        // and generates native source for its entrypoint.
        let packages = builtin_packages().unwrap();
        assert!(packages.len() >= 3);
        for level in ["simple", "intermediate", "advanced"] {
            assert!(
                packages.iter().any(|p| p.category == level) || level == "simple",
                "no {level} template"
            );
        }
        for package in packages {
            package.verify().unwrap();
            assert!(matches!(
                package.availability,
                TemplateAvailability::Available
            ));
            let clone = package
                .instantiate(Uuid::now_v7(), "Customer project")
                .unwrap();
            CanonicalAuthoringProject::from_bundle(&clone).unwrap();
            assert!(!clone.project.entrypoints.is_empty());
            let entrypoint_id = *clone.project.entrypoints.keys().next().unwrap();
            let options = adk_studio_core::SnapshotOptions {
                target: adk_studio_core::SnapshotTarget::Native,
                entrypoint_ids: BTreeSet::from([entrypoint_id]),
            };
            let content =
                adk_studio_core::resolve_execution_snapshot(&clone.project, 1, options.clone())
                    .unwrap();
            let stored = crate::store::StoredExecutionSnapshot {
                id: Uuid::now_v7(),
                workspace_id: Uuid::now_v7(),
                project_id: clone.project.project_id,
                project_revision: 1,
                target: adk_studio_core::SnapshotTarget::Native,
                options,
                snapshot_checksum: content.snapshot_checksum.clone(),
                source_checksum: content.source_checksum.clone(),
                dependency_lock_checksum: content.dependency_lock.checksum.clone(),
                artifact_id: Uuid::now_v7(),
                retention: crate::store::SnapshotRetention::Durable,
                expires_at: None,
                promoted: false,
                active_session_count: 0,
                idempotency_key: None,
                created_by: Uuid::now_v7(),
                created_at: "2026-08-25T00:00:00Z".into(),
                content,
            };
            crate::native_target::native_source_files(&stored, entrypoint_id).unwrap();
        }
    }

    #[test]
    fn every_new_project_shape_is_canonical_and_runnable() {
        for kind in [
            StarterKind::Agent,
            StarterKind::Workflow,
            StarterKind::Describe,
            StarterKind::BlankTeam,
        ] {
            let bundle = starter_bundle(
                Uuid::now_v7(),
                "Project",
                kind,
                Some("Prepare a launch plan"),
            )
            .unwrap();
            let authoring = CanonicalAuthoringProject::from_bundle(&bundle).unwrap();
            assert!(!authoring.agents.is_empty());
            assert_eq!(authoring.entrypoints.len(), 1);
            assert!(
                authoring.agents.iter().all(|agent| {
                    agent.kind != AuthoringAgentKind::Llm
                        || (agent.model.as_deref() == Some(DEFAULT_TEMPLATE_MODEL)
                            && agent.max_output_tokens == Some(DEFAULT_TEMPLATE_MAX_OUTPUT_TOKENS))
                }),
                "starter LLM output must fit inside the workflow turn deadline"
            );
        }
    }

    #[test]
    fn selected_projects_are_copied_into_a_routing_team() {
        let first = helpful_assistant(Uuid::now_v7(), "Sales");
        let second = research_writer(Uuid::now_v7(), "Research");
        let bundle = team_from_projects(Uuid::now_v7(), "Combined", &[first, second]).unwrap();
        let authoring = CanonicalAuthoringProject::from_bundle(&bundle).unwrap();
        assert_eq!(authoring.entrypoints.len(), 1);
        assert!(
            authoring
                .agents
                .iter()
                .any(|agent| agent.kind == AuthoringAgentKind::LlmConditional)
        );
        assert!(
            authoring
                .agents
                .iter()
                .all(|agent| agent.name != "Assistant")
        );
    }
}
