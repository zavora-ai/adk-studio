use super::*;

/// Preview conversion of an ADK Studio v1 JSON document without writing it.
pub fn preview_v1(source: &str, options: &ImportOptions) -> Result<ImportPreview, ImportError> {
    let value: Value = serde_json::from_str(source)?;
    let object = value
        .as_object()
        .ok_or_else(|| ImportError::InvalidShape("v1 project must be a JSON object".into()))?;
    let version = object
        .get("version")
        .and_then(Value::as_str)
        .ok_or_else(|| ImportError::InvalidShape("v1 project has no string `version`".into()))?;
    // The legacy crate wrote both 1.x templates and 2.x project documents with
    // the same singular-workflow/agent-map shape. `studio-next` is 3.x.
    if !(version.starts_with('1') || version.starts_with('2')) {
        return Err(ImportError::InvalidShape(format!(
            "expected Studio v1, received version `{version}`"
        )));
    }

    let project_id = source_project_id(&value, ImportSourceKind::StudioV1);
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Imported Studio project")
        .to_string();
    let mut report = ReportBuilder::new(
        ImportSourceKind::StudioV1,
        version.to_string(),
        value.clone(),
    );
    report.mapped("$.version", "$.project.schema_version");
    report.mapped("$.id", "$.project.project_id");
    report.mapped("$.name", "$.project.name");

    let mut document = StudioProjectDocument::new(project_id, name);
    if let Some(description) = object.get("description").and_then(Value::as_str) {
        document.description = description.to_string();
        report.mapped("$.description", "$.project.description");
    }
    let mut layout = empty_layout(project_id);

    import_settings(
        object.get("settings"),
        &mut document,
        &mut layout,
        &mut report,
    );
    let tool_ids = import_tools(object.get("tools"), project_id, &mut document, &mut report);
    let agent_ids = import_agents(
        object.get("agents"),
        project_id,
        &tool_ids,
        &mut document,
        &mut report,
    );
    let workflow_id = import_workflow(
        object.get("workflow"),
        object.get("agents"),
        project_id,
        &agent_ids,
        &mut document,
        &mut layout,
        &mut report,
    );

    let activation = manual_activation(project_id, "main");
    let entrypoint = default_entrypoint(
        project_id,
        "main",
        "Main".into(),
        RunnableRef::Workflow(ComponentSourceRef::Local {
            component_id: workflow_id,
        }),
        vec![activation],
    );
    document.entrypoints.insert(entrypoint.id, entrypoint);
    report.transformed(
        "$.workflow.type",
        "$.project.entrypoints",
        "the v1 editor's implicit manual run surface became an explicit manual entrypoint activation",
    );

    if object.get("actionNodes").is_some_and(is_empty_container) {
        report.transformed(
            "$.actionNodes",
            "$.project.workflows",
            "the empty legacy action-node registry has no executable content",
        );
    }

    let bundle = StudioProjectBundle {
        project: document,
        layout,
    };
    let final_report = report.finish(options, &bundle);
    Ok(ImportPreview {
        bundle,
        report: final_report,
    })
}

fn import_settings(
    settings: Option<&Value>,
    document: &mut StudioProjectDocument,
    layout: &mut ProjectLayoutDocument,
    report: &mut ReportBuilder,
) {
    let Some(settings) = settings.and_then(Value::as_object) else {
        return;
    };
    for source_key in ["default_model", "defaultModel"] {
        if let Some(model) = settings.get(source_key).and_then(Value::as_str) {
            let requirement = model_requirement(model);
            ensure_model_credential(document, &requirement);
            document.settings.default_model = Some(requirement);
            report.mapped(
                format!("$.settings.{source_key}"),
                "$.project.settings.default_model",
            );
        }
    }

    let layout_keys = [
        "layoutMode",
        "layoutDirection",
        "showMinimap",
        "showTimeline",
        "consolePosition",
        "showDataFlowOverlay",
    ];
    let mut legacy_layout = serde_json::Map::new();
    for key in layout_keys {
        if let Some(value) = settings.get(key) {
            legacy_layout.insert(key.to_string(), value.clone());
            report.transformed(
                format!("$.settings.{key}"),
                "$.layout.extensions.legacy.studio_v1",
                "presentation preference moved out of executable project semantics",
            );
        }
    }
    if !legacy_layout.is_empty() {
        layout
            .extensions
            .insert("legacy.studio_v1".into(), Value::Object(legacy_layout));
    }

    if let Some(env) = settings.get("envVars") {
        report.blocker(
            "migration.plaintext_credentials",
            "$.settings.envVars",
            "v1 embeds environment values; create credential requirements and bind values through the vault after import",
        );
        if env.as_object().is_some_and(|values| values.is_empty()) {
            report.warning(
                "migration.empty_legacy_environment",
                "$.settings.envVars",
                "the legacy environment map is empty",
            );
        }
    }
}

fn import_tools(
    tools: Option<&Value>,
    project_id: Uuid,
    document: &mut StudioProjectDocument,
    report: &mut ReportBuilder,
) -> BTreeMap<String, Uuid> {
    let mut ids = BTreeMap::new();
    let Some(tools) = tools.and_then(Value::as_object) else {
        return ids;
    };
    if tools.is_empty() {
        report.mapped("$.tools", "$.project.tools");
    }
    for (key, tool) in tools {
        let path = format!("$.tools.{key}");
        let Some(tool_object) = tool.as_object() else {
            report.blocker(
                "migration.tool_shape_invalid",
                path,
                "tool definition is not an object",
            );
            continue;
        };
        let kind = tool_object
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("");
        if kind != "builtin" || key != "google_search" {
            report.blocker(
                "migration.tool_adapter_unresolved",
                path,
                format!("v1 tool `{key}` requires a reviewed canonical adapter"),
            );
            continue;
        }
        let id = deterministic_id(project_id, "tool", key);
        let stable_key = match StableKey::new(key.clone()) {
            Ok(key) => key,
            Err(reason) => {
                report.blocker("migration.invalid_key", format!("{path}.key"), reason);
                continue;
            }
        };
        document.tools.insert(
            id,
            ToolDefinition {
                id,
                key: stable_key,
                name: "Google Search".into(),
                description: tool_object
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("Search the web")
                    .to_string(),
                input_schema: serde_json::json!({
                    "type": "object",
                    "properties": { "query": { "type": "string" } },
                    "required": ["query"]
                }),
                output_schema: None,
                spec: ToolSpec::Builtin {
                    adapter: StableKey::new("google_search").expect("static key"),
                    config: BTreeMap::new(),
                },
                credential_requirements: vec![],
                annotations: BTreeMap::new(),
            },
        );
        ids.insert(key.clone(), id);
        report.mapped(format!("{path}.type"), format!("$.project.tools.{id}.spec"));
        if tool_object.get("description").is_some() {
            report.mapped(
                format!("{path}.description"),
                format!("$.project.tools.{id}.description"),
            );
        }
    }
    ids
}

fn import_agents(
    agents: Option<&Value>,
    project_id: Uuid,
    tool_ids: &BTreeMap<String, Uuid>,
    document: &mut StudioProjectDocument,
    report: &mut ReportBuilder,
) -> BTreeMap<String, Uuid> {
    let Some(agents) = agents.and_then(Value::as_object) else {
        return BTreeMap::new();
    };
    let ids: BTreeMap<String, Uuid> = agents
        .keys()
        .map(|key| (key.clone(), deterministic_id(project_id, "agent", key)))
        .collect();

    for (source_key, value) in agents {
        let path = format!("$.agents.{source_key}");
        let Some(agent) = value.as_object() else {
            report.blocker(
                "migration.agent_shape_invalid",
                path,
                "agent definition is not an object",
            );
            continue;
        };
        let kind = agent.get("type").and_then(Value::as_str).unwrap_or("");
        let id = ids[source_key];
        let spec = match kind {
            "llm" => import_llm_agent(agent, &path, tool_ids, &ids, document, report),
            "sequential" | "parallel" | "loop" => {
                import_composite_agent(kind, agent, &path, &ids, report)
            }
            "router" => import_router_agent(agent, &path, &ids, document, report),
            "graph" => {
                report.transformed(
                    format!("{path}.type"),
                    "$.project.workflows.main",
                    "graph is a WorkflowDefinition, not a fictional canonical agent kind",
                );
                None
            }
            "tool" => {
                report.blocker(
                    "migration.tool_agent_requires_adapter",
                    path.clone(),
                    "a v1 tool agent must resolve to a concrete tool/action adapter; it cannot become a canonical agent",
                );
                None
            }
            "custom" => {
                report.blocker(
                    "migration.custom_agent_source_missing",
                    path.clone(),
                    "the v1 custom agent has no versioned source artifact or handler export",
                );
                None
            }
            other => {
                report.blocker(
                    "migration.agent_kind_unknown",
                    path.clone(),
                    format!("agent kind `{other}` has no canonical mapping"),
                );
                None
            }
        };
        let Some(spec) = spec else {
            continue;
        };
        report.mapped(
            format!("{path}.type"),
            format!("$.project.agents.{id}.spec.kind"),
        );
        document.agents.insert(
            id,
            AgentDefinition {
                id,
                name: source_key.clone(),
                description: String::new(),
                interface: AgentInterfaceContract::default(),
                spec,
                skills: SkillPolicy::default(),
                hooks: AgentHooks::default(),
                execution_requirements: AgentExecutionRequirements::default(),
                annotations: BTreeMap::from([("legacy.key".into(), source_key.clone())]),
            },
        );
    }
    ids
}

fn import_llm_agent(
    agent: &serde_json::Map<String, Value>,
    path: &str,
    tool_ids: &BTreeMap<String, Uuid>,
    agent_ids: &BTreeMap<String, Uuid>,
    document: &mut StudioProjectDocument,
    report: &mut ReportBuilder,
) -> Option<AgentSpec> {
    let model_name = agent.get("model")?.as_str()?.to_string();
    let instruction = agent
        .get("instruction")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let model = model_requirement(&model_name);
    ensure_model_credential(document, &model);
    let mut core = default_model_core(model, instruction);
    report.mapped(
        format!("{path}.model"),
        "$.project.agents.*.spec.config.core.model",
    );
    report.mapped(
        format!("{path}.instruction"),
        "$.project.agents.*.spec.config.core.prompt.instruction",
    );

    if let Some(tools) = agent.get("tools").and_then(Value::as_array) {
        for (index, tool) in tools.iter().enumerate() {
            let Some(key) = tool.as_str() else {
                report.blocker(
                    "migration.tool_reference_invalid",
                    format!("{path}.tools.{index}"),
                    "tool reference is not a string",
                );
                continue;
            };
            if let Some(id) = tool_ids.get(key) {
                core.tools.push(ToolRef {
                    tool_id: *id,
                    source: None,
                });
                report.mapped(
                    format!("{path}.tools.{index}"),
                    "$.project.agents.*.spec.config.core.tools",
                );
            } else {
                report.blocker(
                    "migration.tool_reference_unresolved",
                    format!("{path}.tools.{index}"),
                    format!("tool `{key}` did not produce a canonical tool"),
                );
            }
        }
        if tools.is_empty() {
            report.mapped(
                format!("{path}.tools"),
                "$.project.agents.*.spec.config.core.tools",
            );
        }
    }
    if let Some(children) = agent.get("sub_agents").and_then(Value::as_array) {
        for (index, child) in children.iter().enumerate() {
            let Some(key) = child.as_str() else {
                continue;
            };
            if let Some(id) = agent_ids.get(key) {
                core.delegates
                    .push(RunnableRef::Agent(ComponentSourceRef::Local {
                        component_id: *id,
                    }));
                report.mapped(
                    format!("{path}.sub_agents.{index}"),
                    "$.project.agents.*.spec.config.core.delegates",
                );
            }
        }
        if children.is_empty() {
            report.mapped(
                format!("{path}.sub_agents"),
                "$.project.agents.*.spec.config.core.delegates",
            );
        }
    }
    if let Some(value) = agent.get("temperature").and_then(Value::as_f64) {
        core.generation.temperature = Some(value as f32);
        report.mapped(
            format!("{path}.temperature"),
            "$.project.agents.*.spec.config.core.generation.temperature",
        );
    }
    if let Some(value) = agent.get("top_p").and_then(Value::as_f64) {
        core.generation.top_p = Some(value as f32);
        report.mapped(
            format!("{path}.top_p"),
            "$.project.agents.*.spec.config.core.generation.top_p",
        );
    }
    if let Some(value) = agent.get("top_k").and_then(Value::as_u64) {
        core.generation.top_k = Some(value as u32);
        report.mapped(
            format!("{path}.top_k"),
            "$.project.agents.*.spec.config.core.generation.top_k",
        );
    }
    if let Some(value) = agent.get("max_output_tokens").and_then(Value::as_u64) {
        core.generation.max_output_tokens = Some(value as u32);
        report.mapped(
            format!("{path}.max_output_tokens"),
            "$.project.agents.*.spec.config.core.generation.max_output_tokens",
        );
    }
    if let Some(value) = agent.get("max_llm_iterations").and_then(Value::as_u64) {
        core.limits.max_iterations = value as u32;
        report.mapped(
            format!("{path}.max_llm_iterations"),
            "$.project.agents.*.spec.config.core.limits.max_iterations",
        );
    }
    if let Some(value) = agent.get("tool_timeout_secs").and_then(Value::as_u64) {
        core.limits.tool_timeout = DurationSpec {
            millis: value * 1_000,
        };
        report.transformed(
            format!("{path}.tool_timeout_secs"),
            "$.project.agents.*.spec.config.core.limits.tool_timeout.millis",
            "seconds converted to milliseconds",
        );
    }
    if let Some(value) = agent.get("tool_retry_budget").and_then(Value::as_u64) {
        core.tool_reliability.default_retry.max_attempts = value as u32 + 1;
        report.transformed(
            format!("{path}.tool_retry_budget"),
            "$.project.agents.*.spec.config.core.tool_reliability.default_retry.max_attempts",
            "retry budget converted to total attempts",
        );
    }
    if let Some(value) = agent
        .get("circuit_breaker_threshold")
        .and_then(Value::as_u64)
    {
        core.tool_reliability.circuit_breaker_threshold = Some(value as u32);
        report.mapped(
            format!("{path}.circuit_breaker_threshold"),
            "$.project.agents.*.spec.config.core.tool_reliability.circuit_breaker_threshold",
        );
    }
    if let Some(values) = agent
        .get("tools_requiring_confirmation")
        .and_then(Value::as_array)
    {
        let selected = values
            .iter()
            .filter_map(Value::as_str)
            .filter_map(|key| tool_ids.get(key).copied())
            .collect();
        core.tool_reliability.confirmation = ConfirmationPolicy::Selected(selected);
        report.mapped(
            format!("{path}.tools_requiring_confirmation"),
            "$.project.agents.*.spec.config.core.tool_reliability.confirmation",
        );
    }
    let strategy = match agent
        .get("tool_execution_strategy")
        .and_then(Value::as_str)
        .unwrap_or("auto")
    {
        "sequential" => ToolExecutionStrategy::Sequential,
        "parallel" => ToolExecutionStrategy::Parallel,
        _ => ToolExecutionStrategy::Auto,
    };
    if agent.get("tool_execution_strategy").is_some() {
        report.mapped(
            format!("{path}.tool_execution_strategy"),
            "$.project.agents.*.spec.config.tool_execution_strategy",
        );
    }
    Some(AgentSpec::Llm(LlmAgentSpec {
        core,
        tool_execution_strategy: strategy,
        sandbox: None,
    }))
}

fn import_composite_agent(
    kind: &str,
    agent: &serde_json::Map<String, Value>,
    path: &str,
    agent_ids: &BTreeMap<String, Uuid>,
    report: &mut ReportBuilder,
) -> Option<AgentSpec> {
    let children = agent.get("sub_agents")?.as_array()?;
    let members = children
        .iter()
        .enumerate()
        .filter_map(|(index, child)| {
            let key = child.as_str()?;
            let id = agent_ids.get(key)?;
            report.mapped(
                format!("{path}.sub_agents.{index}"),
                "$.project.agents.*.spec.config.members",
            );
            Some(RunnableRef::Agent(ComponentSourceRef::Local {
                component_id: *id,
            }))
        })
        .collect();
    match kind {
        "sequential" => Some(AgentSpec::Sequential(SequentialAgentSpec { members })),
        "parallel" => Some(AgentSpec::Parallel(ParallelAgentSpec {
            members,
            shared_state: SharedStatePolicy::Isolated,
        })),
        "loop" => {
            let maximum = agent
                .get("max_iterations")
                .and_then(Value::as_u64)
                .unwrap_or(10) as u32;
            if agent.get("max_iterations").is_some() {
                report.mapped(
                    format!("{path}.max_iterations"),
                    "$.project.agents.*.spec.config.max_iterations",
                );
            }
            Some(AgentSpec::Loop(LoopAgentSpec {
                members,
                max_iterations: maximum,
            }))
        }
        _ => None,
    }
}

fn import_router_agent(
    agent: &serde_json::Map<String, Value>,
    path: &str,
    agent_ids: &BTreeMap<String, Uuid>,
    document: &mut StudioProjectDocument,
    report: &mut ReportBuilder,
) -> Option<AgentSpec> {
    let model_name = agent.get("model")?.as_str()?;
    let model = model_requirement(model_name);
    ensure_model_credential(document, &model);
    report.mapped(
        format!("{path}.model"),
        "$.project.agents.*.spec.config.model",
    );
    let mut routes = BTreeMap::new();
    for (index, route) in agent.get("routes")?.as_array()?.iter().enumerate() {
        let condition = route.get("condition")?.as_str()?.to_string();
        let target = route.get("target")?.as_str()?;
        let Some(target_id) = agent_ids.get(target).copied() else {
            report.blocker(
                "migration.router_target_unresolved",
                format!("{path}.routes.{index}.target"),
                format!("router target `{target}` does not name a v1 agent"),
            );
            continue;
        };
        if routes.contains_key(&condition) {
            report.blocker(
                "migration.router_condition_duplicate",
                format!("{path}.routes.{index}.condition"),
                format!("router condition `{condition}` is duplicated"),
            );
            continue;
        }
        routes.insert(
            condition,
            RunnableRef::Agent(ComponentSourceRef::Local {
                component_id: target_id,
            }),
        );
        report.transformed(
            format!("{path}.routes.{index}"),
            "$.project.agents.*.spec.config.routes",
            "v1 route condition became the classifier label retained in the routing instruction",
        );
    }
    if routes.is_empty() {
        report.blocker(
            "migration.router_routes_missing",
            format!("{path}.routes"),
            "a model-driven v1 router requires at least one resolvable route",
        );
    }
    let instruction = if let Some(instruction) = agent.get("instruction").and_then(Value::as_str) {
        report.mapped(
            format!("{path}.instruction"),
            "$.project.agents.*.spec.config.instruction",
        );
        instruction.to_string()
    } else {
        let labels = routes
            .keys()
            .map(|condition| format!("- {condition}"))
            .collect::<Vec<_>>()
            .join("\n");
        format!("Select exactly one of these source routing conditions:\n{labels}")
    };
    Some(AgentSpec::LlmConditional(LlmConditionalAgentSpec {
        model,
        instruction: InstructionBinding::Static(instruction),
        routes,
        default_route: None,
    }))
}

fn import_workflow(
    workflow: Option<&Value>,
    source_agents: Option<&Value>,
    project_id: Uuid,
    agent_ids: &BTreeMap<String, Uuid>,
    document: &mut StudioProjectDocument,
    layout: &mut ProjectLayoutDocument,
    report: &mut ReportBuilder,
) -> Uuid {
    let workflow_id = deterministic_id(project_id, "workflow", "main");
    let mut nodes = BTreeMap::new();
    let mut node_ids = BTreeMap::new();
    let mut router_keys = BTreeSet::new();
    let mut router_targets = BTreeSet::new();
    let mut nested_agents = BTreeSet::new();
    if let Some(agents) = source_agents.and_then(Value::as_object) {
        for (key, source) in agents {
            let Some(source) = source.as_object() else {
                continue;
            };
            if source.get("type").and_then(Value::as_str) == Some("router") {
                router_keys.insert(key.clone());
                if let Some(routes) = source.get("routes").and_then(Value::as_array) {
                    router_targets.extend(routes.iter().filter_map(|route| {
                        route
                            .get("target")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    }));
                }
            }
            if let Some(children) = source.get("sub_agents").and_then(Value::as_array) {
                nested_agents.extend(
                    children
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string),
                );
            }
        }
    }
    if let Some(agents) = source_agents.and_then(Value::as_object) {
        for (index, (key, source)) in agents.iter().enumerate() {
            if nested_agents.contains(key) || router_targets.contains(key) {
                continue;
            }
            let Some(agent_id) = agent_ids
                .get(key)
                .filter(|id| document.agents.contains_key(id))
            else {
                continue;
            };
            let node_id = deterministic_id(project_id, "workflow-node", key);
            node_ids.insert(key.clone(), node_id);
            let runtime_name = match StableKey::new(key.clone()) {
                Ok(key) => key,
                Err(reason) => {
                    report.blocker("migration.invalid_key", format!("$.agents.{key}"), reason);
                    StableKey::new(format!("node_{index}")).expect("fallback key")
                }
            };
            nodes.insert(
                node_id,
                WorkflowNode {
                    id: node_id,
                    runtime_name,
                    name: key.clone(),
                    spec: WorkflowNodeSpec::Agent(AgentNodeSpec {
                        agent: RunnableRef::Agent(ComponentSourceRef::Local {
                            component_id: *agent_id,
                        }),
                        input_mapping: BTreeMap::new(),
                        output_mapping: BTreeMap::new(),
                    }),
                    graph_policy: NodeGraphPolicy::default(),
                    ports: NodePortContract::default(),
                    annotations: BTreeMap::new(),
                },
            );
            if let Some(position) = source.get("position").and_then(Value::as_object) {
                let x = position
                    .get("x")
                    .and_then(Value::as_f64)
                    .unwrap_or_default();
                let y = position
                    .get("y")
                    .and_then(Value::as_f64)
                    .unwrap_or_default();
                layout
                    .canvases
                    .entry(workflow_id)
                    .or_default()
                    .nodes
                    .insert(
                        node_id,
                        NodeLayout {
                            x,
                            y,
                            width: None,
                            height: None,
                            collapsed: false,
                        },
                    );
                report.transformed(
                    format!("$.agents.{key}.position"),
                    format!("$.layout.canvases.{workflow_id}.nodes.{node_id}"),
                    "canvas position moved out of executable semantics",
                );
            }
        }
    }

    let mut edges = Vec::new();
    if let Some(workflow) = workflow.and_then(Value::as_object)
        && let Some(source_edges) = workflow.get("edges").and_then(Value::as_array)
    {
        for (index, edge) in source_edges.iter().enumerate() {
            let from = edge.get("from").and_then(Value::as_str).unwrap_or("");
            let to = edge.get("to").and_then(Value::as_str).unwrap_or("");
            let path = format!("$.workflow.edges.{index}");
            if router_keys.contains(from) {
                report.transformed(
                    path,
                    "$.project.workflows.*.spec.config.edges",
                    "the legacy LlmConditionalAgent executes its selected target internally; the outer router branch was replaced by one router-to-END edge",
                );
                continue;
            }
            if router_targets.contains(from) || (router_targets.contains(to) && from != "START") {
                report.transformed(
                    path,
                    "$.project.agents.*.spec.config.routes",
                    "router-target graph edges were internal implementation detail of the legacy LlmConditionalAgent",
                );
                continue;
            }
            if from == "START" {
                if let Some(target) = node_ids.get(to) {
                    edges.push(WorkflowEdge::Entry {
                        targets: vec![*target],
                    });
                } else {
                    report.blocker(
                        "migration.workflow_target_unresolved",
                        format!("{path}.to"),
                        format!("workflow entry target `{to}` is not an executable outer node"),
                    );
                }
            } else if let Some(source) = node_ids.get(from) {
                let target = if to == "END" {
                    Some(WorkflowTarget::End)
                } else {
                    node_ids.get(to).copied().map(WorkflowTarget::Node)
                };
                if let Some(target) = target {
                    if let Some(condition) = edge.get("condition").and_then(Value::as_str) {
                        edges.push(WorkflowEdge::Conditional {
                            source: *source,
                            router: RouterSpec::Expression {
                                expression: condition.to_string(),
                            },
                            routes: BTreeMap::from([(condition.to_string(), target)]),
                        });
                        report.transformed(
                            format!("{path}.condition"),
                            "$.project.workflows.*.spec.config.edges.router",
                            "edge condition became an explicit canonical router expression",
                        );
                    } else {
                        edges.push(WorkflowEdge::Direct {
                            source: *source,
                            target,
                        });
                    }
                } else {
                    report.blocker(
                        "migration.workflow_target_unresolved",
                        format!("{path}.to"),
                        format!("workflow target `{to}` is not an executable outer node"),
                    );
                }
            } else {
                report.blocker(
                    "migration.workflow_source_unresolved",
                    format!("{path}.from"),
                    format!("workflow source `{from}` is not an executable outer node"),
                );
            }
            report.mapped(
                format!("{path}.from"),
                "$.project.workflows.*.spec.config.edges",
            );
            report.mapped(
                format!("{path}.to"),
                "$.project.workflows.*.spec.config.edges",
            );
        }
        if source_edges.is_empty() {
            report.mapped(
                "$.workflow.edges",
                "$.project.workflows.*.spec.config.edges",
            );
        }
    }

    for router_key in router_keys {
        if let Some(source) = node_ids.get(&router_key) {
            edges.push(WorkflowEdge::Direct {
                source: *source,
                target: WorkflowTarget::End,
            });
            report.transformed(
                format!("$.agents.{router_key}.routes"),
                "$.project.workflows.*.spec.config.edges",
                "legacy model-driven router completion became one explicit outer router-to-END edge",
            );
        }
    }

    document.workflows.insert(
        workflow_id,
        WorkflowDefinition {
            id: workflow_id,
            name: "Main".into(),
            description: String::new(),
            interface: WorkflowInterfaceContract::default(),
            spec: WorkflowSpec::Declarative(DeclarativeGraphSpec {
                state: WorkflowStateSchema::default(),
                nodes,
                edges,
                execution: GraphExecutionPolicy {
                    strict_channels: false,
                    recursion_limit: 25,
                    max_parallel_nodes: 16,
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
    workflow_id
}

fn is_empty_container(value: &Value) -> bool {
    value.as_object().is_some_and(|values| values.is_empty())
        || value.as_array().is_some_and(|values| values.is_empty())
}
