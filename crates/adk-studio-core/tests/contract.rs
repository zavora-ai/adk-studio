mod support;

use adk_studio_core::*;
use pretty_assertions::assert_eq;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use support::*;
use uuid::Uuid;

fn round_trip<T>(value: T)
where
    T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let encoded = serde_json::to_vec(&value).expect("serialize");
    let decoded = serde_json::from_slice(&encoded).expect("deserialize");
    assert_eq!(value, decoded);
}

#[test]
fn the_full_contract_round_trips() {
    round_trip(StudioProjectBundle {
        project: project(),
        layout: layout(),
    });
}

#[test]
fn the_checked_in_cross_language_fixture_matches_rust_source_of_truth() {
    let actual: StudioProjectBundle =
        serde_json::from_str(include_str!("fixtures/contract-v1.json")).expect("fixture parses");
    let expected = StudioProjectBundle {
        project: StudioProjectDocument::new(id(1), "Contract probe"),
        layout: ProjectLayoutDocument {
            schema_version: SchemaVersion::CURRENT,
            project_id: id(1),
            canvases: BTreeMap::new(),
            editor: EditorLayout::default(),
            extensions: BTreeMap::new(),
        },
    };
    assert_eq!(actual, expected);
}

#[test]
fn every_agent_kind_has_one_unambiguous_tag() {
    let local = RunnableRef::Agent(ComponentSourceRef::Local {
        component_id: id(10),
    });
    let core = || model_core(id(30));
    let variants = vec![
        AgentSpec::Llm(LlmAgentSpec {
            core: core(),
            tool_execution_strategy: ToolExecutionStrategy::Auto,
            sandbox: None,
        }),
        AgentSpec::CodeAct(CodeActAgentSpec {
            core: core(),
            code_runtime: CodeRuntimeRequirement {
                runtime: key("python"),
                sandbox: SandboxRequirement {
                    runtime: key("process"),
                    network_hosts: BTreeSet::new(),
                    max_memory_bytes: Some(1_000_000),
                    timeout_ms: Some(1_000),
                },
            },
            max_error_chars: 1_000,
        }),
        AgentSpec::Realtime(RealtimeAgentSpec {
            model: RealtimeModelRequirement {
                provider: key("openai"),
                model: "gpt-realtime".into(),
                credential: Some(CredentialRequirementRef {
                    key: key("openai_key"),
                }),
            },
            prompt: PromptPolicy {
                instruction: InstructionBinding::Static("Talk".into()),
                global_instruction: None,
            },
            voice: Some("alloy".into()),
            modalities: BTreeSet::from([RealtimeModality::Audio, RealtimeModality::Text]),
            vad: None,
            tools: vec![],
            toolsets: vec![],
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
        AgentSpec::Sequential(SequentialAgentSpec {
            members: vec![local.clone()],
        }),
        AgentSpec::Parallel(ParallelAgentSpec {
            members: vec![local.clone()],
            shared_state: SharedStatePolicy::Isolated,
        }),
        AgentSpec::Loop(LoopAgentSpec {
            members: vec![local.clone()],
            max_iterations: 3,
        }),
        AgentSpec::Conditional(ConditionalAgentSpec {
            condition: ConditionSpec::Extension {
                extension: extension_ref(),
            },
            if_true: local.clone(),
            if_false: None,
        }),
        AgentSpec::LlmConditional(LlmConditionalAgentSpec {
            model: model(),
            instruction: InstructionBinding::Static("Route".into()),
            routes: BTreeMap::from([("yes".into(), local.clone())]),
            default_route: Some(local.clone()),
        }),
        AgentSpec::Custom(CustomAgentSpec {
            source: SourceRef {
                artifact_id: id(700),
                checksum: Sha256Digest::new("00".repeat(32)).unwrap(),
            },
            handler_export: "build".into(),
            sub_agents: vec![local],
        }),
        AgentSpec::Remote(RemoteAgentSpec {
            protocol: RemoteAgentProtocol::A2a,
            endpoint: EndpointRequirement {
                url: "https://example.test".into(),
                allowed_hosts: BTreeSet::from(["example.test".into()]),
            },
            auth: None,
            streaming: Some(true),
            capability_contract: RemoteCapabilityContract {
                streaming: true,
                sessions: true,
                input_modalities: BTreeSet::from(["text".into()]),
                output_modalities: BTreeSet::from(["text".into()]),
            },
            timeout: duration(1_000),
            retry: retry(),
        }),
    ];

    let mut tags = BTreeSet::new();
    for variant in variants {
        tags.insert(variant.kind());
        round_trip(variant);
    }
    assert_eq!(tags.len(), 10);
}

#[test]
fn both_workflow_forms_and_all_fourteen_actions_round_trip() {
    let configs = (0..14).map(|_| ActionConfig::default()).collect::<Vec<_>>();
    let mut configs = configs.into_iter();
    let actions = vec![
        ActionSpec::Trigger(configs.next().unwrap()),
        ActionSpec::Http(configs.next().unwrap()),
        ActionSpec::Set(configs.next().unwrap()),
        ActionSpec::Transform(configs.next().unwrap()),
        ActionSpec::Switch(configs.next().unwrap()),
        ActionSpec::Loop(configs.next().unwrap()),
        ActionSpec::Merge(configs.next().unwrap()),
        ActionSpec::Wait(configs.next().unwrap()),
        ActionSpec::Code(configs.next().unwrap()),
        ActionSpec::Database(configs.next().unwrap()),
        ActionSpec::Email(configs.next().unwrap()),
        ActionSpec::Notification(configs.next().unwrap()),
        ActionSpec::Rss(configs.next().unwrap()),
        ActionSpec::File(configs.next().unwrap()),
    ];
    for action in actions {
        round_trip(action);
    }

    round_trip(graph_workflow(id(20), id(10)).spec);
    round_trip(WorkflowSpec::Functional(FunctionalWorkflowSpec {
        source: SourceRef {
            artifact_id: id(701),
            checksum: Sha256Digest::new("11".repeat(32)).unwrap(),
        },
        entrypoint_export: "workflow".into(),
        tasks: BTreeMap::from([(
            "task".into(),
            FunctionalTaskContract {
                export: "task".into(),
                input_schema: Some(json!({"type": "string"})),
                output_schema: Some(json!({"type": "string"})),
                retry: retry(),
            },
        )]),
        state: FunctionalStateContract {
            schema: json!({"type": "object"}),
            required_fields: BTreeSet::new(),
        },
        execution: GraphExecutionPolicy {
            strict_channels: true,
            recursion_limit: 10,
            max_parallel_nodes: 2,
            default_retry: RetryPolicy::default(),
            default_timeout: None,
        },
        checkpointing: CheckpointPolicy {
            enabled: true,
            service: Some(key("checkpoint")),
            retain_count: Some(10),
            retain_for: None,
            delta: true,
            full_snapshot_interval: Some(5),
        },
        streaming: GraphStreamingPolicy::default(),
    }));
}

#[test]
fn typed_graph_routers_validate_channels_routes_and_tool_identity() {
    let workflow_id = id(20);
    let node_id = id(101);
    let mut document = project();
    let workflow = document.workflows.get_mut(&workflow_id).unwrap();
    let WorkflowSpec::Declarative(graph) = &mut workflow.spec else {
        panic!("fixture workflow is declarative");
    };
    graph.state.channels.insert(
        "messages".into(),
        StateChannelDefinition {
            schema: json!({"type": "array"}),
            default: Some(json!([])),
            reducer: StateReducer::MessageMerge,
            checkpointed: true,
        },
    );
    graph.edges = vec![
        WorkflowEdge::Entry {
            targets: vec![node_id],
        },
        WorkflowEdge::Conditional {
            source: node_id,
            router: RouterSpec::ToolCallPresence { tool_id: id(30) },
            routes: BTreeMap::from([
                ("false".into(), WorkflowTarget::End),
                ("true".into(), WorkflowTarget::End),
            ]),
        },
    ];
    assert!(
        validate_document(&document)
            .iter()
            .all(|finding| !finding.code.starts_with("workflow.router")),
        "a fully declared typed router must validate"
    );

    let workflow = document.workflows.get_mut(&workflow_id).unwrap();
    let WorkflowSpec::Declarative(graph) = &mut workflow.spec else {
        unreachable!()
    };
    graph.state.channels.clear();
    graph.edges[1] = WorkflowEdge::Conditional {
        source: node_id,
        router: RouterSpec::MaximumIterations { maximum: 0 },
        routes: BTreeMap::from([("continue".into(), WorkflowTarget::End)]),
    };
    let codes = validate_document(&document)
        .into_iter()
        .map(|finding| finding.code)
        .collect::<BTreeSet<_>>();
    assert!(codes.contains("workflow.router_channel_missing"));
    assert!(codes.contains("workflow.router_routes_mismatch"));
    assert!(codes.contains("workflow.router_maximum_invalid"));
}

#[test]
fn a_versioned_template_clones_to_new_owned_identities_without_live_links() {
    let content = StudioProjectBundle {
        project: project(),
        layout: layout(),
    };
    let package = ProjectTemplatePackage {
        format_version: semver::Version::new(1, 0, 0),
        id: id(800),
        version: semver::Version::new(2, 1, 0),
        name: "Canonical assistant".into(),
        description: "A real canonical project template".into(),
        vertical: "general".into(),
        category: "assistant".into(),
        tags: BTreeSet::from(["verified".into()]),
        provenance: TemplateProvenance {
            publisher: "zavora".into(),
            source_project_id: Some(content.project.project_id),
            source_project_revision: Some(7),
            source_checksum: Some(executable_checksum(&content.project).unwrap()),
            created_at: "2026-08-23T00:00:00Z".into(),
        },
        requirements: TemplateRequirements {
            capabilities: BTreeSet::from([key("agent_sessions")]),
            minimum_plan: Some(key("free")),
            bindings: vec![TemplateBindingRequirement {
                kind: BindingKind::Credential,
                key: key("openai_key"),
                required: true,
            }],
        },
        availability: TemplateAvailability::Available,
        content_checksum: Some(template_content_checksum(&content).unwrap()),
        content: Some(content.clone()),
        migration: None,
    };
    package.verify().unwrap();
    let new_project_id = id(801);
    let cloned = package.instantiate(new_project_id, "My assistant").unwrap();
    assert_eq!(cloned.project.project_id, new_project_id);
    assert_eq!(cloned.layout.project_id, new_project_id);
    assert_eq!(cloned.project.name, "My assistant");
    assert_ne!(
        cloned.project.agents.keys().next(),
        content.project.agents.keys().next()
    );
    assert_ne!(
        cloned.project.workflows.keys().next(),
        content.project.workflows.keys().next()
    );
    assert_ne!(
        cloned.project.entrypoints.keys().next(),
        content.project.entrypoints.keys().next()
    );
    assert!(validate_bundle(&cloned).is_empty());
    assert_eq!(package.content.as_ref().unwrap(), &content);
}

#[test]
fn a_template_checksum_mismatch_or_unavailable_catalog_entry_cannot_clone() {
    let content = StudioProjectBundle {
        project: project(),
        layout: layout(),
    };
    let mut package = ProjectTemplatePackage {
        format_version: semver::Version::new(1, 0, 0),
        id: id(810),
        version: semver::Version::new(1, 0, 0),
        name: "Catalog entry".into(),
        description: String::new(),
        vertical: "general".into(),
        category: "catalog".into(),
        tags: BTreeSet::new(),
        provenance: TemplateProvenance {
            publisher: "zavora".into(),
            source_project_id: None,
            source_project_revision: None,
            source_checksum: None,
            created_at: "2026-08-23T00:00:00Z".into(),
        },
        requirements: TemplateRequirements::default(),
        availability: TemplateAvailability::Available,
        content: Some(content.clone()),
        content_checksum: Some(Sha256Digest::new("00".repeat(32)).unwrap()),
        migration: None,
    };
    assert!(matches!(
        package.verify(),
        Err(TemplatePackageError::ChecksumMismatch { .. })
    ));
    package.content_checksum = Some(template_content_checksum(&content).unwrap());
    package.availability = TemplateAvailability::Unavailable("adapter not published".into());
    assert!(matches!(
        package.instantiate(id(811), "clone"),
        Err(TemplatePackageError::Unavailable(_))
    ));
}

#[test]
fn references_and_activations_round_trip_without_losing_their_tags() {
    let package = ComponentSourceRef::Package {
        package_id: id(500),
        version: semver::Version::new(2, 0, 0),
        export_id: id(501),
    };
    for reference in [
        RunnableRef::Agent(package.clone()),
        RunnableRef::Workflow(package.clone()),
        RunnableRef::Team(package),
    ] {
        round_trip(reference);
    }

    let webhook = WebhookActivationRequirement {
        method: "POST".into(),
        payload_mapping: BTreeMap::new(),
        verification: None,
    };
    let kinds = vec![
        ActivationKind::Manual {
            mode: ManualMode::SingleTurn,
        },
        ActivationKind::Api,
        ActivationKind::Webhook(webhook),
        ActivationKind::Schedule(ScheduleActivationRequirement {
            cron: "0 * * * *".into(),
            timezone: "UTC".into(),
        }),
        ActivationKind::Event(EventActivationRequirement {
            event_type: "order.created".into(),
            filter: None,
            delivery: DeliveryPolicy {
                retry: retry(),
                deduplicate: true,
            },
        }),
        ActivationKind::FileWatch(FileWatchActivationRequirement {
            pattern: "*.json".into(),
            recursive: false,
        }),
        ActivationKind::Realtime(RealtimeActivationRequirement {
            protocols: BTreeSet::from(["websocket".into()]),
            bidirectional: true,
        }),
    ];
    for kind in kinds {
        round_trip(kind);
    }
}

#[test]
fn tool_service_node_routing_team_and_policy_tags_all_round_trip() {
    let local_agent = RunnableRef::Agent(ComponentSourceRef::Local {
        component_id: id(10),
    });
    let local_workflow = RunnableRef::Workflow(ComponentSourceRef::Local {
        component_id: id(20),
    });
    let local_team = RunnableRef::Team(ComponentSourceRef::Local {
        component_id: id(50),
    });
    let extension = extension_ref();

    for binding in [
        InstructionBinding::Static("static".into()),
        InstructionBinding::Template("Hello {{name}}".into()),
        InstructionBinding::Extension(extension.clone()),
    ] {
        round_trip(binding);
    }
    for condition in [
        ConditionSpec::Expression {
            expression: "state.ready".into(),
        },
        ConditionSpec::Extension {
            extension: extension.clone(),
        },
    ] {
        round_trip(condition);
    }

    let tool_specs = vec![
        ToolSpec::Builtin {
            adapter: key("google_search"),
            config: BTreeMap::new(),
        },
        ToolSpec::Extension {
            extension: extension.clone(),
        },
        ToolSpec::AgentTool {
            runnable: local_agent.clone(),
        },
        ToolSpec::WorkflowTool {
            workflow: local_workflow.clone(),
            node_id: Some(id(101)),
        },
    ];
    for spec in tool_specs {
        round_trip(spec);
    }
    for spec in [
        ToolsetSpec::Static {
            tools: vec![ToolRef {
                tool_id: id(30),
                source: None,
            }],
        },
        ToolsetSpec::Mcp {
            command: "server".into(),
            arguments: vec!["--stdio".into()],
            credentials: vec![],
        },
        ToolsetSpec::Extension {
            extension: extension.clone(),
        },
    ] {
        round_trip(spec);
    }
    for spec in [
        GuardrailSpec::Builtin {
            adapter: key("pii"),
            config: BTreeMap::new(),
        },
        GuardrailSpec::Extension {
            extension: extension.clone(),
        },
    ] {
        round_trip(spec);
    }

    let services = vec![
        ServiceRequirement::Artifact { durable: true },
        ServiceRequirement::Memory { durable: true },
        ServiceRequirement::Session { durable: true },
        ServiceRequirement::Retrieval {
            pipeline_id: id(60),
        },
        ServiceRequirement::Checkpointer { durable: true },
        ServiceRequirement::Cache { durable: false },
        ServiceRequirement::Telemetry {
            signals: BTreeSet::from(["traces".into()]),
        },
        ServiceRequirement::Custom {
            adapter: key("vector_store"),
            config: BTreeMap::new(),
        },
    ];
    for service in services {
        round_trip(service);
    }

    let nodes = vec![
        WorkflowNodeSpec::Agent(AgentNodeSpec {
            agent: local_agent,
            input_mapping: BTreeMap::new(),
            output_mapping: BTreeMap::new(),
        }),
        WorkflowNodeSpec::Team(TeamNodeSpec {
            team: local_team,
            input_mapping: BTreeMap::new(),
            output_mapping: BTreeMap::new(),
        }),
        WorkflowNodeSpec::Subgraph(SubgraphNodeSpec {
            workflow: local_workflow,
            parent_to_child: BTreeMap::new(),
            child_to_parent: BTreeMap::new(),
            share_by_name: false,
        }),
        WorkflowNodeSpec::Action(Box::new(ActionSpec::Set(ActionConfig::default()))),
        WorkflowNodeSpec::Function(ExtensionNodeSpec {
            extension: extension.clone(),
            allowed_children: BTreeSet::new(),
            stable_run_ids: true,
        }),
        WorkflowNodeSpec::Passthrough,
    ];
    for node in nodes {
        round_trip(node);
    }

    for policy in [
        ActionErrorPolicy::Stop,
        ActionErrorPolicy::Continue,
        ActionErrorPolicy::Retry(retry()),
        ActionErrorPolicy::Fallback(json!(null)),
    ] {
        round_trip(policy);
    }
    let end = WorkflowTarget::End;
    for edge in [
        WorkflowEdge::Entry {
            targets: vec![id(101)],
        },
        WorkflowEdge::Direct {
            source: id(101),
            target: end.clone(),
        },
        WorkflowEdge::Conditional {
            source: id(101),
            router: RouterSpec::ErrorPresence,
            routes: BTreeMap::from([("error".into(), end)]),
        },
    ] {
        round_trip(edge);
    }
    for target in [WorkflowTarget::Node(id(101)), WorkflowTarget::End] {
        round_trip(target);
    }

    let routers = vec![
        RouterSpec::StateField {
            field: "route".into(),
        },
        RouterSpec::BooleanField { field: "ok".into() },
        RouterSpec::ToolCallPresence { tool_id: id(30) },
        RouterSpec::MaximumIterations { maximum: 5 },
        RouterSpec::ErrorPresence,
        RouterSpec::Expression {
            expression: "state.score > 0".into(),
        },
        RouterSpec::Extension {
            extension: extension.clone(),
        },
    ];
    for router in routers {
        round_trip(router);
    }
    for reducer in [
        StateReducer::Overwrite,
        StateReducer::Append,
        StateReducer::NumericSum,
        StateReducer::MessageMerge,
        StateReducer::Extension {
            extension: extension.clone(),
        },
    ] {
        round_trip(reducer);
    }
    for fan_in in [
        FanInMode::Collect,
        FanInMode::MapMerge,
        FanInMode::First,
        FanInMode::Extension {
            extension: extension.clone(),
        },
    ] {
        round_trip(fan_in);
    }

    let members = vec![id(51), id(52)];
    let topologies = vec![
        TeamTopologyDefinition::Supervisor {
            coordinator: id(51),
            mode: SupervisorMode::Hybrid,
        },
        TeamTopologyDefinition::Sequential {
            order: members.clone(),
        },
        TeamTopologyDefinition::Parallel {
            members: members.clone(),
            join: ParallelJoinPolicy {
                completion: ParallelCompletion::All,
                result_order: ParallelResultOrder::MemberOrder,
                failure: TeamFailurePolicy::FailFast,
            },
        },
        TeamTopologyDefinition::Router {
            router: id(51),
            routes: vec![],
        },
        TeamTopologyDefinition::Graph {
            entry: id(51),
            exits: vec![id(52)],
        },
    ];
    for topology in topologies {
        round_trip(topology);
    }
    for merge in [
        MergePolicy::Discard,
        MergePolicy::LastWriterWins,
        MergePolicy::Namespaced,
        MergePolicy::Extension { extension },
    ] {
        round_trip(merge);
    }

    for confirmation in [
        ConfirmationPolicy::Never,
        ConfirmationPolicy::Always,
        ConfirmationPolicy::Selected(BTreeSet::from([id(30)])),
    ] {
        round_trip(confirmation);
    }
    for compaction in [
        ContextCompactionPolicy::None,
        ContextCompactionPolicy::SlidingWindow { max_messages: 10 },
        ContextCompactionPolicy::Summarize { max_tokens: 100 },
    ] {
        round_trip(compaction);
    }
}

#[test]
fn unknown_major_versions_and_invalid_keys_are_rejected_with_stable_codes() {
    let mut value = serde_json::to_value(project()).unwrap();
    value["schema_version"] = json!("2.0");
    let error = serde_json::from_value::<StudioProjectDocument>(value)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("schema_version_unsupported_major"),
        "{error}"
    );

    let error = serde_json::from_value::<StableKey>(json!("Not valid"))
        .unwrap_err()
        .to_string();
    assert!(error.contains("stable_key_invalid"), "{error}");

    let mut value = serde_json::to_value(project()).unwrap();
    value["unscoped_future_field"] = json!(true);
    let error = serde_json::from_value::<StudioProjectDocument>(value)
        .unwrap_err()
        .to_string();
    assert!(error.contains("unknown field"), "{error}");
}

#[test]
fn namespaced_vendor_extensions_survive_round_trip() {
    let mut project = project();
    project
        .vendor_extensions
        .insert("zavora.preview".into(), json!({"enabled": true}));
    round_trip(project);
}

fn validation_codes(project: &StudioProjectDocument) -> Vec<String> {
    validate_document(project)
        .into_iter()
        .map(|finding| finding.code)
        .collect()
}

#[test]
fn the_canonical_fixture_has_no_structural_findings() {
    assert_eq!(validate_document(&project()), vec![]);
}

#[test]
fn duplicate_component_identity_is_rejected_with_a_stable_code() {
    let mut project = project();
    let duplicate = id(10);
    project
        .workflows
        .insert(duplicate, graph_workflow(duplicate, duplicate));
    assert!(validation_codes(&project).contains(&"identity.duplicate".to_string()));
}

#[test]
fn an_embedded_id_cannot_disagree_with_its_map_key() {
    let mut project = project();
    project.agents.get_mut(&id(10)).unwrap().id = id(11);
    assert!(validation_codes(&project).contains(&"identity.map_key_mismatch".to_string()));
}

#[test]
fn dangling_local_references_are_rejected_with_a_stable_code() {
    let mut project = project();
    project.entrypoints.get_mut(&id(40)).unwrap().runnable =
        RunnableRef::Workflow(ComponentSourceRef::Local {
            component_id: id(999),
        });
    let findings = validate_document(&project);
    assert!(
        findings
            .iter()
            .any(|finding| finding.code == "reference.dangling"
                && finding.path == format!("entrypoints.{}.runnable", id(40))),
        "{findings:#?}"
    );
}

#[test]
fn a_workflow_node_cannot_claim_one_kind_and_reference_another() {
    let mut project = project();
    let WorkflowSpec::Declarative(graph) = &mut project.workflows.get_mut(&id(20)).unwrap().spec
    else {
        panic!("fixture graph");
    };
    let node = graph.nodes.get_mut(&id(101)).unwrap();
    node.spec = WorkflowNodeSpec::Agent(AgentNodeSpec {
        agent: RunnableRef::Workflow(ComponentSourceRef::Local {
            component_id: id(20),
        }),
        input_mapping: Default::default(),
        output_mapping: Default::default(),
    });
    assert!(validation_codes(&project).contains(&"reference.kind_mismatch".to_string()));
}

#[test]
fn declarative_graph_topology_and_reducers_fail_with_stable_findings() {
    let mut document = project();
    let workflow_id = id(20);
    let WorkflowSpec::Declarative(graph) =
        &mut document.workflows.get_mut(&workflow_id).unwrap().spec
    else {
        panic!("fixture workflow is declarative")
    };
    graph.edges.retain(|edge| {
        !matches!(
            edge,
            WorkflowEdge::Direct {
                target: WorkflowTarget::End,
                ..
            }
        )
    });
    let unreachable_id = id(102);
    let mut unreachable = graph.nodes.values().next().unwrap().clone();
    unreachable.id = unreachable_id;
    unreachable.runtime_name = key("unreachable");
    graph.nodes.insert(unreachable_id, unreachable);
    graph.state.channels.insert(
        "count".into(),
        StateChannelDefinition {
            schema: json!({"type": "number"}),
            default: Some(json!([])),
            reducer: StateReducer::NumericSum,
            checkpointed: true,
        },
    );

    let codes = validate_document(&document)
        .into_iter()
        .map(|finding| finding.code)
        .collect::<BTreeSet<_>>();
    assert!(codes.contains("workflow.terminal_missing"));
    assert!(codes.contains("workflow.node_unreachable"));
    assert!(codes.contains("workflow.reducer_default_mismatch"));
}

#[test]
fn vendor_data_requires_an_explicit_namespace() {
    let mut project = project();
    project
        .vendor_extensions
        .insert("preview".into(), json!(true));
    assert!(validation_codes(&project).contains(&"extension.namespace_invalid".to_string()));
}

#[test]
fn bundle_identity_duplicate_keys_and_digest_format_fail_with_stable_codes() {
    let mut bundle = StudioProjectBundle {
        project: project(),
        layout: layout(),
    };
    bundle.layout.project_id = id(999);
    assert!(
        validate_bundle(&bundle)
            .iter()
            .any(|finding| finding.code == "layout.project_mismatch")
    );

    let mut project = project();
    let duplicate = project.entrypoints.get(&id(40)).unwrap().clone();
    let mut second = duplicate;
    second.id = id(41);
    project.entrypoints.insert(id(41), second);
    assert!(
        validate_document(&project)
            .iter()
            .any(|finding| finding.code == "identity.duplicate_key")
    );

    let error = serde_json::from_value::<Sha256Digest>(json!("ABC"))
        .unwrap_err()
        .to_string();
    assert!(error.contains("sha256_digest_invalid"), "{error}");
}

#[test]
fn moving_a_node_changes_layout_but_not_execution() {
    let project = project();
    let mut layout = layout();
    let executable_before = executable_checksum(&project).unwrap();
    let layout_before = layout_checksum(&layout).unwrap();

    layout
        .canvases
        .get_mut(&id(20))
        .unwrap()
        .nodes
        .get_mut(&id(101))
        .unwrap()
        .x += 50.0;

    assert_eq!(executable_checksum(&project).unwrap(), executable_before);
    assert_ne!(layout_checksum(&layout).unwrap(), layout_before);
}

#[test]
fn prompt_edge_policy_entrypoint_and_requirement_changes_are_executable() {
    let base = project();
    let expected = executable_checksum(&base).unwrap();

    let mut prompt = base.clone();
    let AgentSpec::Llm(spec) = &mut prompt.agents.get_mut(&id(10)).unwrap().spec else {
        panic!("fixture llm");
    };
    spec.core.prompt.instruction = InstructionBinding::Static("Changed".into());

    let mut edge = base.clone();
    let WorkflowSpec::Declarative(graph) = &mut edge.workflows.get_mut(&id(20)).unwrap().spec
    else {
        panic!("fixture graph");
    };
    graph.edges.reverse();

    let mut policy = base.clone();
    policy
        .entrypoints
        .get_mut(&id(40))
        .unwrap()
        .invocation
        .max_transfer_depth += 1;

    let mut entrypoint = base.clone();
    entrypoint
        .entrypoints
        .get_mut(&id(40))
        .unwrap()
        .interface
        .input
        .max_payload_bytes = Some(100);

    let mut requirement = base.clone();
    requirement
        .credential_requirements
        .get_mut(&key("openai_key"))
        .unwrap()
        .allowed_scopes
        .insert("responses.write".into());

    for changed in [prompt, edge, policy, entrypoint, requirement] {
        assert_ne!(executable_checksum(&changed).unwrap(), expected);
    }
}

#[test]
fn normalization_sorts_nested_json_objects() {
    let mut first = project();
    first.vendor_extensions.insert(
        "zavora.order".into(),
        serde_json::from_str(r#"{"b":2,"a":{"d":4,"c":3}}"#).unwrap(),
    );
    let mut second = project();
    second.vendor_extensions.insert(
        "zavora.order".into(),
        serde_json::from_str(r#"{"a":{"c":3,"d":4},"b":2}"#).unwrap(),
    );
    assert_eq!(
        executable_checksum(&first).unwrap(),
        executable_checksum(&second).unwrap()
    );

    second
        .vendor_extensions
        .insert("zavora.other".into(), json!(true));
    assert_ne!(
        executable_checksum(&first).unwrap(),
        executable_checksum(&second).unwrap()
    );
}

const V1_CHATBOT: &str = include_str!("fixtures/v1_chatbot.json");
const V1_SEQUENTIAL: &str = include_str!("fixtures/v1_sequential.json");
const V1_FULL: &str = include_str!("../../adk-studio/tests/fixtures/baseline/v1_full_surface.json");
const NEXT_FULL: &str =
    include_str!("../../adk-studio/tests/fixtures/baseline/studio_next_full_surface.json");

#[test]
fn reviewed_v1_templates_import_without_fictional_agent_kinds() {
    let chatbot = preview_v1(V1_CHATBOT, &ImportOptions::default()).unwrap();
    assert!(
        chatbot.report.can_commit(),
        "{:#?}",
        chatbot.report.blockers
    );
    assert!(validate_bundle(&chatbot.bundle).is_empty());
    assert_eq!(chatbot.bundle.project.agents.len(), 1);
    assert_eq!(chatbot.bundle.project.workflows.len(), 1);

    let sequential = preview_v1(V1_SEQUENTIAL, &ImportOptions::default()).unwrap();
    assert!(
        sequential.report.can_commit(),
        "{:#?}",
        sequential.report.blockers
    );
    assert_eq!(sequential.bundle.project.agents.len(), 3);
    assert!(
        sequential
            .bundle
            .project
            .agents
            .values()
            .all(|agent| { matches!(agent.spec, AgentSpec::Llm(_)) })
    );
}

#[test]
fn v1_model_router_keeps_targets_internal_to_one_outer_workflow_node() {
    let source = json!({
        "version": "1.0",
        "name": "Router probe",
        "agents": {
            "normal": {
                "type": "llm",
                "model": "gpt-5-mini",
                "instruction": "Handle normal work"
            },
            "router": {
                "type": "router",
                "model": "gpt-5-mini",
                "instruction": "Choose the best specialist",
                "routes": [
                    {"condition": "urgent", "target": "urgent"},
                    {"condition": "otherwise", "target": "normal"}
                ]
            },
            "urgent": {
                "type": "llm",
                "model": "gpt-5-mini",
                "instruction": "Handle urgent work"
            }
        },
        "workflow": {
            "type": "graph",
            "edges": [
                {"from": "START", "to": "router"},
                {"from": "router", "to": "urgent", "condition": "urgent"},
                {"from": "router", "to": "normal", "condition": "otherwise"},
                {"from": "urgent", "to": "END"},
                {"from": "normal", "to": "END"}
            ]
        }
    });
    let preview = preview_v1(&source.to_string(), &ImportOptions::default()).unwrap();
    assert!(
        preview.report.can_commit(),
        "{:#?}",
        preview.report.blockers
    );
    assert!(validate_bundle(&preview.bundle).is_empty());

    let router = preview
        .bundle
        .project
        .agents
        .values()
        .find(|agent| agent.name == "router")
        .expect("router imported");
    let AgentSpec::LlmConditional(router) = &router.spec else {
        panic!("legacy router must remain model-driven");
    };
    assert_eq!(
        router.instruction,
        InstructionBinding::Static("Choose the best specialist".into())
    );
    assert_eq!(router.routes.len(), 2);

    let workflow = preview.bundle.project.workflows.values().next().unwrap();
    let WorkflowSpec::Declarative(graph) = &workflow.spec else {
        panic!("legacy workflow must be declarative");
    };
    assert_eq!(
        graph.nodes.len(),
        1,
        "router targets execute inside the router"
    );
    assert_eq!(graph.nodes.values().next().unwrap().name, "router");
    assert_eq!(graph.edges.len(), 2, "START -> router -> END only");
    assert!(matches!(graph.edges[0], WorkflowEdge::Entry { .. }));
    assert!(matches!(
        graph.edges[1],
        WorkflowEdge::Direct {
            target: WorkflowTarget::End,
            ..
        }
    ));
}

#[test]
fn v1_composite_members_are_not_double_scheduled_by_the_outer_workflow() {
    let source = json!({
        "version": "1.0",
        "name": "Composite probe",
        "agents": {
            "first": {"type": "llm", "model": "gpt-5-mini", "instruction": "First"},
            "second": {"type": "llm", "model": "gpt-5-mini", "instruction": "Second"},
            "pipeline": {"type": "sequential", "sub_agents": ["first", "second"]}
        },
        "workflow": {
            "type": "graph",
            "edges": [
                {"from": "START", "to": "pipeline"},
                {"from": "pipeline", "to": "END"}
            ]
        }
    });
    let preview = preview_v1(&source.to_string(), &ImportOptions::default()).unwrap();
    assert!(
        preview.report.can_commit(),
        "{:#?}",
        preview.report.blockers
    );
    let workflow = preview.bundle.project.workflows.values().next().unwrap();
    let WorkflowSpec::Declarative(graph) = &workflow.spec else {
        panic!("declarative graph");
    };
    assert_eq!(graph.nodes.len(), 1);
    assert_eq!(graph.nodes.values().next().unwrap().name, "pipeline");
    assert_eq!(preview.bundle.project.agents.len(), 3);
}

#[test]
fn v1_graph_marker_becomes_the_workflow_and_tool_agent_fails_closed() {
    let graph_source = json!({
        "version": "1.0",
        "name": "Graph marker probe",
        "agents": {
            "graph": {"type": "graph"},
            "worker": {"type": "llm", "model": "gpt-5-mini", "instruction": "Work"}
        },
        "workflow": {
            "type": "graph",
            "edges": [
                {"from": "START", "to": "worker"},
                {"from": "worker", "to": "END"}
            ]
        }
    });
    let graph = preview_v1(&graph_source.to_string(), &ImportOptions::default()).unwrap();
    assert!(graph.report.can_commit(), "{:#?}", graph.report.blockers);
    assert_eq!(graph.bundle.project.agents.len(), 1);
    assert!(
        graph
            .bundle
            .project
            .agents
            .values()
            .all(|agent| agent.name != "graph")
    );
    assert!(graph.report.transformed_fields.iter().any(|field| {
        field.source_path == "$.agents.graph.type"
            && field.target_path == "$.project.workflows.main"
    }));

    let tool_source = json!({
        "version": "1.0",
        "name": "Tool agent probe",
        "agents": {"tool_runner": {"type": "tool", "instruction": "Run it"}},
        "workflow": {
            "type": "graph",
            "edges": [
                {"from": "START", "to": "tool_runner"},
                {"from": "tool_runner", "to": "END"}
            ]
        }
    });
    let tool = preview_v1(&tool_source.to_string(), &ImportOptions::default()).unwrap();
    assert!(!tool.report.can_commit());
    assert!(tool.bundle.project.agents.is_empty());
    assert!(
        tool.report
            .blockers
            .iter()
            .any(|issue| { issue.code == "migration.tool_agent_requires_adapter" })
    );
}

#[test]
fn v1_full_surface_fails_closed_and_archives_the_source() {
    let preview = preview_v1(V1_FULL, &ImportOptions::default()).unwrap();
    let codes: BTreeSet<_> = preview
        .report
        .blockers
        .iter()
        .map(|issue| issue.code.as_str())
        .collect();
    assert!(codes.contains("migration.plaintext_credentials"));
    assert!(codes.contains("migration.tool_agent_requires_adapter"));
    assert!(codes.contains("migration.custom_agent_source_missing"));
    assert!(codes.contains("migration.tool_adapter_unresolved"));
    assert!(!preview.report.can_commit());
    assert_eq!(preview.report.attachments.len(), 1);

    let executable = serde_json::to_string(&preview.bundle.project).unwrap();
    assert!(!executable.contains("PLAINTEXT_SENTINEL_DO_NOT_USE"));
    assert!(
        serde_json::to_string(&preview.report.attachments[0])
            .unwrap()
            .contains("PLAINTEXT_SENTINEL_DO_NOT_USE"),
        "blocked source remains available only as the explicit archive attachment"
    );
}

#[test]
fn studio_next_triggers_become_activations_and_never_noop_nodes() {
    let preview = preview_studio_next(NEXT_FULL, &ImportOptions::default()).unwrap();
    assert!(
        preview
            .report
            .transformed_fields
            .iter()
            .any(|field| field.transformation.contains("no-op node"))
    );
    assert!(
        preview
            .bundle
            .project
            .entrypoints
            .values()
            .any(|entrypoint| { !entrypoint.activations.is_empty() })
    );
    for workflow in preview.bundle.project.workflows.values() {
        let WorkflowSpec::Declarative(graph) = &workflow.spec else {
            continue;
        };
        assert!(graph.nodes.values().all(|node| {
            !matches!(node.spec, WorkflowNodeSpec::Passthrough)
                && node.name != "START"
                && node.name != "END"
                && node.name != "Manual"
        }));
    }
    let codes: BTreeSet<_> = preview
        .report
        .blockers
        .iter()
        .map(|issue| issue.code.as_str())
        .collect();
    assert!(codes.contains("migration.remote_endpoint_missing"));
    assert!(codes.contains("migration.multiple_team_topologies"));
    assert!(!preview.report.can_commit());
}

#[test]
fn import_previews_are_byte_for_byte_deterministic() {
    for (source, next) in [(V1_CHATBOT, false), (V1_FULL, false), (NEXT_FULL, true)] {
        let first = if next {
            preview_studio_next(
                source,
                &ImportOptions {
                    archive_source: true,
                },
            )
            .unwrap()
        } else {
            preview_v1(
                source,
                &ImportOptions {
                    archive_source: true,
                },
            )
            .unwrap()
        };
        let second = if next {
            preview_studio_next(
                source,
                &ImportOptions {
                    archive_source: true,
                },
            )
            .unwrap()
        } else {
            preview_v1(
                source,
                &ImportOptions {
                    archive_source: true,
                },
            )
            .unwrap()
        };
        assert_eq!(
            normalized_json(&first).unwrap(),
            normalized_json(&second).unwrap()
        );
        assert_eq!(
            executable_checksum(&first.bundle.project).unwrap(),
            executable_checksum(&second.bundle.project).unwrap()
        );
    }
}

fn report_summary(report: &MigrationReport) -> serde_json::Value {
    let blocker_codes: BTreeSet<_> = report
        .blockers
        .iter()
        .map(|issue| issue.code.clone())
        .collect();
    json!({
        "source_kind": report.source_kind,
        "source_version": report.source_version,
        "can_commit": report.can_commit(),
        "mapped_count": report.mapped_fields.len(),
        "transformed_count": report.transformed_fields.len(),
        "blocker_count": report.blockers.len(),
        "blocker_codes": blocker_codes,
    })
}

#[test]
fn full_surface_migration_reports_match_reviewed_golden_summaries() {
    let cases = [
        (
            preview_v1(V1_FULL, &ImportOptions::default()).unwrap(),
            include_str!("fixtures/v1-full-migration-report.json"),
        ),
        (
            preview_studio_next(NEXT_FULL, &ImportOptions::default()).unwrap(),
            include_str!("fixtures/studio-next-full-migration-report.json"),
        ),
    ];
    for (preview, expected) in cases {
        let expected: serde_json::Value = serde_json::from_str(expected).unwrap();
        assert_eq!(report_summary(&preview.report), expected);
    }
}

#[test]
fn canonical_authoring_projection_creates_and_round_trips_llm_agents() {
    let project_id = id(1_000);
    let agent_id = id(1_001);
    let entrypoint_id = id(1_002);
    let mut bundle = CanonicalAuthoringProject::blank(project_id, "Authoring probe");
    let authoring = CanonicalAuthoringProject {
        schema_version: "1.0".into(),
        project_id,
        name: "Authoring probe".into(),
        description: "One editable LLM".into(),
        agents: vec![
            AuthoringLlmAgent {
                id: agent_id,
                name: "Assistant".into(),
                description: "Helpful".into(),
                provider: "openai".into(),
                model: "gpt-5-mini".into(),
                instruction: "Answer clearly.".into(),
                temperature: Some(0.2),
                max_output_tokens: Some(512),
                x: 320.0,
                y: 176.0,
            }
            .into(),
        ],
        entrypoints: vec![AuthoringManualEntrypoint {
            id: entrypoint_id,
            activation_id: id(1_003),
            key: "main".into(),
            name: "Main".into(),
            mode: AuthoringManualMode::Conversation,
            agent_id: Some(agent_id),
            workflow_id: None,
            team_id: None,
            starters: None,
        }],
        toolsets: vec![],
        tests: Some(Vec::new()),
        workflows: Vec::new(),
        teams: Vec::new(),
    };
    authoring.apply_to(&mut bundle).unwrap();
    assert!(validate_bundle(&bundle).is_empty());
    assert_eq!(
        CanonicalAuthoringProject::from_bundle(&bundle).unwrap(),
        authoring
    );

    let executable = executable_checksum(&bundle.project).unwrap();
    let mut moved = authoring.clone();
    moved.agents[0].x += 64.0;
    moved.apply_to(&mut bundle).unwrap();
    assert_eq!(executable_checksum(&bundle.project).unwrap(), executable);
}

fn project_with_a_tool_server() -> (StudioProjectBundle, CanonicalAuthoringProject) {
    let project_id = id(1_100);
    let agent_id = id(1_101);
    let toolset_id = id(1_104);
    let bundle = CanonicalAuthoringProject::blank(project_id, "Tools probe");
    let mut agent: AuthoringAgent = AuthoringLlmAgent {
        id: agent_id,
        name: "Assistant".into(),
        description: String::new(),
        provider: "anthropic".into(),
        model: "claude-opus-5-5".into(),
        instruction: "Use the tools.".into(),
        temperature: None,
        max_output_tokens: None,
        x: 320.0,
        y: 176.0,
    }
    .into();
    agent.toolsets = vec![toolset_id];
    let authoring = CanonicalAuthoringProject {
        schema_version: "1.0".into(),
        project_id,
        name: "Tools probe".into(),
        description: String::new(),
        agents: vec![agent],
        entrypoints: vec![AuthoringManualEntrypoint {
            id: id(1_102),
            activation_id: id(1_103),
            key: "main".into(),
            name: "Main".into(),
            mode: AuthoringManualMode::Conversation,
            agent_id: Some(agent_id),
            workflow_id: None,
            team_id: None,
            starters: None,
        }],
        toolsets: vec![AuthoringToolset {
            id: toolset_id,
            key: "github".into(),
            name: "GitHub".into(),
            command: "npx".into(),
            arguments: vec!["-y".into(), "@modelcontextprotocol/server-github".into()],
            credentials: vec!["github_token".into()],
            url: None,
            headers: vec![],
            builtin: None,
        }],
        tests: Some(Vec::new()),
        workflows: Vec::new(),
        teams: Vec::new(),
    };
    (bundle, authoring)
}

#[test]
fn canonical_authoring_round_trips_remote_servers_and_per_server_approvals() {
    let (mut bundle, mut authoring) = project_with_a_tool_server();
    let remote_id = id(1_105);
    authoring.toolsets.push(AuthoringToolset {
        id: remote_id,
        key: "crm".into(),
        name: "CRM".into(),
        command: String::new(),
        arguments: vec![],
        credentials: vec![],
        url: Some("https://mcp.example.com/v1".into()),
        headers: vec![AuthoringToolsetHeader {
            name: "Authorization".into(),
            credential: "crm_token".into(),
            prefix: "Bearer ".into(),
        }],
        builtin: None,
    });
    let agent = &mut authoring.agents[0];
    agent.toolsets.push(remote_id);
    agent.ask_toolsets = vec![
        AuthoringToolsetApproval { toolset_id: remote_id, tools: vec![] },
        AuthoringToolsetApproval { toolset_id: id(1_104), tools: vec!["create_issue".into()] },
    ];
    authoring.apply_to(&mut bundle).unwrap();
    assert!(validate_bundle(&bundle).is_empty(), "{:?}", validate_bundle(&bundle));
    let read_back = CanonicalAuthoringProject::from_bundle(&bundle).unwrap();
    let mut expected = authoring.clone();
    // Read back in the order the agent references its servers.
    let order = expected.agents[0].toolsets.clone();
    expected.agents[0]
        .ask_toolsets
        .sort_by_key(|approval| order.iter().position(|id| *id == approval.toolset_id));
    assert_eq!(read_back, expected);

    // In the file: a remote spec whose header names a declared credential
    // slot, and confirmations on the agent's references.
    assert!(matches!(
        &bundle.project.toolsets[&remote_id].spec,
        ToolsetSpec::McpRemote { url, headers }
            if url == "https://mcp.example.com/v1"
                && headers[0].credential.key.as_str() == "crm_token"
                && headers[0].prefix == "Bearer "
    ));
    assert!(bundle.project.credential_requirements.contains_key(&StableKey::new("crm_token").unwrap()));
    let AgentSpec::Llm(spec) = &bundle.project.agents[&id(1_101)].spec else {
        panic!("llm agent");
    };
    let confirmation = |toolset| {
        spec.core
            .toolsets
            .iter()
            .find(|reference| reference.toolset_id == toolset)
            .map(|reference| reference.confirmation.clone())
            .unwrap()
    };
    assert_eq!(confirmation(remote_id), ToolsetConfirmation::All);
    assert_eq!(
        confirmation(id(1_104)),
        ToolsetConfirmation::Tools(["create_issue".to_string()].into_iter().collect())
    );

    // A reference with no confirmation is written exactly as before.
    let json = serde_json::to_value(ToolsetRef::new(remote_id)).unwrap();
    assert_eq!(json, serde_json::json!({"toolset_id": remote_id}));
    let old: ToolsetRef = serde_json::from_value(serde_json::json!({"toolset_id": remote_id})).unwrap();
    assert_eq!(old.confirmation, ToolsetConfirmation::Never);
}

#[test]
fn canonical_authoring_round_trips_mcp_tool_servers() {
    let (mut bundle, authoring) = project_with_a_tool_server();
    authoring.apply_to(&mut bundle).unwrap();
    assert!(validate_bundle(&bundle).is_empty());
    assert_eq!(
        CanonicalAuthoringProject::from_bundle(&bundle).unwrap(),
        authoring
    );

    // The file holds a canonical MCP toolset the agent references, and the
    // credential is a named slot, never a value.
    let toolset = &bundle.project.toolsets[&id(1_104)];
    assert!(matches!(
        &toolset.spec,
        ToolsetSpec::Mcp { command, arguments, credentials }
            if command == "npx" && arguments.len() == 2 && credentials[0].key.as_str() == "github_token"
    ));
    let AgentSpec::Llm(spec) = &bundle.project.agents[&id(1_101)].spec else {
        panic!("llm agent");
    };
    assert_eq!(spec.core.toolsets[0].toolset_id, id(1_104));
    assert!(
        bundle
            .project
            .credential_requirements
            .contains_key(&StableKey::new("github_token").unwrap())
    );
}

#[test]
fn editing_keeps_what_the_inspector_does_not_show_about_a_tool_server() {
    let (mut bundle, authoring) = project_with_a_tool_server();
    authoring.apply_to(&mut bundle).unwrap();
    // Written by hand into the file: a note on the server and a better
    // description of its credential.
    bundle
        .project
        .toolsets
        .get_mut(&id(1_104))
        .unwrap()
        .annotations
        .insert("owner".into(), "platform".into());
    bundle
        .project
        .credential_requirements
        .get_mut(&StableKey::new("github_token").unwrap())
        .unwrap()
        .description = "Fine-grained token with read access to issues".into();

    let mut edited = CanonicalAuthoringProject::from_bundle(&bundle).unwrap();
    edited.toolsets[0].name = "GitHub issues".into();
    edited.apply_to(&mut bundle).unwrap();

    let toolset = &bundle.project.toolsets[&id(1_104)];
    assert_eq!(toolset.name, "GitHub issues");
    assert_eq!(toolset.annotations["owner"], "platform");
    assert_eq!(
        bundle.project.credential_requirements[&StableKey::new("github_token").unwrap()]
            .description,
        "Fine-grained token with read access to issues"
    );

    // Detaching the server and removing it drops its credential slot too.
    edited.agents[0].toolsets.clear();
    edited.toolsets.clear();
    edited.apply_to(&mut bundle).unwrap();
    assert!(bundle.project.toolsets.is_empty());
    assert_eq!(bundle.project.credential_requirements.len(), 1);
}

#[test]
fn the_editor_refuses_toolset_kinds_and_owners_it_cannot_show() {
    let (mut bundle, authoring) = project_with_a_tool_server();
    authoring.apply_to(&mut bundle).unwrap();
    bundle.project.toolsets.get_mut(&id(1_104)).unwrap().spec =
        ToolsetSpec::Static { tools: vec![] };
    assert_eq!(
        CanonicalAuthoringProject::from_bundle(&bundle)
            .unwrap_err()
            .code,
        "authoring.toolset_kind_unsupported"
    );

    // Only agents that run a model loop take tool servers.
    let (mut bundle, mut authoring) = project_with_a_tool_server();
    let mut sequence = authored_agent(id(1_110), "Pipeline", AuthoringAgentKind::Sequential);
    sequence.toolsets = vec![id(1_104)];
    authoring.agents.push(sequence);
    assert_eq!(
        authoring.apply_to(&mut bundle).unwrap_err().code,
        "authoring.kind_fields_incompatible"
    );
}

fn authored_agent(id: Uuid, name: &str, kind: AuthoringAgentKind) -> AuthoringAgent {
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
        ask_before_tools: false,
        ask_toolsets: Vec::new(),
        x: 0.0,
        y: 0.0,
        toolsets: vec![],
    }
}

fn local_agent(component_id: Uuid) -> AuthoringRunnableRef {
    AuthoringRunnableRef {
        kind: AuthoringRunnableKind::Agent,
        component_id,
    }
}

#[test]
fn canonical_authoring_round_trips_every_sprint_seven_agent_kind() {
    let project_id = id(1_100);
    let leaf_a = id(1_101);
    let leaf_b = id(1_102);
    let code = id(1_103);
    let sequential = id(1_104);
    let parallel = id(1_105);
    let loop_id = id(1_106);
    let conditional = id(1_107);
    let llm_conditional = id(1_108);
    let mut llm_a = authored_agent(leaf_a, "Research", AuthoringAgentKind::Llm);
    llm_a.provider = Some("openai".into());
    llm_a.model = Some("gpt-5-mini".into());
    llm_a.instruction = Some("Research.".into());
    let mut llm_b = authored_agent(leaf_b, "Write", AuthoringAgentKind::Llm);
    llm_b.provider = Some("openai".into());
    llm_b.model = Some("gpt-5-mini".into());
    llm_b.instruction = Some("Write.".into());
    let mut codeact = authored_agent(code, "Code", AuthoringAgentKind::CodeAct);
    codeact.provider = Some("openai".into());
    codeact.model = Some("gpt-5-mini".into());
    codeact.instruction = Some("Use code.".into());
    codeact.code_runtime = Some("python".into());
    codeact.max_error_chars = Some(4_096);
    let mut sequence = authored_agent(sequential, "Pipeline", AuthoringAgentKind::Sequential);
    sequence.members = vec![local_agent(leaf_a), local_agent(leaf_b)];
    let mut fanout = authored_agent(parallel, "Fan out", AuthoringAgentKind::Parallel);
    fanout.members = vec![local_agent(leaf_a), local_agent(leaf_b)];
    fanout.shared_state = Some(AuthoringSharedStatePolicy::Merge);
    let mut repeat = authored_agent(loop_id, "Repeat", AuthoringAgentKind::Loop);
    repeat.members = vec![local_agent(leaf_a)];
    repeat.max_iterations = Some(3);
    let mut branch = authored_agent(conditional, "Branch", AuthoringAgentKind::Conditional);
    branch.condition = Some("state.enabled == true".into());
    branch.if_true = Some(local_agent(leaf_a));
    branch.if_false = Some(local_agent(leaf_b));
    let mut router = authored_agent(
        llm_conditional,
        "Intent router",
        AuthoringAgentKind::LlmConditional,
    );
    router.provider = Some("openai".into());
    router.model = Some("gpt-5-mini".into());
    router.instruction = Some("Return research or write.".into());
    router.routes = vec![
        AuthoringRoute {
            label: "research".into(),
            runnable: local_agent(leaf_a),
        },
        AuthoringRoute {
            label: "write".into(),
            runnable: local_agent(leaf_b),
        },
    ];
    router.default_route = Some(local_agent(leaf_b));
    let authoring = CanonicalAuthoringProject {
        schema_version: "1.0".into(),
        project_id,
        name: "All agent kinds".into(),
        description: String::new(),
        agents: vec![
            llm_a, llm_b, codeact, sequence, fanout, repeat, branch, router,
        ],
        entrypoints: vec![AuthoringManualEntrypoint {
            id: id(1_109),
            activation_id: id(1_110),
            key: "run".into(),
            name: "Run".into(),
            mode: AuthoringManualMode::SingleTurn,
            agent_id: Some(sequential),
            workflow_id: None,
            team_id: None,
            starters: None,
        }],
        toolsets: vec![],
        tests: Some(Vec::new()),
        workflows: Vec::new(),
        teams: Vec::new(),
    };
    let mut bundle = CanonicalAuthoringProject::blank(project_id, "All agent kinds");
    authoring.apply_to(&mut bundle).unwrap();
    assert!(validate_bundle(&bundle).is_empty());
    assert_eq!(
        CanonicalAuthoringProject::from_bundle(&bundle).unwrap(),
        authoring
    );
}

#[test]
fn agent_composition_cycles_and_invalid_bounds_have_stable_findings() {
    let project_id = id(1_200);
    let first = id(1_201);
    let second = id(1_202);
    let mut a = authored_agent(first, "A", AuthoringAgentKind::Sequential);
    a.members = vec![local_agent(second)];
    let mut b = authored_agent(second, "B", AuthoringAgentKind::Loop);
    b.members = vec![local_agent(first)];
    b.max_iterations = Some(0);
    let authoring = CanonicalAuthoringProject {
        schema_version: "1.0".into(),
        project_id,
        name: "Invalid composition".into(),
        description: String::new(),
        agents: vec![a, b],
        entrypoints: vec![AuthoringManualEntrypoint {
            id: id(1_203),
            activation_id: id(1_204),
            key: "run".into(),
            name: "Run".into(),
            mode: AuthoringManualMode::SingleTurn,
            agent_id: Some(first),
            workflow_id: None,
            team_id: None,
            starters: None,
        }],
        toolsets: vec![],
        tests: Some(Vec::new()),
        workflows: Vec::new(),
        teams: Vec::new(),
    };
    let mut bundle = CanonicalAuthoringProject::blank(project_id, "Invalid composition");
    authoring.apply_to(&mut bundle).unwrap();
    let codes = validate_bundle(&bundle)
        .into_iter()
        .map(|finding| finding.code)
        .collect::<BTreeSet<_>>();
    assert!(codes.contains("agent.composition_cycle"));
    assert!(codes.contains("agent.loop_bound_invalid"));
}

/// Checksums already stored beside canonical revisions must never move: these
/// documents contain integral and fractional floats, nested vendor JSON, and
/// imported layouts, and their digests were captured before negative-zero and
/// exponent canonicalisation existed.
#[test]
fn existing_document_checksums_are_byte_identical() {
    let mut full = project();
    full.vendor_extensions.insert(
        "zavora.numbers".into(),
        json!({"ratio": 0.25, "count": 3, "whole": 2.0, "tiny": 1.0e-7, "zero": 0.0}),
    );
    let chatbot = preview_v1(V1_CHATBOT, &ImportOptions::default()).unwrap();
    let sequential = preview_v1(V1_SEQUENTIAL, &ImportOptions::default()).unwrap();
    let next = preview_studio_next(NEXT_FULL, &ImportOptions::default()).unwrap();
    let actual = [
        executable_checksum(&full).unwrap().to_string(),
        layout_checksum(&layout()).unwrap().to_string(),
        executable_checksum(&chatbot.bundle.project)
            .unwrap()
            .to_string(),
        layout_checksum(&chatbot.bundle.layout).unwrap().to_string(),
        executable_checksum(&sequential.bundle.project)
            .unwrap()
            .to_string(),
        layout_checksum(&sequential.bundle.layout)
            .unwrap()
            .to_string(),
        executable_checksum(&next.bundle.project)
            .unwrap()
            .to_string(),
        layout_checksum(&next.bundle.layout).unwrap().to_string(),
    ];
    assert_eq!(
        actual,
        [
            "8ed6bbea782ba3a2f38a0a2b53ee2a8c4c26e6de84466948d476a5ecd39eff7d",
            "34dcb014af868fc2e8eced9b437bf9c98fddfc8d5b0ed3604cefbe96a8bf34c3",
            "6fc09a0ef57fba5b2ebf9fe80952522e198814d5db093603e680f7ca34180be4",
            "edf6f84465fb29ec132b999d44aac983bbce80c01d0600d8abf46a61d827f7cb",
            "e7a354ffd0d8c124ba45e8670a08bb02e8f2d34ea3bdb211a9f5bdc4f452b3a5",
            "b6f87102de8436b6c74403a1cc4c8243a33ae6e34d33a43702bb7d93c320083d",
            "3f69557b421e4e72c489e9104ca04ae64fe6c1be4c84a0756166bf5adab49c63",
            "51187bc591e7ddcfb68eb2548d23153d63b3623dc652ed2b4e0a897e361a9b02",
        ]
    );
}

/// PostgreSQL `jsonb` has no negative zero and prints large magnitudes without
/// an exponent. A revision checksummed before storage must verify after it is
/// read back, or the project can no longer be opened.
#[test]
fn checksums_survive_the_jsonb_number_round_trip() {
    let mut stored_layout = layout();
    let canvas = stored_layout.canvases.values_mut().next().unwrap();
    let node = canvas.nodes.values_mut().next().unwrap();
    node.x = -0.0;
    canvas.viewport.y = -0.0;
    let mut stored_project = project();
    stored_project.vendor_extensions.insert(
        "zavora.numbers".into(),
        serde_json::from_str(r#"{"offset":-0,"origin":-0.0,"budget":1e16,"debt":-2e16}"#).unwrap(),
    );

    // Exactly what `SELECT document_json` returns for the rows written above.
    let mut read_layout = stored_layout.clone();
    let canvas = read_layout.canvases.values_mut().next().unwrap();
    canvas.nodes.values_mut().next().unwrap().x = 0.0;
    canvas.viewport.y = 0.0;
    let mut read_project = stored_project.clone();
    read_project.vendor_extensions.insert(
        "zavora.numbers".into(),
        serde_json::from_str(
            r#"{"offset":0.0,"origin":0.0,"budget":10000000000000000,"debt":-20000000000000000}"#,
        )
        .unwrap(),
    );

    assert_eq!(
        layout_checksum(&stored_layout).unwrap(),
        layout_checksum(&read_layout).unwrap()
    );
    assert_eq!(
        executable_checksum(&stored_project).unwrap(),
        executable_checksum(&read_project).unwrap()
    );
}

fn delegation_chain(length: usize, closed: bool) -> StudioProjectBundle {
    let project_id = id(1_300);
    let agent = |index: usize| id(10_000 + index as u128);
    let agents = (0..length)
        .map(|index| {
            let mut sequential = authored_agent(
                agent(index),
                &format!("A{index}"),
                AuthoringAgentKind::Sequential,
            );
            let next = if index + 1 < length {
                Some(agent(index + 1))
            } else {
                closed.then(|| agent(0))
            };
            sequential.members = next.into_iter().map(local_agent).collect();
            if sequential.members.is_empty() {
                sequential.kind = AuthoringAgentKind::Llm;
                sequential.provider = Some("openai".into());
                sequential.model = Some("gpt-5-mini".into());
                sequential.instruction = Some("Answer.".into());
            }
            sequential
        })
        .collect();
    let authoring = CanonicalAuthoringProject {
        schema_version: "1.0".into(),
        project_id,
        name: "Delegation chain".into(),
        description: String::new(),
        agents,
        entrypoints: vec![AuthoringManualEntrypoint {
            id: id(1_301),
            activation_id: id(1_302),
            key: "run".into(),
            name: "Run".into(),
            mode: AuthoringManualMode::SingleTurn,
            agent_id: Some(agent(0)),
            workflow_id: None,
            team_id: None,
            starters: None,
        }],
        toolsets: vec![],
        tests: Some(Vec::new()),
        workflows: Vec::new(),
        teams: Vec::new(),
    };
    let mut bundle = CanonicalAuthoringProject::blank(project_id, "Delegation chain");
    authoring.apply_to(&mut bundle).unwrap();
    bundle
}

/// Cycle detection walks delegation iteratively, so the longest chain the
/// limits allow validates on a thread with a deliberately small stack.
#[test]
fn a_maximal_delegation_chain_validates_without_recursion() {
    let closed = delegation_chain(MAX_COMPONENTS_PER_KIND, true);
    let open = delegation_chain(MAX_COMPONENTS_PER_KIND, false);
    let (closed_codes, open_codes) = std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(move || {
            let codes = |bundle: &StudioProjectBundle| {
                validate_bundle(bundle)
                    .into_iter()
                    .map(|finding| finding.code)
                    .collect::<Vec<_>>()
            };
            (codes(&closed), codes(&open))
        })
        .unwrap()
        .join()
        .expect("validation must not overflow a small stack");
    assert_eq!(closed_codes, ["agent.composition_cycle"]);
    assert!(open_codes.is_empty(), "{open_codes:?}");
}

/// A body large enough to hold tens of thousands of agents is refused by its
/// size alone, before any per-component check runs.
#[test]
fn documents_over_the_component_limits_are_refused_up_front() {
    let bundle = delegation_chain(MAX_COMPONENTS_PER_KIND + 1, true);
    let findings = validate_bundle(&bundle);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].code, "document.component_limit_exceeded");
    assert_eq!(findings[0].path, "agents");
}

fn model_agent(id: Uuid, name: &str) -> AuthoringAgent {
    AuthoringLlmAgent {
        id,
        name: name.into(),
        description: String::new(),
        provider: "openai".into(),
        model: "gpt-5-mini".into(),
        instruction: format!("You are {name}."),
        temperature: None,
        max_output_tokens: None,
        x: 600.0,
        y: 120.0,
    }
    .into()
}

fn workflow_step(
    id: Uuid,
    key: &str,
    kind: AuthoringWorkflowNodeKind,
    agent_id: Option<Uuid>,
    values: &[(&str, serde_json::Value)],
    (x, y): (f64, f64),
) -> AuthoringWorkflowNode {
    AuthoringWorkflowNode {
        id,
        key: key.into(),
        name: key.replace('_', " "),
        kind,
        agent_id,
        values: values
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
        fan_in: None,
        x,
        y,
    }
}

/// A triage workflow with every step kind the editor writes, every edge kind,
/// every router kind, and an entrypoint that runs it.
fn authored_workflow_project() -> CanonicalAuthoringProject {
    let triage = id(2_001);
    let billing = id(2_002);
    let support = id(2_003);
    let workflow = id(2_010);
    let step = |n: u128| id(2_100 + n);
    use AuthoringWorkflowNodeKind as Kind;
    CanonicalAuthoringProject {
        schema_version: "1.0".into(),
        project_id: id(2_000),
        name: "Triage".into(),
        description: String::new(),
        agents: vec![
            model_agent(triage, "Triage"),
            model_agent(billing, "Billing"),
            model_agent(support, "Support"),
        ],
        entrypoints: vec![AuthoringManualEntrypoint {
            id: id(2_020),
            activation_id: id(2_021),
            key: "triage".into(),
            name: "Triage".into(),
            mode: AuthoringManualMode::Conversation,
            agent_id: None,
            workflow_id: Some(workflow),
            team_id: None,
            starters: None,
        }],
        toolsets: vec![],
        workflows: vec![AuthoringWorkflow {
            id: workflow,
            name: "Support triage".into(),
            description: "Route a message to the desk that handles it.".into(),
            nodes: vec![
                workflow_step(step(1), "triage", Kind::Agent, Some(triage), &[], (600.0, 120.0)),
                workflow_step(step(2), "route", Kind::Passthrough, None, &[], (860.0, 120.0)),
                workflow_step(step(3), "billing", Kind::Agent, Some(billing), &[], (600.0, 120.0)),
                workflow_step(step(4), "support", Kind::Agent, Some(support), &[], (600.0, 120.0)),
                workflow_step(step(5), "intake", Kind::Trigger, None, &[("mode", json!("manual"))], (320.0, 120.0)),
                workflow_step(step(6), "stamp", Kind::Set, None, &[("values", json!("desk=triage")), ("retries", json!(2))], (320.0, 270.0)),
                workflow_step(step(7), "reshape", Kind::Transform, None, &[("transform_type", json!("template"))], (320.0, 420.0)),
                workflow_step(step(8), "branch", Kind::Switch, None, &[("field", json!("desk"))], (320.0, 570.0)),
                // Reached from the switch and from its own loop-back route.
                AuthoringWorkflowNode {
                    fan_in: Some(AuthoringFanIn::Collect),
                    ..workflow_step(step(9), "repeat", Kind::Loop, None, &[("mode", json!("times")), ("count", json!("3"))], (320.0, 720.0))
                },
                workflow_step(step(10), "join", Kind::Merge, None, &[("strategy", json!("all"))], (320.0, 870.0)),
                workflow_step(step(11), "pause", Kind::Wait, None, &[("mode", json!("fixed")), ("duration", json!("1"))], (320.0, 1020.0)),
            ],
            edges: vec![
                AuthoringWorkflowEdge::Entry { targets: vec![step(1)] },
                AuthoringWorkflowEdge::Direct { source: step(1), target: Some(step(2)) },
                AuthoringWorkflowEdge::Conditional {
                    source: step(2),
                    router: AuthoringWorkflowRouter::StateField { field: "triage".into() },
                    routes: vec![
                        AuthoringWorkflowRoute { label: "billing".into(), target: Some(step(3)) },
                        AuthoringWorkflowRoute { label: "default".into(), target: Some(step(4)) },
                    ],
                },
                AuthoringWorkflowEdge::Direct { source: step(3), target: None },
                AuthoringWorkflowEdge::Direct { source: step(4), target: None },
                AuthoringWorkflowEdge::Entry { targets: vec![step(5)] },
                AuthoringWorkflowEdge::Direct { source: step(5), target: Some(step(6)) },
                AuthoringWorkflowEdge::Conditional {
                    source: step(6),
                    router: AuthoringWorkflowRouter::BooleanField { field: "ready".into() },
                    routes: vec![
                        AuthoringWorkflowRoute { label: "false".into(), target: None },
                        AuthoringWorkflowRoute { label: "true".into(), target: Some(step(7)) },
                    ],
                },
                AuthoringWorkflowEdge::Conditional {
                    source: step(7),
                    router: AuthoringWorkflowRouter::ErrorPresence,
                    routes: vec![
                        AuthoringWorkflowRoute { label: "false".into(), target: Some(step(8)) },
                        AuthoringWorkflowRoute { label: "true".into(), target: None },
                    ],
                },
                AuthoringWorkflowEdge::Direct { source: step(8), target: Some(step(9)) },
                AuthoringWorkflowEdge::Conditional {
                    source: step(9),
                    router: AuthoringWorkflowRouter::MaximumIterations { maximum: 3 },
                    routes: vec![
                        AuthoringWorkflowRoute { label: "continue".into(), target: Some(step(9)) },
                        AuthoringWorkflowRoute { label: "done".into(), target: Some(step(10)) },
                    ],
                },
                AuthoringWorkflowEdge::Direct { source: step(10), target: Some(step(11)) },
                AuthoringWorkflowEdge::Direct { source: step(11), target: None },
            ],
            channels: vec!["error".into(), "iteration".into(), "ready".into(), "triage".into()],
        }],
        teams: Vec::new(),
        tests: Some(Vec::new()),
    }
}

#[test]
fn canonical_authoring_round_trips_workflows_and_workflow_entrypoints() {
    let authoring = authored_workflow_project();
    let mut bundle = CanonicalAuthoringProject::blank(authoring.project_id, "Triage");
    authoring.apply_to(&mut bundle).unwrap();
    let workflow_id = authoring.workflows[0].id;
    assert_eq!(
        bundle.project.entrypoints[&id(2_020)].runnable,
        RunnableRef::Workflow(ComponentSourceRef::Local {
            component_id: workflow_id
        })
    );
    let WorkflowSpec::Declarative(graph) = &bundle.project.workflows[&workflow_id].spec else {
        panic!("declarative workflow");
    };
    assert_eq!(graph.nodes.len(), 11);
    assert_eq!(graph.edges.len(), 13);
    // An agent step is drawn where its agent is; every other step keeps a
    // position on the workflow's canvas.
    assert_eq!(bundle.layout.canvases[&workflow_id].nodes.len(), 8);
    assert_eq!(CanonicalAuthoringProject::from_bundle(&bundle).unwrap(), authoring);

    // Saving what was read changes nothing.
    let before = bundle.clone();
    CanonicalAuthoringProject::from_bundle(&bundle)
        .unwrap()
        .apply_to(&mut bundle)
        .unwrap();
    assert_eq!(bundle.project, before.project);
}

#[test]
fn workflow_settings_the_editor_does_not_show_survive_a_save() {
    let mut authoring = authored_workflow_project();
    let mut bundle = CanonicalAuthoringProject::blank(authoring.project_id, "Triage");
    authoring.apply_to(&mut bundle).unwrap();
    let workflow_id = authoring.workflows[0].id;
    let stamp = id(2_106);
    let triage_step = id(2_101);
    {
        let workflow = bundle.project.workflows.get_mut(&workflow_id).unwrap();
        workflow.annotations.insert("team".into(), "support".into());
        let WorkflowSpec::Declarative(graph) = &mut workflow.spec else {
            unreachable!()
        };
        graph.execution.recursion_limit = 40;
        graph.state.channels.insert(
            "desk".into(),
            StateChannelDefinition {
                schema: json!({"type": "string"}),
                default: None,
                reducer: StateReducer::Overwrite,
                checkpointed: true,
            },
        );
        let node = graph.nodes.get_mut(&stamp).unwrap();
        node.annotations.insert("owner".into(), "ops".into());
        node.graph_policy.interrupt_before = true;
        let WorkflowNodeSpec::Action(action) = &mut node.spec else {
            unreachable!()
        };
        let ActionSpec::Set(config) = action.as_mut() else {
            unreachable!()
        };
        config.timeout = Some(duration(5_000));
        config.error = ActionErrorPolicy::Continue;
        let agent = graph.nodes.get_mut(&triage_step).unwrap();
        agent.graph_policy.wall_timeout = Some(duration(30_000));
        graph.nodes.get_mut(&id(2_109)).unwrap().graph_policy.fan_in = Some(FanInPolicy {
            mode: FanInMode::Collect,
            minimum_predecessors: Some(1),
            timeout: Some(duration(2_000)),
        });
    }
    let read = CanonicalAuthoringProject::from_bundle(&bundle).unwrap();
    authoring.workflows[0].channels.insert(0, "desk".into());
    assert_eq!(read, authoring);

    // Rename a step, edit its values and change how a join combines what
    // arrives: what the editor does not show stays.
    authoring.workflows[0].nodes[8].fan_in = Some(AuthoringFanIn::First);
    authoring.workflows[0].nodes[5].name = "Stamp the desk".into();
    authoring.workflows[0].nodes[5]
        .values
        .insert("values".into(), json!("desk=billing"));
    authoring.apply_to(&mut bundle).unwrap();
    let workflow = &bundle.project.workflows[&workflow_id];
    assert_eq!(workflow.annotations["team"], "support");
    let WorkflowSpec::Declarative(graph) = &workflow.spec else {
        unreachable!()
    };
    assert_eq!(graph.execution.recursion_limit, 40);
    // A channel the file declared keeps its definition.
    assert_eq!(graph.state.channels["desk"].schema, json!({"type": "string"}));
    assert_eq!(graph.state.channels["triage"].reducer, StateReducer::Overwrite);
    let node = &graph.nodes[&stamp];
    assert_eq!(node.name, "Stamp the desk");
    assert_eq!(node.runtime_name.as_str(), "stamp");
    assert!(node.graph_policy.interrupt_before);
    assert_eq!(node.annotations["owner"], "ops");
    let WorkflowNodeSpec::Action(action) = &node.spec else {
        unreachable!()
    };
    let ActionSpec::Set(config) = action.as_ref() else {
        unreachable!()
    };
    assert_eq!(config.values["values"], json!("desk=billing"));
    assert_eq!(config.values["retries"], json!(2));
    assert_eq!(config.timeout, Some(duration(5_000)));
    assert_eq!(config.error, ActionErrorPolicy::Continue);
    assert_eq!(
        graph.nodes[&id(2_109)].graph_policy.fan_in,
        Some(FanInPolicy {
            mode: FanInMode::First,
            minimum_predecessors: Some(1),
            timeout: Some(duration(2_000)),
        })
    );
    assert_eq!(
        graph.nodes[&triage_step].graph_policy.wall_timeout,
        Some(duration(30_000))
    );
}

#[test]
fn removing_a_workflow_removes_its_canvas() {
    let mut authoring = authored_workflow_project();
    let mut bundle = CanonicalAuthoringProject::blank(authoring.project_id, "Triage");
    authoring.apply_to(&mut bundle).unwrap();
    let workflow_id = authoring.workflows[0].id;
    authoring.workflows.clear();
    authoring.entrypoints[0].workflow_id = None;
    authoring.entrypoints[0].agent_id = Some(id(2_001));
    authoring.apply_to(&mut bundle).unwrap();
    assert!(bundle.project.workflows.is_empty());
    assert!(!bundle.layout.canvases.contains_key(&workflow_id));
    assert_eq!(CanonicalAuthoringProject::from_bundle(&bundle).unwrap(), authoring);
}

#[test]
fn a_workflow_written_without_a_layout_reads_left_to_right() {
    let authoring = authored_workflow_project();
    let mut bundle = CanonicalAuthoringProject::blank(authoring.project_id, "Triage");
    authoring.apply_to(&mut bundle).unwrap();
    // As a builder or a hand edit would leave it: no positions at all.
    bundle.layout.canvases.clear();
    let read = CanonicalAuthoringProject::from_bundle(&bundle).unwrap();
    let workflow = &read.workflows[0];
    let x = |key: &str| workflow.nodes.iter().find(|node| node.key == key).unwrap().x;
    assert!(x("triage") < x("route"));
    assert!(x("route") < x("billing"));
    assert_eq!(x("billing"), x("support"));
    let agent = |name: &str| read.agents.iter().find(|agent| agent.name == name).unwrap();
    assert_eq!(agent("Billing").x, x("billing"));
    assert_ne!(agent("Billing").y, agent("Support").y);
}

#[test]
fn the_workflow_editor_refuses_what_it_cannot_write() {
    let authoring = authored_workflow_project();
    let mut bundle = CanonicalAuthoringProject::blank(authoring.project_id, "Triage");
    authoring.apply_to(&mut bundle).unwrap();
    let workflow_id = authoring.workflows[0].id;
    let refused = |change: &dyn Fn(&mut DeclarativeGraphSpec)| {
        let mut changed = bundle.clone();
        let WorkflowSpec::Declarative(graph) =
            &mut changed.project.workflows.get_mut(&workflow_id).unwrap().spec
        else {
            unreachable!()
        };
        change(graph);
        CanonicalAuthoringProject::from_bundle(&changed).unwrap_err().code
    };
    assert_eq!(
        refused(&|graph| {
            graph.nodes.get_mut(&id(2_106)).unwrap().spec =
                WorkflowNodeSpec::Action(Box::new(ActionSpec::Http(ActionConfig::default())));
        }),
        "authoring.workflow_action_unsupported"
    );
    assert_eq!(
        refused(&|graph| {
            graph.edges.push(WorkflowEdge::Conditional {
                source: id(2_111),
                router: RouterSpec::Expression {
                    expression: "state.ready".into(),
                },
                routes: BTreeMap::new(),
            });
        }),
        "authoring.workflow_router_unsupported"
    );
    // A team the editor cannot write (an imported one that is not a
    // supervisor of agents) is refused with a team code.
    let mut with_team = bundle.clone();
    with_team.project.teams = preview_studio_next(NEXT_FULL, &ImportOptions::default())
        .unwrap()
        .bundle
        .project
        .teams;
    assert!(!with_team.project.teams.is_empty());
    let refused = CanonicalAuthoringProject::from_bundle(&with_team).unwrap_err().code;
    assert!(refused.starts_with("authoring.team_"), "{refused}");
    // An entrypoint runs one agent or one workflow, not both and not neither.
    let mut both = authoring.clone();
    both.entrypoints[0].agent_id = Some(id(2_001));
    assert_eq!(
        both.apply_to(&mut bundle.clone()).unwrap_err().code,
        "authoring.entrypoint_target_invalid"
    );
    // A connection to a step the workflow does not have is refused.
    let mut dangling = authoring.clone();
    dangling.workflows[0].edges.push(AuthoringWorkflowEdge::Direct {
        source: id(2_101),
        target: Some(id(9_999)),
    });
    assert_eq!(
        dangling.apply_to(&mut bundle.clone()).unwrap_err().code,
        "authoring.workflow_edge_step_missing"
    );
}

/// A supervisor: a coordinator that delegates billing and hands support off,
/// run by an entrypoint.
fn authored_team_project() -> CanonicalAuthoringProject {
    let (lead, billing, support) = (id(3_001), id(3_002), id(3_003));
    let member = |n: u128, name: &str, agent: Uuid, role: &str| AuthoringTeamMember {
        id: id(3_100 + n),
        name: name.into(),
        agent_id: agent,
        role: role.into(),
    };
    CanonicalAuthoringProject {
        schema_version: "1.0".into(),
        project_id: id(3_000),
        name: "Desk".into(),
        description: String::new(),
        agents: vec![
            model_agent(lead, "Lead"),
            model_agent(billing, "Billing"),
            model_agent(support, "Support"),
        ],
        entrypoints: vec![AuthoringManualEntrypoint {
            id: id(3_020),
            activation_id: id(3_021),
            key: "desk".into(),
            name: "Desk".into(),
            mode: AuthoringManualMode::Conversation,
            agent_id: None,
            workflow_id: None,
            team_id: Some(id(3_010)),
            starters: None,
        }],
        toolsets: vec![],
        workflows: vec![],
        teams: vec![AuthoringTeam {
            id: id(3_010),
            name: "Support desk".into(),
            description: "Answers billing and support questions.".into(),
            coordinator: id(3_101),
            mode: AuthoringTeamMode::Hybrid,
            members: vec![
                member(1, "Lead", lead, "coordinator"),
                member(2, "Billing", billing, "billing specialist"),
                member(3, "Support", support, "support specialist"),
            ],
            relationships: vec![
                AuthoringTeamRelationship {
                    from: id(3_101),
                    to: id(3_102),
                    interaction: AuthoringTeamInteraction::Delegate,
                },
                AuthoringTeamRelationship {
                    from: id(3_101),
                    to: id(3_103),
                    interaction: AuthoringTeamInteraction::Handoff,
                },
            ],
            x: 200.0,
            y: 120.0,
        }],
        tests: Some(Vec::new()),
    }
}

#[test]
fn canonical_authoring_round_trips_supervisor_teams_and_team_entrypoints() {
    let authoring = authored_team_project();
    let mut bundle = CanonicalAuthoringProject::blank(authoring.project_id, "Desk");
    authoring.apply_to(&mut bundle).unwrap();
    let team = &bundle.project.teams[&id(3_010)];
    assert_eq!(
        team.topology,
        TeamTopologyDefinition::Supervisor {
            coordinator: id(3_101),
            mode: SupervisorMode::Hybrid
        }
    );
    assert_eq!(team.policy.root_member, id(3_101));
    assert_eq!(
        bundle.project.entrypoints[&id(3_020)].runnable,
        RunnableRef::Team(ComponentSourceRef::Local {
            component_id: id(3_010)
        })
    );
    assert_eq!(CanonicalAuthoringProject::from_bundle(&bundle).unwrap(), authoring);

    // What the editor does not show survives a save.
    {
        let team = bundle.project.teams.get_mut(&id(3_010)).unwrap();
        team.policy.max_member_invocations = 7;
        team.annotations.insert("owner".into(), "support".into());
        team.members.get_mut(&id(3_102)).unwrap().instructions = Some("Be exact.".into());
    }
    let mut edited = CanonicalAuthoringProject::from_bundle(&bundle).unwrap();
    assert_eq!(edited, authoring);
    edited.teams[0].name = "Front desk".into();
    edited.teams[0].coordinator = id(3_102);
    edited.apply_to(&mut bundle).unwrap();
    let team = &bundle.project.teams[&id(3_010)];
    assert_eq!(team.name, "Front desk");
    assert_eq!(team.policy.max_member_invocations, 7);
    assert_eq!(team.policy.root_member, id(3_102));
    assert_eq!(team.annotations["owner"], "support");
    assert_eq!(team.members[&id(3_102)].instructions.as_deref(), Some("Be exact."));

    // Removing the team takes its box with it.
    let mut removed = CanonicalAuthoringProject::from_bundle(&bundle).unwrap();
    removed.teams.clear();
    removed.entrypoints[0].team_id = None;
    removed.entrypoints[0].agent_id = Some(id(3_001));
    removed.apply_to(&mut bundle).unwrap();
    assert!(bundle.project.teams.is_empty());
    assert!(!bundle.layout.canvases[&bundle.project.project_id].nodes.contains_key(&id(3_010)));
}

#[test]
fn the_team_editor_refuses_what_it_cannot_write() {
    let authoring = authored_team_project();
    let mut bundle = CanonicalAuthoringProject::blank(authoring.project_id, "Desk");
    authoring.apply_to(&mut bundle).unwrap();
    let mut sequential = bundle.clone();
    sequential.project.teams.get_mut(&id(3_010)).unwrap().topology =
        TeamTopologyDefinition::Sequential {
            order: vec![id(3_101), id(3_102)],
        };
    assert_eq!(
        CanonicalAuthoringProject::from_bundle(&sequential).unwrap_err().code,
        "authoring.team_topology_unsupported"
    );
    let mut stranger = authoring.clone();
    stranger.teams[0].relationships[0].to = id(9_999);
    assert_eq!(
        stranger.apply_to(&mut bundle.clone()).unwrap_err().code,
        "authoring.team_member_missing"
    );
}
