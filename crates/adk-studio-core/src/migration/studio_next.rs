use super::*;

/// Preview conversion of the `adk-studio-next` v3 prototype without writing it.
pub fn preview_studio_next(
    source: &str,
    options: &ImportOptions,
) -> Result<ImportPreview, ImportError> {
    let value: Value = serde_json::from_str(source)?;
    let object = value.as_object().ok_or_else(|| {
        ImportError::InvalidShape("studio-next project must be a JSON object".into())
    })?;
    let version = object
        .get("version")
        .and_then(Value::as_str)
        .ok_or_else(|| ImportError::InvalidShape("studio-next project has no version".into()))?;
    if !version.starts_with('3') {
        return Err(ImportError::InvalidShape(format!(
            "expected studio-next v3, received `{version}`"
        )));
    }
    let project_id = source_project_id(&value, ImportSourceKind::StudioNext);
    let mut report = ReportBuilder::new(
        ImportSourceKind::StudioNext,
        version.to_string(),
        value.clone(),
    );
    let mut document = StudioProjectDocument::new(
        project_id,
        object
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Imported studio-next project"),
    );
    let mut layout = empty_layout(project_id);
    report.mapped("$.version", "$.project.schema_version");
    report.mapped("$.id", "$.project.project_id");
    report.mapped("$.name", "$.project.name");
    if let Some(description) = object.get("description").and_then(Value::as_str) {
        document.description = description.into();
        report.mapped("$.description", "$.project.description");
    }
    if let Some(runtime) = object.get("runtime").and_then(Value::as_str) {
        document.settings.default_runtime_target = StableKey::new(match runtime {
            "managed" => "managed",
            _ => "native",
        })
        .expect("static runtime key");
        report.transformed(
            "$.runtime",
            "$.project.settings.default_runtime_target",
            "the prototype graph target is named `native` in the progressive target model",
        );
    }
    if object.get("provider").is_some() {
        report.transformed(
            "$.provider",
            "$.project.agents.*.spec.config.core.model.provider",
            "the project provider default was applied to each imported model requirement",
        );
    }

    import_services(
        object.get("services"),
        project_id,
        &mut document,
        &mut report,
    );
    let workflow_ids: BTreeMap<String, Uuid> = object
        .get("workflows")
        .and_then(Value::as_object)
        .map(|workflows| {
            workflows
                .keys()
                .map(|key| (key.clone(), deterministic_id(project_id, "workflow", key)))
                .collect()
        })
        .unwrap_or_default();
    let mut workflow_entrypoints = Vec::new();
    import_workflows(
        object.get("workflows"),
        object.get("provider").and_then(Value::as_str),
        project_id,
        &workflow_ids,
        &mut document,
        &mut layout,
        &mut workflow_entrypoints,
        &mut report,
    );
    for entrypoint in workflow_entrypoints {
        document.entrypoints.insert(entrypoint.id, entrypoint);
    }
    import_team(
        object.get("team"),
        project_id,
        &workflow_ids,
        &mut document,
        &mut layout,
        &mut report,
    );
    import_cases(object.get("cases"), project_id, &mut document, &mut report);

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

fn import_services(
    services: Option<&Value>,
    project_id: Uuid,
    document: &mut StudioProjectDocument,
    report: &mut ReportBuilder,
) {
    let Some(services) = services.and_then(Value::as_object) else {
        return;
    };
    if services.is_empty() {
        report.mapped("$.services", "$.project.service_requirements");
    }
    if let Some(value) = services.get("artifact") {
        if value.as_str() == Some("none") || value.is_null() {
            report.mapped("$.services.artifact", "$.project.service_requirements");
        } else {
            document.service_requirements.insert(
                StableKey::new("artifact").expect("static key"),
                ServiceRequirement::Artifact {
                    durable: value.as_str() != Some("in_memory"),
                },
            );
            report.transformed(
                "$.services.artifact",
                "$.project.service_requirements.artifact",
                "prototype backend selection became a target-bound durability requirement",
            );
        }
    }
    if let Some(value) = services.get("memory") {
        if value.as_str() == Some("none") || value.is_null() {
            report.mapped("$.services.memory", "$.project.service_requirements");
        } else {
            document.service_requirements.insert(
                StableKey::new("memory").expect("static key"),
                ServiceRequirement::Memory {
                    durable: value.as_str() != Some("in_memory"),
                },
            );
            report.transformed(
                "$.services.memory",
                "$.project.service_requirements.memory",
                "prototype backend selection became a target-bound durability requirement",
            );
        }
    }
    if let Some(rag) = services.get("rag") {
        if rag.is_null() {
            report.mapped("$.services.rag", "$.project.retrieval_pipelines");
            return import_telemetry(services, document, report);
        }
        let pipeline_id = deterministic_id(project_id, "retrieval", "rag");
        let model = ModelRequirement {
            provider: StableKey::new(
                rag.get("embedder")
                    .and_then(Value::as_str)
                    .map(|value| if value == "open_ai" { "openai" } else { value })
                    .unwrap_or("openai"),
            )
            .unwrap_or_else(|_| StableKey::new("openai").expect("static key")),
            model: "environment-default-embedding-model".into(),
            credential: None,
        };
        document.retrieval_pipelines.insert(
            pipeline_id,
            RetrievalPipelineDefinition {
                id: pipeline_id,
                name: "RAG".into(),
                index_service: StableKey::new("retrieval").expect("static key"),
                embedding_model: model,
                chunking: rag
                    .get("config")
                    .and_then(Value::as_object)
                    .map(|config| {
                        config
                            .iter()
                            .filter(|(key, _)| key.starts_with("chunk_"))
                            .map(|(key, value)| (key.clone(), value.clone()))
                            .collect()
                    })
                    .unwrap_or_default(),
                query: rag
                    .get("config")
                    .and_then(Value::as_object)
                    .map(|config| {
                        config
                            .iter()
                            .filter(|(key, _)| !key.starts_with("chunk_"))
                            .map(|(key, value)| (key.clone(), value.clone()))
                            .collect()
                    })
                    .unwrap_or_default(),
            },
        );
        document.service_requirements.insert(
            StableKey::new("retrieval").expect("static key"),
            ServiceRequirement::Retrieval { pipeline_id },
        );
        report.transformed(
            "$.services.rag",
            "$.project.retrieval_pipelines",
            "prototype RAG service became a retrieval pipeline plus a target-bound service requirement",
        );
    }
    import_telemetry(services, document, report);
}

fn import_telemetry(
    services: &serde_json::Map<String, Value>,
    document: &mut StudioProjectDocument,
    report: &mut ReportBuilder,
) {
    if let Some(telemetry) = services.get("telemetry") {
        if telemetry.is_null() {
            report.mapped("$.services.telemetry", "$.project.service_requirements");
            return;
        }
        document.service_requirements.insert(
            StableKey::new("telemetry").expect("static key"),
            ServiceRequirement::Telemetry {
                signals: BTreeSet::from(["traces".into()]),
            },
        );
        report.blocker(
            "migration.environment_binding_in_project",
            "$.services.telemetry",
            "the prototype stores an OTLP endpoint in project JSON; select a telemetry service binding after import",
        );
        if telemetry.as_object().is_some_and(|value| value.is_empty()) {
            report.mapped(
                "$.services.telemetry",
                "$.project.service_requirements.telemetry",
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn import_workflows(
    workflows: Option<&Value>,
    project_provider: Option<&str>,
    project_id: Uuid,
    workflow_ids: &BTreeMap<String, Uuid>,
    document: &mut StudioProjectDocument,
    layout: &mut ProjectLayoutDocument,
    entrypoints: &mut Vec<EntrypointDefinition>,
    report: &mut ReportBuilder,
) {
    let Some(workflows) = workflows.and_then(Value::as_object) else {
        return;
    };
    for (workflow_key, source) in workflows {
        let Some(source) = source.as_object() else {
            report.blocker(
                "migration.workflow_shape_invalid",
                format!("$.workflows.{workflow_key}"),
                "workflow is not an object",
            );
            continue;
        };
        let workflow_id = workflow_ids[workflow_key];
        let prefix = format!("$.workflows.{workflow_key}");
        let mut nodes = BTreeMap::new();
        let mut node_ids = BTreeMap::new();
        let mut omitted = BTreeSet::new();
        let mut activations = Vec::new();
        let mut canvas = CanvasLayout::default();
        let source_nodes = source
            .get("nodes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        for (index, node) in source_nodes.iter().enumerate() {
            let Some(node_object) = node.as_object() else {
                continue;
            };
            let source_node_id = node_object
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let node_path = format!("{prefix}.nodes.{index}");
            let kind = node_object
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("");
            if matches!(kind, "start" | "end") {
                omitted.insert(source_node_id.to_string());
                report.transformed(
                    node_path,
                    format!("$.project.workflows.{workflow_id}.spec.config.edges"),
                    "START/END are canonical edge sentinels, not executable nodes",
                );
                continue;
            }
            if kind == "trigger" {
                omitted.insert(source_node_id.to_string());
                let mode = node_object
                    .get("mode")
                    .and_then(Value::as_str)
                    .unwrap_or("manual");
                let activation = ActivationDefinition {
                    id: deterministic_id(
                        project_id,
                        "activation",
                        &format!("{workflow_key}:{source_node_id}"),
                    ),
                    key: StableKey::new(format!("{mode}_{index}"))
                        .unwrap_or_else(|_| StableKey::new("manual").expect("static key")),
                    kind: if mode == "manual" {
                        ActivationKind::Manual {
                            mode: ManualMode::Conversation,
                        }
                    } else {
                        report.blocker(
                            "migration.trigger_mode_unresolved",
                            node_path.clone(),
                            format!(
                                "visual trigger mode `{mode}` needs a typed activation adapter"
                            ),
                        );
                        ActivationKind::Manual {
                            mode: ManualMode::Conversation,
                        }
                    },
                };
                activations.push(activation);
                report.transformed(
                    node_path,
                    "$.project.entrypoints.*.activations",
                    "visual trigger became an entrypoint activation and will not execute as a no-op node",
                );
                continue;
            }

            let node_id = deterministic_id(
                project_id,
                "workflow-node",
                &format!("{workflow_key}:{source_node_id}"),
            );
            let runtime_name = match StableKey::new(source_node_id) {
                Ok(value) => value,
                Err(reason) => {
                    report.blocker("migration.invalid_key", format!("{node_path}.id"), reason);
                    StableKey::new(format!("node_{index}")).expect("fallback key")
                }
            };
            let spec = match kind {
                "agent" => import_agent_node(
                    node_object,
                    &node_path,
                    project_provider,
                    project_id,
                    workflow_key,
                    source_node_id,
                    document,
                    report,
                ),
                "action" => import_action_node(node_object, &node_path, document, report)
                    .map(|action| WorkflowNodeSpec::Action(Box::new(action))),
                "subgraph" => {
                    let target_key = node_object.get("workflow").and_then(Value::as_str);
                    target_key
                        .and_then(|key| workflow_ids.get(key))
                        .map(|target_id| {
                            report.transformed(
                                node_path.clone(),
                                format!(
                                    "$.project.workflows.{workflow_id}.spec.config.nodes.{node_id}"
                                ),
                                "string subgraph key became a typed local workflow reference",
                            );
                            WorkflowNodeSpec::Subgraph(SubgraphNodeSpec {
                                workflow: RunnableRef::Workflow(ComponentSourceRef::Local {
                                    component_id: *target_id,
                                }),
                                parent_to_child: ports(node_object, "in"),
                                child_to_parent: ports(node_object, "out"),
                                share_by_name: false,
                            })
                        })
                }
                "remote" => {
                    report.blocker(
                        "migration.remote_endpoint_missing",
                        node_path.clone(),
                        "prototype remote node stores an agent/environment label but no protocol endpoint or capability contract",
                    );
                    None
                }
                other => {
                    report.blocker(
                        "migration.workflow_node_unknown",
                        node_path.clone(),
                        format!("workflow node kind `{other}` has no canonical mapping"),
                    );
                    None
                }
            };
            let Some(spec) = spec else {
                omitted.insert(source_node_id.to_string());
                continue;
            };
            node_ids.insert(source_node_id.to_string(), node_id);
            nodes.insert(
                node_id,
                WorkflowNode {
                    id: node_id,
                    runtime_name,
                    name: node_object
                        .get("label")
                        .and_then(Value::as_str)
                        .unwrap_or(source_node_id)
                        .to_string(),
                    spec,
                    graph_policy: NodeGraphPolicy::default(),
                    ports: NodePortContract::default(),
                    annotations: BTreeMap::new(),
                },
            );
            if let Some(position) = node_object.get("position").and_then(Value::as_array) {
                canvas.nodes.insert(
                    node_id,
                    NodeLayout {
                        x: position.first().and_then(Value::as_f64).unwrap_or_default(),
                        y: position.get(1).and_then(Value::as_f64).unwrap_or_default(),
                        width: None,
                        height: None,
                        collapsed: false,
                    },
                );
                report.transformed(
                    format!("{node_path}.position"),
                    format!("$.layout.canvases.{workflow_id}.nodes.{node_id}"),
                    "node position moved out of executable semantics",
                );
            }
            for field in ["id", "label", "kind"] {
                if node_object.get(field).is_some() {
                    report.mapped(
                        format!("{node_path}.{field}"),
                        format!("$.project.workflows.{workflow_id}.spec.config.nodes.{node_id}"),
                    );
                }
            }
            if node_object.get("ports").is_some_and(is_empty_container) {
                report.mapped(
                    format!("{node_path}.ports"),
                    format!("$.project.workflows.{workflow_id}.spec.config.nodes.{node_id}.ports"),
                );
            }
        }

        let source_edges = source
            .get("edges")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let edges = contract_edges(&source_edges, &node_ids, &omitted, &prefix, report);
        let graph = WorkflowDefinition {
            id: workflow_id,
            name: source
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or(workflow_key)
                .to_string(),
            description: source
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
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
        };
        document.workflows.insert(workflow_id, graph);
        layout.canvases.insert(workflow_id, canvas);
        for field in ["label", "description", "channels"] {
            if source.get(field).is_some() {
                report.mapped(
                    format!("{prefix}.{field}"),
                    format!("$.project.workflows.{workflow_id}"),
                );
            }
        }
        if activations.is_empty() {
            activations.push(manual_activation(project_id, workflow_key));
            report.warning(
                "migration.implicit_manual_activation",
                prefix.clone(),
                "workflow had no visual trigger; preview preserves the prototype's implicit manual run surface",
            );
        }
        entrypoints.push(default_entrypoint(
            project_id,
            workflow_key,
            format!("{} entrypoint", workflow_key),
            RunnableRef::Workflow(ComponentSourceRef::Local {
                component_id: workflow_id,
            }),
            activations,
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn import_agent_node(
    node: &serde_json::Map<String, Value>,
    path: &str,
    project_provider: Option<&str>,
    project_id: Uuid,
    workflow_key: &str,
    source_node_id: &str,
    document: &mut StudioProjectDocument,
    report: &mut ReportBuilder,
) -> Option<WorkflowNodeSpec> {
    let model_name = node.get("model")?.as_str()?;
    let provider = project_provider.unwrap_or_else(|| provider_for_model(model_name));
    let model = ModelRequirement {
        provider: StableKey::new(provider).ok()?,
        model: model_name.into(),
        credential: Some(CredentialRequirementRef {
            key: StableKey::new(format!("{provider}_key")).ok()?,
        }),
    };
    ensure_model_credential(document, &model);
    let mut core = default_model_core(
        model,
        node.get("instruction")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    );
    let tools = node
        .get("tools")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (index, tool) in tools.iter().enumerate() {
        let key = tool.get("key").and_then(Value::as_str).unwrap_or("");
        let tool_id = deterministic_id(project_id, "tool", key);
        document
            .tools
            .entry(tool_id)
            .or_insert_with(|| ToolDefinition {
                id: tool_id,
                key: StableKey::new(key).unwrap_or_else(|_| StableKey::new("unresolved").unwrap()),
                name: tool
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(key)
                    .to_string(),
                description: String::new(),
                input_schema: serde_json::json!({"type": "object"}),
                output_schema: None,
                spec: ToolSpec::Builtin {
                    adapter: StableKey::new(key)
                        .unwrap_or_else(|_| StableKey::new("unresolved").unwrap()),
                    config: BTreeMap::new(),
                },
                credential_requirements: vec![],
                annotations: BTreeMap::new(),
            });
        core.tools.push(ToolRef {
            tool_id,
            source: None,
        });
        report.transformed(
            format!("{path}.tools.{index}"),
            format!("$.project.tools.{tool_id}"),
            "inline prototype tool reference became a canonical project tool definition",
        );
    }
    if tools.is_empty() {
        report.mapped(
            format!("{path}.tools"),
            "$.project.agents.*.spec.config.core.tools",
        );
    }
    report.mapped(
        format!("{path}.model"),
        "$.project.agents.*.spec.config.core.model",
    );
    report.mapped(
        format!("{path}.instruction"),
        "$.project.agents.*.spec.config.core.prompt.instruction",
    );
    let agent_id = deterministic_id(
        project_id,
        "agent",
        &format!("{workflow_key}:{source_node_id}"),
    );
    document.agents.insert(
        agent_id,
        AgentDefinition {
            id: agent_id,
            name: node
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or(source_node_id)
                .to_string(),
            description: String::new(),
            interface: AgentInterfaceContract::default(),
            spec: AgentSpec::Llm(LlmAgentSpec {
                core,
                tool_execution_strategy: ToolExecutionStrategy::Auto,
                sandbox: None,
            }),
            skills: SkillPolicy::default(),
            hooks: AgentHooks::default(),
            execution_requirements: AgentExecutionRequirements::default(),
            annotations: BTreeMap::new(),
        },
    );
    Some(WorkflowNodeSpec::Agent(AgentNodeSpec {
        agent: RunnableRef::Agent(ComponentSourceRef::Local {
            component_id: agent_id,
        }),
        input_mapping: BTreeMap::new(),
        output_mapping: BTreeMap::new(),
    }))
}

fn import_action_node(
    node: &serde_json::Map<String, Value>,
    path: &str,
    document: &mut StudioProjectDocument,
    report: &mut ReportBuilder,
) -> Option<ActionSpec> {
    let action = node.get("action")?.as_str()?;
    let mut config = ActionConfig::default();
    if let Some(values) = node.get("config").and_then(Value::as_object) {
        for (key, value) in values {
            if let Some(slot) = credential_slot(value) {
                let stable = StableKey::new(slot.to_ascii_lowercase()).ok()?;
                document
                    .credential_requirements
                    .entry(stable.clone())
                    .or_insert_with(|| CredentialRequirement {
                        key: stable.clone(),
                        description: format!("Credential imported from action field `{key}`"),
                        format: CredentialFormat::Opaque,
                        required: true,
                        allowed_scopes: BTreeSet::new(),
                    });
                config.credentials.insert(
                    key.clone(),
                    CredentialRequirementRef {
                        key: stable.clone(),
                    },
                );
                report.transformed(
                    format!("{path}.config.{key}"),
                    "$.project.credential_requirements",
                    "credential placeholder became a typed credential requirement; no value was copied",
                );
            } else {
                config.values.insert(key.clone(), value.clone());
                report.mapped(
                    format!("{path}.config.{key}"),
                    "$.project.workflows.*.spec.config.nodes.*.spec.config.config.values",
                );
            }
        }
        if values.is_empty() {
            report.mapped(
                format!("{path}.config"),
                "$.project.workflows.*.spec.config.nodes.*.spec.config",
            );
        }
    }
    report.mapped(
        format!("{path}.action"),
        "$.project.workflows.*.spec.config.nodes.*.spec.kind",
    );
    Some(match action {
        "trigger" => ActionSpec::Trigger(config),
        "http" => ActionSpec::Http(config),
        "set" => ActionSpec::Set(config),
        "transform" => ActionSpec::Transform(config),
        "switch" => ActionSpec::Switch(config),
        "loop" => ActionSpec::Loop(config),
        "merge" => ActionSpec::Merge(config),
        "wait" => ActionSpec::Wait(config),
        "code" => ActionSpec::Code(config),
        "database" => ActionSpec::Database(config),
        "email" => ActionSpec::Email(config),
        "notification" => ActionSpec::Notification(config),
        "rss" => ActionSpec::Rss(config),
        "file" => ActionSpec::File(config),
        other => {
            report.blocker(
                "migration.action_unknown",
                path,
                format!("action `{other}` is outside the canonical closed set"),
            );
            return None;
        }
    })
}

fn contract_edges(
    source_edges: &[Value],
    node_ids: &BTreeMap<String, Uuid>,
    omitted: &BTreeSet<String>,
    prefix: &str,
    report: &mut ReportBuilder,
) -> Vec<WorkflowEdge> {
    let mut outgoing: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for edge in source_edges {
        if let (Some(from), Some(to)) = (
            edge.get("from").and_then(Value::as_str),
            edge.get("to").and_then(Value::as_str),
        ) {
            outgoing.entry(from.into()).or_default().push(to.into());
        }
    }
    fn successors(
        key: &str,
        outgoing: &BTreeMap<String, Vec<String>>,
        omitted: &BTreeSet<String>,
        seen: &mut BTreeSet<String>,
    ) -> Vec<String> {
        if !seen.insert(key.to_string()) {
            return vec![];
        }
        if !omitted.contains(key) && key != "start" && key != "end" {
            return vec![key.to_string()];
        }
        outgoing
            .get(key)
            .into_iter()
            .flatten()
            .flat_map(|next| successors(next, outgoing, omitted, seen))
            .collect()
    }
    let mut edges = Vec::new();
    let starts = ["start", "START"];
    let mut entry_targets = BTreeSet::new();
    for start in starts {
        for target in successors(start, &outgoing, omitted, &mut BTreeSet::new()) {
            if let Some(id) = node_ids.get(&target) {
                entry_targets.insert(*id);
            }
        }
    }
    if !entry_targets.is_empty() {
        edges.push(WorkflowEdge::Entry {
            targets: entry_targets.into_iter().collect(),
        });
    }
    for (source_key, source_id) in node_ids {
        let targets = outgoing
            .get(source_key)
            .into_iter()
            .flatten()
            .flat_map(|target| successors(target, &outgoing, omitted, &mut BTreeSet::new()))
            .collect::<Vec<_>>();
        if outgoing
            .get(source_key)
            .is_some_and(|values| values.iter().any(|value| value == "end" || value == "END"))
        {
            edges.push(WorkflowEdge::Direct {
                source: *source_id,
                target: WorkflowTarget::End,
            });
        }
        for target in targets {
            if let Some(target_id) = node_ids.get(&target) {
                edges.push(WorkflowEdge::Direct {
                    source: *source_id,
                    target: WorkflowTarget::Node(*target_id),
                });
            }
        }
    }
    for (index, _) in source_edges.iter().enumerate() {
        report.transformed(
            format!("{prefix}.edges.{index}"),
            "$.project.workflows.*.spec.config.edges",
            "sentinel and trigger hops were contracted into canonical entry/direct/end edges",
        );
    }
    edges
}

fn ports(node: &serde_json::Map<String, Value>, side: &str) -> BTreeMap<String, String> {
    node.get("ports")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|port| port.get("side").and_then(Value::as_str) == Some(side))
        .filter_map(|port| {
            Some((
                port.get("parent")?.as_str()?.to_string(),
                port.get("child")?.as_str()?.to_string(),
            ))
        })
        .collect()
}

fn credential_slot(value: &Value) -> Option<&str> {
    let value = value.as_str()?;
    value.strip_prefix("{{")?.strip_suffix("}}")
}

#[allow(clippy::too_many_arguments)]
fn import_team(
    team: Option<&Value>,
    project_id: Uuid,
    workflow_ids: &BTreeMap<String, Uuid>,
    document: &mut StudioProjectDocument,
    layout: &mut ProjectLayoutDocument,
    report: &mut ReportBuilder,
) {
    let Some(team) = team.and_then(Value::as_object) else {
        return;
    };
    let coordinator = team.get("coordinator").and_then(Value::as_object);
    let Some(coordinator) = coordinator else {
        let members = team
            .get("members")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        let edges = team
            .get("edges")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty);
        let swarms = team
            .get("swarms")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty);
        if members <= 1 && edges && swarms {
            report.transformed(
                "$.team",
                "$.project.entrypoints",
                "prototype team of one collapsed to its workflow entrypoint without adding an orchestration layer",
            );
            return;
        }
        report.blocker(
            "migration.team_coordinator_missing",
            "$.team",
            "team has no coordinator",
        );
        return;
    };
    let coordinator_source_id = coordinator
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("coordinator");
    let coordinator_agent_id = deterministic_id(project_id, "agent", "team:coordinator");
    let model = model_requirement(
        coordinator
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or("gemini-2.5-flash"),
    );
    ensure_model_credential(document, &model);
    document.agents.insert(
        coordinator_agent_id,
        AgentDefinition {
            id: coordinator_agent_id,
            name: coordinator
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or("Coordinator")
                .into(),
            description: String::new(),
            interface: AgentInterfaceContract::default(),
            spec: AgentSpec::Llm(LlmAgentSpec {
                core: default_model_core(
                    model,
                    coordinator
                        .get("instruction")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .into(),
                ),
                tool_execution_strategy: ToolExecutionStrategy::Auto,
                sandbox: None,
            }),
            skills: SkillPolicy::default(),
            hooks: AgentHooks::default(),
            execution_requirements: AgentExecutionRequirements::default(),
            annotations: BTreeMap::new(),
        },
    );
    report.transformed(
        "$.team.coordinator",
        format!("$.project.agents.{coordinator_agent_id}"),
        "inline coordinator became a canonical LLM agent and team member",
    );

    let team_id = deterministic_id(project_id, "team", "main");
    let coordinator_member_id = deterministic_id(project_id, "team-member", coordinator_source_id);
    let mut members = BTreeMap::from([(
        coordinator_member_id,
        StudioTeamMember {
            id: coordinator_member_id,
            name: "Coordinator".into(),
            runnable: RunnableRef::Agent(ComponentSourceRef::Local {
                component_id: coordinator_agent_id,
            }),
            role: "coordinator".into(),
            instructions: None,
        },
    )]);
    let mut source_member_ids =
        BTreeMap::from([(coordinator_source_id.to_string(), coordinator_member_id)]);
    for (index, member) in team
        .get("members")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let source_id = member.get("id").and_then(Value::as_str).unwrap_or("member");
        let workflow_key = member.get("workflow").and_then(Value::as_str).unwrap_or("");
        let Some(workflow_id) = workflow_ids.get(workflow_key) else {
            report.blocker(
                "migration.team_workflow_missing",
                format!("$.team.members.{index}"),
                format!("team member workflow `{workflow_key}` is not defined"),
            );
            continue;
        };
        let member_id = deterministic_id(project_id, "team-member", source_id);
        source_member_ids.insert(source_id.into(), member_id);
        members.insert(
            member_id,
            StudioTeamMember {
                id: member_id,
                name: member
                    .get("label")
                    .and_then(Value::as_str)
                    .unwrap_or(source_id)
                    .into(),
                runnable: RunnableRef::Workflow(ComponentSourceRef::Local {
                    component_id: *workflow_id,
                }),
                role: "member".into(),
                instructions: None,
            },
        );
        report.transformed(
            format!("$.team.members.{index}"),
            format!("$.project.teams.{team_id}.members.{member_id}"),
            "string workflow/member keys became typed UUID references",
        );
    }
    let mut relationships = Vec::new();
    for (index, edge) in team
        .get("edges")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let from = edge
            .get("from")
            .and_then(Value::as_str)
            .and_then(|key| source_member_ids.get(key));
        let to = edge
            .get("to")
            .and_then(Value::as_str)
            .and_then(|key| source_member_ids.get(key));
        if let (Some(from), Some(to)) = (from, to) {
            relationships.push(TeamRelationship {
                from: *from,
                to: *to,
                interaction: if edge.get("mode").and_then(Value::as_str) == Some("handoff") {
                    TeamInteraction::Handoff
                } else {
                    TeamInteraction::Delegate
                },
            });
            report.transformed(
                format!("$.team.edges.{index}"),
                format!("$.project.teams.{team_id}.relationships.{index}"),
                "string member keys became exact directed UUID allowlist edges",
            );
        }
    }
    let max_depth = team.get("max_depth").and_then(Value::as_u64).unwrap_or(8) as u32;
    if team.get("max_depth").is_some() {
        report.mapped(
            "$.team.max_depth",
            format!("$.project.teams.{team_id}.policy.max_depth"),
        );
    }
    if team.get("execution").is_some() {
        report.transformed(
            "$.team.execution",
            format!("$.project.teams.{team_id}.topology"),
            "prototype execution hint became an explicit supervisor topology",
        );
    }
    if team.get("label").is_some() {
        report.mapped("$.team.label", format!("$.project.teams.{team_id}.name"));
    }
    if team.get("shared_guardrails").is_some() {
        report.blocker(
            "migration.guardrail_definitions_missing",
            "$.team.shared_guardrails",
            "the prototype boolean claims shared guardrails but names no canonical guardrail definitions",
        );
    }
    if team
        .get("swarms")
        .is_some_and(|value| !is_empty_container(value))
    {
        report.blocker(
            "migration.multiple_team_topologies",
            "$.team.swarms",
            "prototype swarms coexist with supervisor edges; split or choose one canonical team topology during review",
        );
    }
    let topology = TeamTopologyDefinition::Supervisor {
        coordinator: coordinator_member_id,
        mode: SupervisorMode::Hybrid,
    };
    document.teams.insert(
        team_id,
        TeamDefinition {
            id: team_id,
            name: team
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or("Imported team")
                .into(),
            description: None,
            members,
            topology,
            relationships,
            shared_state: SharedStatePolicy::Isolated,
            guardrails: vec![],
            policy: TeamExecutionPolicy {
                root_member: coordinator_member_id,
                max_depth,
                max_member_invocations: 32,
                max_concurrency: 8,
                queue_capacity: 32,
                deadline: None,
                cancellation: CancellationPolicy::Propagate,
                history_visibility: TeamVisibilityPolicy::None,
                memory_visibility: TeamVisibilityPolicy::None,
                artifact_merge: MergePolicy::Discard,
                state_merge: MergePolicy::Discard,
                failure: TeamFailurePolicy::FailFast,
                retry: RetryPolicy::default(),
                capabilities: BTreeSet::new(),
            },
            annotations: BTreeMap::new(),
        },
    );
    let entrypoint = default_entrypoint(
        project_id,
        "team",
        "Team entrypoint".into(),
        RunnableRef::Team(ComponentSourceRef::Local {
            component_id: team_id,
        }),
        vec![manual_activation(project_id, "team")],
    );
    document.entrypoints.insert(entrypoint.id, entrypoint);

    if let Some(position) = coordinator.get("position").and_then(Value::as_array) {
        layout.canvases.entry(team_id).or_default().nodes.insert(
            coordinator_member_id,
            NodeLayout {
                x: position.first().and_then(Value::as_f64).unwrap_or_default(),
                y: position.get(1).and_then(Value::as_f64).unwrap_or_default(),
                width: None,
                height: None,
                collapsed: false,
            },
        );
    }
}

fn import_cases(
    cases: Option<&Value>,
    project_id: Uuid,
    document: &mut StudioProjectDocument,
    report: &mut ReportBuilder,
) {
    let Some(cases) = cases.and_then(Value::as_array) else {
        return;
    };
    if cases.is_empty() {
        report.mapped("$.cases", "$.project.evaluation_suites");
        return;
    }
    let Some(entrypoint_id) = document.entrypoints.keys().next().copied() else {
        report.blocker(
            "migration.evaluation_entrypoint_missing",
            "$.cases",
            "evaluation cases cannot be attached because no entrypoint was produced",
        );
        return;
    };
    let mut imported = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let source_id = case.get("id").and_then(Value::as_str).unwrap_or("case");
        let scripted_tool_calls = case
            .get("scripted_calls")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(|name| {
                document
                    .tools
                    .values()
                    .find(|tool| tool.key.as_str() == name || tool.name == name)
                    .map(|tool| ScriptedEvaluationToolCall {
                        tool_id: tool.id,
                        input: Value::Object(Default::default()),
                    })
            })
            .collect();
        imported.push(EvaluationCase {
            id: deterministic_id(project_id, "evaluation-case", source_id),
            name: case
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or(source_id)
                .into(),
            input: case.get("input").cloned().unwrap_or(Value::Null),
            scripted: case
                .get("scripted_response")
                .and_then(Value::as_str)
                .map(|text| ScriptedEvaluationTurn {
                    text: Some(text.into()),
                    tool_calls: scripted_tool_calls,
                }),
            expected: EvaluationExpectation {
                contains_text: case
                    .get("expect_text")
                    .and_then(Value::as_str)
                    .map(|value| vec![value.to_string()])
                    .unwrap_or_default(),
                ..Default::default()
            },
            metadata: BTreeMap::new(),
        });
        for field in [
            "id",
            "description",
            "input",
            "expect_text",
            "scripted_response",
        ] {
            if case.get(field).is_some() {
                report.transformed(
                    format!("$.cases.{index}.{field}"),
                    "$.project.evaluation_suites.*.cases",
                    "prototype scripted evaluation field moved into the canonical evaluation contract or archived metadata",
                );
            }
        }
        if case.get("tags").is_some() {
            report.mapped(
                format!("$.cases.{index}.tags"),
                "$.project.evaluation_suites.*.tags",
            );
        }
    }
    document.evaluation_suites.push(EvaluationSuite {
        id: deterministic_id(project_id, "evaluation-suite", "imported"),
        name: "Imported cases".into(),
        entrypoint_id,
        cases: imported,
        tags: cases
            .iter()
            .flat_map(|case| {
                case.get("tags")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
            })
            .collect(),
    });
}

fn is_empty_container(value: &Value) -> bool {
    value.as_object().is_some_and(|values| values.is_empty())
        || value.as_array().is_some_and(|values| values.is_empty())
}
