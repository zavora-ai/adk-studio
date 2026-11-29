use adk_studio_core::*;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

pub fn id(value: u128) -> Uuid {
    Uuid::from_u128(value)
}

pub fn key(value: &str) -> StableKey {
    StableKey::new(value).expect("fixture key")
}

pub fn duration(millis: u64) -> DurationSpec {
    DurationSpec { millis }
}

pub fn extension_ref() -> ExtensionRef {
    ExtensionRef {
        package_id: id(900),
        version: semver::Version::new(1, 2, 3),
        export: "handler".into(),
    }
}

pub fn model() -> ModelRequirement {
    ModelRequirement {
        provider: key("openai"),
        model: "gpt-5-mini".into(),
        credential: Some(CredentialRequirementRef {
            key: key("openai_key"),
        }),
    }
}

pub fn retry() -> RetryPolicy {
    RetryPolicy {
        max_attempts: 2,
        initial_delay: duration(10),
        max_delay: duration(100),
        exponential_backoff: true,
        jitter: false,
    }
}

pub fn model_core(tool_id: Uuid) -> ModelAgentCore {
    ModelAgentCore {
        model: model(),
        prompt: PromptPolicy {
            instruction: InstructionBinding::Static("Answer briefly.".into()),
            global_instruction: None,
        },
        history: HistoryPolicy::Window { max_messages: 20 },
        tools: vec![ToolRef {
            tool_id,
            source: None,
        }],
        toolsets: vec![],
        delegates: vec![],
        generation: GenerationConfig {
            temperature: Some(0.2),
            max_output_tokens: Some(256),
            ..Default::default()
        },
        limits: ModelLoopLimits {
            max_iterations: 4,
            tool_timeout: duration(5_000),
        },
        tool_reliability: ToolReliabilityPolicy {
            confirmation: ConfirmationPolicy::Never,
            default_retry: retry(),
            per_tool_retry: BTreeMap::new(),
            circuit_breaker_threshold: Some(3),
        },
        transfer_policy: TransferPolicy::default(),
        guardrails: GuardrailPolicy::default(),
        plugins: vec![],
    }
}

pub fn llm_agent(agent_id: Uuid, tool_id: Uuid) -> AgentDefinition {
    AgentDefinition {
        id: agent_id,
        name: "Concise assistant".into(),
        description: "A deterministic contract fixture".into(),
        interface: AgentInterfaceContract::default(),
        spec: AgentSpec::Llm(LlmAgentSpec {
            core: model_core(tool_id),
            tool_execution_strategy: ToolExecutionStrategy::Sequential,
            sandbox: None,
        }),
        skills: SkillPolicy::default(),
        hooks: AgentHooks::default(),
        execution_requirements: AgentExecutionRequirements::default(),
        annotations: BTreeMap::new(),
    }
}

pub fn graph_workflow(workflow_id: Uuid, agent_id: Uuid) -> WorkflowDefinition {
    let node_id = id(101);
    let node = WorkflowNode {
        id: node_id,
        runtime_name: key("assistant"),
        name: "Assistant".into(),
        spec: WorkflowNodeSpec::Agent(AgentNodeSpec {
            agent: RunnableRef::Agent(ComponentSourceRef::Local {
                component_id: agent_id,
            }),
            input_mapping: BTreeMap::new(),
            output_mapping: BTreeMap::new(),
        }),
        graph_policy: NodeGraphPolicy::default(),
        ports: NodePortContract::default(),
        annotations: BTreeMap::new(),
    };
    WorkflowDefinition {
        id: workflow_id,
        name: "Main workflow".into(),
        description: "One node".into(),
        interface: WorkflowInterfaceContract::default(),
        spec: WorkflowSpec::Declarative(DeclarativeGraphSpec {
            state: WorkflowStateSchema::default(),
            nodes: BTreeMap::from([(node_id, node)]),
            edges: vec![
                WorkflowEdge::Entry {
                    targets: vec![node_id],
                },
                WorkflowEdge::Direct {
                    source: node_id,
                    target: WorkflowTarget::End,
                },
            ],
            execution: GraphExecutionPolicy {
                strict_channels: true,
                recursion_limit: 25,
                max_parallel_nodes: 4,
                default_retry: RetryPolicy::default(),
                default_timeout: Some(duration(30_000)),
            },
            checkpointing: CheckpointPolicy {
                enabled: false,
                service: None,
                retain_count: None,
                retain_for: None,
                delta: false,
                full_snapshot_interval: None,
            },
            streaming: GraphStreamingPolicy {
                modes: BTreeSet::from([GraphStreamMode::Updates]),
            },
        }),
        hooks: WorkflowHooks::default(),
        execution_requirements: WorkflowExecutionRequirements::default(),
        annotations: BTreeMap::new(),
    }
}

pub fn entrypoint(entrypoint_id: Uuid, workflow_id: Uuid) -> EntrypointDefinition {
    let content = ContentContract {
        modalities: BTreeSet::from([ContentModality::Text]),
        mime_types: BTreeSet::from(["text/plain".into()]),
        structured_schema: None,
        stream: StreamContract {
            final_value: true,
            output_chunks: true,
            bidirectional_media: false,
        },
        max_payload_bytes: Some(16_384),
    };
    EntrypointDefinition {
        id: entrypoint_id,
        key: key("main"),
        name: "Main".into(),
        description: None,
        runnable: RunnableRef::Workflow(ComponentSourceRef::Local {
            component_id: workflow_id,
        }),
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
            id: id(401),
            key: key("manual"),
            kind: ActivationKind::Manual {
                mode: ManualMode::Conversation,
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
            turn_timeout: duration(60_000),
            max_cost_micros: Some(100_000),
            max_tokens: Some(8_000),
            compaction: ContextCompactionPolicy::SlidingWindow { max_messages: 100 },
        },
        session: SessionPolicy {
            lifecycle: SessionLifecycle::Ephemeral,
            owner: SessionOwner::PlatformUser,
            key_policy: SessionKeyPolicy::ServerGenerated,
            ttl: Some(duration(3_600_000)),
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
    }
}

pub fn project() -> StudioProjectDocument {
    let project_id = id(1);
    let agent_id = id(10);
    let workflow_id = id(20);
    let tool_id = id(30);
    let entrypoint_id = id(40);
    let mut project = StudioProjectDocument::new(project_id, "Canonical fixture");
    project.description = "Cross-language contract fixture".into();
    project.credential_requirements.insert(
        key("openai_key"),
        CredentialRequirement {
            key: key("openai_key"),
            description: "OpenAI API key".into(),
            format: CredentialFormat::ApiKey,
            required: true,
            allowed_scopes: BTreeSet::new(),
        },
    );
    project.tools.insert(
        tool_id,
        ToolDefinition {
            id: tool_id,
            key: key("search"),
            name: "Search".into(),
            description: "Search public documents".into(),
            input_schema: json!({"type": "object"}),
            output_schema: None,
            spec: ToolSpec::Builtin {
                adapter: key("google_search"),
                config: BTreeMap::new(),
            },
            credential_requirements: vec![],
            annotations: BTreeMap::new(),
        },
    );
    project
        .agents
        .insert(agent_id, llm_agent(agent_id, tool_id));
    project
        .workflows
        .insert(workflow_id, graph_workflow(workflow_id, agent_id));
    project
        .entrypoints
        .insert(entrypoint_id, entrypoint(entrypoint_id, workflow_id));
    project
}

pub fn layout() -> ProjectLayoutDocument {
    ProjectLayoutDocument {
        schema_version: SchemaVersion::CURRENT,
        project_id: id(1),
        canvases: BTreeMap::from([(
            id(20),
            CanvasLayout {
                nodes: BTreeMap::from([(
                    id(101),
                    NodeLayout {
                        x: 100.0,
                        y: 200.0,
                        width: None,
                        height: None,
                        collapsed: false,
                    },
                )]),
                ..Default::default()
            },
        )]),
        editor: EditorLayout::default(),
        extensions: BTreeMap::new(),
    }
}
