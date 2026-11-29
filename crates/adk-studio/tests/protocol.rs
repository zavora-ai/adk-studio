use adk_studio::{
    local_run::{
        DeterministicRunOptions, LocalRunError, LocalRunManager, LocalRunStatus,
        RuntimeBindingDescriptor, RuntimeBindingSet, RuntimeBindingSource, event_for_persistence,
    },
    store::{SnapshotRetention, StoredExecutionSnapshot, WorkspaceScope},
};
use adk_studio_core::{
    ActionConfig, ActionSpec, AgentNodeSpec, AuthoringAgent, AuthoringAgentKind, AuthoringLlmAgent,
    AuthoringManualEntrypoint, AuthoringManualMode, AuthoringRoute, AuthoringRunnableKind,
    AuthoringRunnableRef, AuthoringSharedStatePolicy, AuthoringToolset, CanonicalAuthoringProject,
    CheckpointPolicy, ComponentSourceRef, DeclarativeGraphSpec, GraphExecutionPolicy,
    GraphStreamingPolicy, NodeGraphPolicy, NodePortContract, RetryPolicy, RunnableRef,
    SnapshotOptions, SnapshotTarget, StableKey, WorkflowDefinition, WorkflowEdge,
    WorkflowExecutionRequirements, WorkflowHooks, WorkflowInterfaceContract, WorkflowNode,
    WorkflowNodeSpec, WorkflowSpec, WorkflowStateSchema, WorkflowTarget,
    resolve_execution_snapshot,
};

#[test]
fn runtime_binding_set_rejects_duplicate_wrong_kind_and_cross_workspace_sources() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot(workspace_id);
    let manifest = snapshot.content.entrypoints.get(&entrypoint_id).unwrap();
    let requirement = manifest.bindings.first().unwrap();
    let descriptor = RuntimeBindingDescriptor::for_requirement(
        requirement,
        RuntimeBindingSource::Fixture {
            name: "binding-test".into(),
        },
    )
    .unwrap();
    let mut all = manifest
        .bindings
        .iter()
        .map(|requirement| {
            RuntimeBindingDescriptor::for_requirement(
                requirement,
                RuntimeBindingSource::Fixture {
                    name: "binding-test".into(),
                },
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    all.push(descriptor.clone());
    assert!(matches!(
        RuntimeBindingSet::resolve(workspace, manifest, all),
        Err(LocalRunError::BindingConflict { .. })
    ));

    let mut wrong_kind = descriptor.clone();
    wrong_kind.kind = match descriptor.kind {
        adk_studio_core::BindingKind::Model => adk_studio_core::BindingKind::Credential,
        _ => adk_studio_core::BindingKind::Model,
    };
    assert!(matches!(
        RuntimeBindingSet::resolve(workspace, manifest, vec![wrong_kind]),
        Err(LocalRunError::WrongBindingKind { .. })
    ));

    let vault_requirement = manifest
        .bindings
        .iter()
        .find(|binding| binding.kind == adk_studio_core::BindingKind::Credential)
        .unwrap();
    let cross_workspace = RuntimeBindingDescriptor::for_requirement(
        vault_requirement,
        RuntimeBindingSource::WorkspaceVault {
            workspace_id: Uuid::now_v7(),
            credential_id: Uuid::now_v7(),
            key_version: 1,
            variable: "OPENAI_API_KEY".into(),
        },
    )
    .unwrap();
    let descriptors = manifest
        .bindings
        .iter()
        .map(|binding| {
            if binding.kind == adk_studio_core::BindingKind::Credential {
                cross_workspace.clone()
            } else {
                RuntimeBindingDescriptor::for_requirement(
                    binding,
                    RuntimeBindingSource::Fixture {
                        name: "binding-test".into(),
                    },
                )
                .unwrap()
            }
        })
        .collect();
    assert!(matches!(
        RuntimeBindingSet::resolve(workspace, manifest, descriptors),
        Err(LocalRunError::BindingWorkspaceMismatch { .. })
    ));

    let expired = RuntimeBindingDescriptor::for_requirement(
        vault_requirement,
        RuntimeBindingSource::ScopedHandle {
            workspace_id,
            handle_id: "handle-1".into(),
            expires_at: "2020-01-01T00:00:00Z".into(),
            variable: "OPENAI_API_KEY".into(),
            scopes: std::collections::BTreeSet::from(["studio.preview:test".into()]),
        },
    )
    .unwrap();
    let descriptors = manifest
        .bindings
        .iter()
        .map(|binding| {
            if binding.kind == adk_studio_core::BindingKind::Credential {
                expired.clone()
            } else {
                RuntimeBindingDescriptor::for_requirement(
                    binding,
                    RuntimeBindingSource::Fixture {
                        name: "binding-test".into(),
                    },
                )
                .unwrap()
            }
        })
        .collect();
    assert!(matches!(
        RuntimeBindingSet::resolve(workspace, manifest, descriptors),
        Err(LocalRunError::ExpiredBindingHandle { .. })
    ));
}

#[test]
fn runtime_binding_fingerprint_is_order_independent_and_excludes_values() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot(workspace_id);
    let manifest = snapshot.content.entrypoints.get(&entrypoint_id).unwrap();
    let descriptors = manifest
        .bindings
        .iter()
        .map(|requirement| {
            RuntimeBindingDescriptor::for_requirement(
                requirement,
                RuntimeBindingSource::Fixture {
                    name: "normalized".into(),
                },
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    let mut reversed = descriptors.clone();
    reversed.reverse();
    let first = RuntimeBindingSet::resolve(workspace, manifest, descriptors).unwrap();
    let second = RuntimeBindingSet::resolve(workspace, manifest, reversed).unwrap();
    assert_eq!(first.fingerprint, second.fingerprint);
    assert!(!serde_json::to_string(&first).unwrap().contains("sk-"));
}

#[test]
fn durable_event_payload_capture_is_off_by_default() {
    let event = adk_studio_core::TargetEvent::session(
        Uuid::now_v7(),
        7,
        adk_studio_core::TargetEventKind::ToolCall {
            name: "lookup".into(),
            arguments: serde_json::json!({
                "authorization": "Bearer secret",
                "prompt": "private customer request"
            }),
        },
    );
    let redacted = event_for_persistence(&event, false);
    let encoded = serde_json::to_string(&redacted).unwrap();
    assert!(!encoded.contains("Bearer secret"));
    assert!(!encoded.contains("private customer request"));
    assert!(encoded.contains("redacted"));
    assert_eq!(event_for_persistence(&event, true), event);
}

#[test]
fn durable_events_keep_only_safe_node_lifecycle_metadata() {
    let event = adk_studio_core::TargetEvent::session(
        Uuid::now_v7(),
        8,
        adk_studio_core::TargetEventKind::Trace {
            value: serde_json::json!({
                "type": "node_end",
                "node": "support_agent",
                "duration_ms": 24,
                "state_snapshot": {"customer": "private"}
            }),
        },
    );
    let redacted = event_for_persistence(&event, false);
    assert_eq!(
        redacted.event,
        adk_studio_core::TargetEventKind::Trace {
            value: serde_json::json!({
                "type": "node_end",
                "node": "support_agent",
                "duration_ms": 24
            }),
        }
    );
}
use std::collections::BTreeSet;
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use uuid::Uuid;

fn snapshot(workspace_id: Uuid) -> (StoredExecutionSnapshot, Uuid) {
    snapshot_with_timeout(workspace_id, 60_000)
}

fn snapshot_with_timeout(
    workspace_id: Uuid,
    turn_timeout_ms: u64,
) -> (StoredExecutionSnapshot, Uuid) {
    snapshot_for_provider(workspace_id, turn_timeout_ms, "openai", "gpt-5-mini")
}

fn snapshot_for_provider(
    workspace_id: Uuid,
    turn_timeout_ms: u64,
    provider: &str,
    model: &str,
) -> (StoredExecutionSnapshot, Uuid) {
    snapshot_with_toolsets(workspace_id, turn_timeout_ms, provider, model, vec![])
}

/// The one-agent fixture, with the agent given every listed tool server.
fn snapshot_with_toolsets(
    workspace_id: Uuid,
    turn_timeout_ms: u64,
    provider: &str,
    model: &str,
    toolsets: Vec<AuthoringToolset>,
) -> (StoredExecutionSnapshot, Uuid) {
    snapshot_with_tools(workspace_id, turn_timeout_ms, provider, model, toolsets, false)
}

/// The fixture agent with tool servers; `ask` holds every tool call for a person.
fn snapshot_with_tools(
    workspace_id: Uuid,
    turn_timeout_ms: u64,
    provider: &str,
    model: &str,
    toolsets: Vec<AuthoringToolset>,
    ask: bool,
) -> (StoredExecutionSnapshot, Uuid) {
    snapshot_with_approvals(workspace_id, turn_timeout_ms, provider, model, toolsets, ask, vec![])
}

/// The fixture agent with tool servers, asking before every tool (`ask`) or
/// before the servers in `approvals`.
fn snapshot_with_approvals(
    workspace_id: Uuid,
    turn_timeout_ms: u64,
    provider: &str,
    model: &str,
    toolsets: Vec<AuthoringToolset>,
    ask: bool,
    approvals: Vec<adk_studio_core::AuthoringToolsetApproval>,
) -> (StoredExecutionSnapshot, Uuid) {
    snapshot_with_output(workspace_id, turn_timeout_ms, provider, model, toolsets, ask, approvals, 128)
}

/// The fixture agent with a given output ceiling. 128 tokens keep live tests
/// cheap; a turn that searches and then answers needs more.
#[allow(clippy::too_many_arguments)]
fn snapshot_with_output(
    workspace_id: Uuid,
    turn_timeout_ms: u64,
    provider: &str,
    model: &str,
    toolsets: Vec<AuthoringToolset>,
    ask: bool,
    approvals: Vec<adk_studio_core::AuthoringToolsetApproval>,
    max_output_tokens: u32,
) -> (StoredExecutionSnapshot, Uuid) {
    let project_id = Uuid::now_v7();
    let agent_id = Uuid::now_v7();
    let entrypoint_id = Uuid::now_v7();
    let authoring = CanonicalAuthoringProject {
        schema_version: "1.0".into(),
        project_id,
        name: "Protocol fixture".into(),
        description: String::new(),
        agents: vec![
            AuthoringLlmAgent {
                id: agent_id,
                name: "Fixture".into(),
                description: String::new(),
                provider: provider.into(),
                model: model.into(),
                instruction: "Reply deterministically".into(),
                temperature: None,
                max_output_tokens: Some(max_output_tokens),
                x: 0.0,
                y: 0.0,
            }
            .into(),
        ]
        .into_iter()
        .map(|mut agent: AuthoringAgent| {
            agent.toolsets = toolsets.iter().map(|toolset| toolset.id).collect();
            agent.ask_before_tools = ask;
            agent.ask_toolsets = approvals.clone();
            agent
        })
        .collect(),
        entrypoints: vec![AuthoringManualEntrypoint {
            id: entrypoint_id,
            activation_id: Uuid::now_v7(),
            key: "chat".into(),
            name: "Chat".into(),
            mode: AuthoringManualMode::Conversation,
            agent_id: Some(agent_id),
            workflow_id: None,
            team_id: None,
            starters: None,
        }],
        toolsets,
        tests: None,
        workflows: Vec::new(),
        teams: Vec::new(),
    };
    let mut bundle = CanonicalAuthoringProject::blank(project_id, "Protocol fixture");
    authoring.apply_to(&mut bundle).unwrap();
    bundle
        .project
        .entrypoints
        .get_mut(&entrypoint_id)
        .unwrap()
        .invocation
        .turn_timeout
        .millis = turn_timeout_ms;
    let content = resolve_execution_snapshot(
        &bundle.project,
        1,
        SnapshotOptions {
            target: SnapshotTarget::Native,
            entrypoint_ids: BTreeSet::from([entrypoint_id]),
        },
    )
    .unwrap();
    let stored = StoredExecutionSnapshot {
        id: Uuid::now_v7(),
        workspace_id,
        project_id,
        project_revision: 1,
        target: SnapshotTarget::Native,
        options: content.options.clone(),
        snapshot_checksum: content.snapshot_checksum.clone(),
        source_checksum: content.source_checksum.clone(),
        dependency_lock_checksum: content.dependency_lock.checksum.clone(),
        artifact_id: Uuid::now_v7(),
        retention: SnapshotRetention::Ephemeral,
        expires_at: None,
        promoted: false,
        active_session_count: 0,
        idempotency_key: None,
        created_by: Uuid::now_v7(),
        created_at: "2026-08-22T00:00:00Z".into(),
        content,
    };
    (stored, entrypoint_id)
}

fn composition_snapshot(workspace_id: Uuid) -> (StoredExecutionSnapshot, Uuid) {
    let project_id = Uuid::now_v7();
    let ids = (0..8).map(|_| Uuid::now_v7()).collect::<Vec<_>>();
    let [
        leaf,
        code,
        parallel,
        loop_id,
        conditional,
        router,
        root,
        entrypoint_id,
    ] = ids.as_slice()
    else {
        unreachable!()
    };
    let base = |id, name: &str, kind| AuthoringAgent {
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
        ask_toolsets: vec![],
        x: 0.0,
        y: 0.0,
        toolsets: vec![],
    };
    let reference = |component_id| AuthoringRunnableRef {
        kind: AuthoringRunnableKind::Agent,
        component_id,
    };
    let mut leaf_agent = base(*leaf, "Leaf", AuthoringAgentKind::Llm);
    leaf_agent.provider = Some("openai".into());
    leaf_agent.model = Some("gpt-5-mini".into());
    leaf_agent.instruction = Some("Complete the step.".into());
    let mut code_agent = base(*code, "Code", AuthoringAgentKind::CodeAct);
    code_agent.provider = Some("openai".into());
    code_agent.model = Some("gpt-5-mini".into());
    code_agent.instruction = Some("Return a final result using Python.".into());
    code_agent.code_runtime = Some("python".into());
    code_agent.max_error_chars = Some(4_096);
    let mut parallel_agent = base(*parallel, "Parallel", AuthoringAgentKind::Parallel);
    parallel_agent.members = vec![reference(*leaf), reference(*code)];
    parallel_agent.shared_state = Some(AuthoringSharedStatePolicy::Isolated);
    let mut loop_agent = base(*loop_id, "Loop", AuthoringAgentKind::Loop);
    loop_agent.members = vec![reference(*leaf)];
    loop_agent.max_iterations = Some(2);
    let mut conditional_agent = base(*conditional, "Conditional", AuthoringAgentKind::Conditional);
    conditional_agent.condition = Some("state.enabled == true".into());
    conditional_agent.if_true = Some(reference(*code));
    conditional_agent.if_false = Some(reference(*leaf));
    let mut router_agent = base(*router, "Router", AuthoringAgentKind::LlmConditional);
    router_agent.provider = Some("openai".into());
    router_agent.model = Some("gpt-5-mini".into());
    router_agent.instruction = Some("Return leaf.".into());
    router_agent.routes = vec![AuthoringRoute {
        label: "leaf".into(),
        runnable: reference(*leaf),
    }];
    router_agent.default_route = Some(reference(*code));
    let mut root_agent = base(*root, "Root", AuthoringAgentKind::Sequential);
    root_agent.members = vec![
        reference(*leaf),
        reference(*code),
        reference(*parallel),
        reference(*loop_id),
        reference(*conditional),
        reference(*router),
    ];
    let authoring = CanonicalAuthoringProject {
        schema_version: "1.0".into(),
        project_id,
        name: "Composition fixture".into(),
        description: String::new(),
        agents: vec![
            leaf_agent,
            code_agent,
            parallel_agent,
            loop_agent,
            conditional_agent,
            router_agent,
            root_agent,
        ],
        entrypoints: vec![AuthoringManualEntrypoint {
            id: *entrypoint_id,
            activation_id: Uuid::now_v7(),
            key: "demo".into(),
            name: "Demo".into(),
            mode: AuthoringManualMode::SingleTurn,
            agent_id: Some(*root),
            workflow_id: None,
            team_id: None,
            starters: None,
        }],
        toolsets: vec![],
        tests: None,
        workflows: Vec::new(),
        teams: Vec::new(),
    };
    let mut bundle = CanonicalAuthoringProject::blank(project_id, "Composition fixture");
    authoring.apply_to(&mut bundle).unwrap();
    let content = resolve_execution_snapshot(
        &bundle.project,
        1,
        SnapshotOptions {
            target: SnapshotTarget::Native,
            entrypoint_ids: BTreeSet::from([*entrypoint_id]),
        },
    )
    .unwrap();
    (
        StoredExecutionSnapshot {
            id: Uuid::now_v7(),
            workspace_id,
            project_id,
            project_revision: 1,
            target: SnapshotTarget::Native,
            options: content.options.clone(),
            snapshot_checksum: content.snapshot_checksum.clone(),
            source_checksum: content.source_checksum.clone(),
            dependency_lock_checksum: content.dependency_lock.checksum.clone(),
            artifact_id: Uuid::now_v7(),
            retention: SnapshotRetention::Ephemeral,
            expires_at: None,
            promoted: false,
            active_session_count: 0,
            idempotency_key: None,
            created_by: Uuid::now_v7(),
            created_at: "2026-08-22T00:00:00Z".into(),
            content,
        },
        *entrypoint_id,
    )
}

fn workflow_snapshot(workspace_id: Uuid) -> (StoredExecutionSnapshot, Uuid) {
    workflow_snapshot_with_interrupt(workspace_id, false)
}

fn workflow_snapshot_with_interrupt(
    workspace_id: Uuid,
    interrupt_before_action: bool,
) -> (StoredExecutionSnapshot, Uuid) {
    let project_id = Uuid::now_v7();
    let agent_id = Uuid::now_v7();
    let workflow_id = Uuid::now_v7();
    let node_id = Uuid::now_v7();
    let action_id = Uuid::now_v7();
    let entrypoint_id = Uuid::now_v7();
    let authoring = CanonicalAuthoringProject {
        schema_version: "1.0".into(),
        project_id,
        name: "Workflow fixture".into(),
        description: String::new(),
        agents: vec![
            AuthoringLlmAgent {
                id: agent_id,
                name: "Worker".into(),
                description: String::new(),
                provider: "gemini".into(),
                model: "gemini-2.5-flash".into(),
                instruction: "Complete the graph step.".into(),
                temperature: Some(0.0),
                max_output_tokens: Some(128),
                x: 0.0,
                y: 0.0,
            }
            .into(),
        ],
        entrypoints: vec![AuthoringManualEntrypoint {
            id: entrypoint_id,
            activation_id: Uuid::now_v7(),
            key: "workflow".into(),
            name: "Workflow".into(),
            mode: AuthoringManualMode::SingleTurn,
            agent_id: Some(agent_id),
            workflow_id: None,
            team_id: None,
            starters: None,
        }],
        toolsets: vec![],
        tests: None,
        workflows: Vec::new(),
        teams: Vec::new(),
    };
    let mut bundle = CanonicalAuthoringProject::blank(project_id, "Workflow fixture");
    authoring.apply_to(&mut bundle).unwrap();
    bundle.project.workflows.insert(
        workflow_id,
        WorkflowDefinition {
            id: workflow_id,
            name: "Direct graph".into(),
            description: "One real ADK graph node".into(),
            interface: WorkflowInterfaceContract::default(),
            spec: WorkflowSpec::Declarative(DeclarativeGraphSpec {
                state: WorkflowStateSchema::default(),
                nodes: std::collections::BTreeMap::from([
                    (
                        node_id,
                        WorkflowNode {
                            id: node_id,
                            runtime_name: StableKey::new("worker_step").unwrap(),
                            name: "Worker step".into(),
                            spec: WorkflowNodeSpec::Agent(AgentNodeSpec {
                                agent: RunnableRef::Agent(ComponentSourceRef::Local {
                                    component_id: agent_id,
                                }),
                                input_mapping: std::collections::BTreeMap::new(),
                                output_mapping: std::collections::BTreeMap::new(),
                            }),
                            graph_policy: NodeGraphPolicy {
                                interrupt_before: interrupt_before_action,
                                ..Default::default()
                            },
                            ports: NodePortContract::default(),
                            annotations: std::collections::BTreeMap::new(),
                        },
                    ),
                    (
                        action_id,
                        WorkflowNode {
                            id: action_id,
                            runtime_name: StableKey::new("set_result").unwrap(),
                            name: "Set result".into(),
                            spec: WorkflowNodeSpec::Action(Box::new(ActionSpec::Set(
                                ActionConfig {
                                    values: std::collections::BTreeMap::from([(
                                        "values".into(),
                                        serde_json::json!("result=workflow complete"),
                                    )]),
                                    ..Default::default()
                                },
                            ))),
                            graph_policy: NodeGraphPolicy::default(),
                            ports: NodePortContract::default(),
                            annotations: std::collections::BTreeMap::new(),
                        },
                    ),
                ]),
                edges: vec![
                    WorkflowEdge::Entry {
                        targets: vec![node_id],
                    },
                    WorkflowEdge::Direct {
                        source: node_id,
                        target: WorkflowTarget::Node(action_id),
                    },
                    WorkflowEdge::Direct {
                        source: action_id,
                        target: WorkflowTarget::End,
                    },
                ],
                execution: GraphExecutionPolicy {
                    strict_channels: true,
                    recursion_limit: 25,
                    max_parallel_nodes: 2,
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
            annotations: std::collections::BTreeMap::new(),
        },
    );
    bundle
        .project
        .entrypoints
        .get_mut(&entrypoint_id)
        .unwrap()
        .runnable = RunnableRef::Workflow(ComponentSourceRef::Local {
        component_id: workflow_id,
    });
    let content = resolve_execution_snapshot(
        &bundle.project,
        1,
        SnapshotOptions {
            target: SnapshotTarget::Native,
            entrypoint_ids: BTreeSet::from([entrypoint_id]),
        },
    )
    .unwrap();
    (
        StoredExecutionSnapshot {
            id: Uuid::now_v7(),
            workspace_id,
            project_id,
            project_revision: 1,
            target: SnapshotTarget::Native,
            options: content.options.clone(),
            snapshot_checksum: content.snapshot_checksum.clone(),
            source_checksum: content.source_checksum.clone(),
            dependency_lock_checksum: content.dependency_lock.checksum.clone(),
            artifact_id: Uuid::now_v7(),
            retention: SnapshotRetention::Ephemeral,
            expires_at: None,
            promoted: false,
            active_session_count: 0,
            idempotency_key: None,
            created_by: Uuid::now_v7(),
            created_at: "2026-08-22T00:00:00Z".into(),
            content,
        },
        entrypoint_id,
    )
}

#[tokio::test]
async fn provider_free_target_negotiates_runs_cancels_and_shuts_down() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot(workspace_id);
    let host = LocalRunManager::with_worker_executable(env!("CARGO_BIN_EXE_adk-studio"));

    let started = host
        .start_scripted(workspace, "protocol-user", &snapshot, entrypoint_id)
        .await
        .unwrap();
    assert_eq!(started.status, LocalRunStatus::Ready);
    assert_eq!(started.snapshot_id, snapshot.id);
    assert_eq!(started.snapshot_checksum, snapshot.snapshot_checksum);
    assert_eq!(started.entrypoint_id, entrypoint_id);
    assert!(started.build_id.starts_with("scripted:"));

    let completed = host
        .input(workspace, started.id, "hello".into())
        .await
        .unwrap();
    assert_eq!(completed.status, LocalRunStatus::Completed);
    let events = host.events(workspace, started.id, 0).await.unwrap();
    let session_sequences = events
        .iter()
        .filter(|event| event.session_id == Some(started.id))
        .map(|event| event.sequence)
        .collect::<Vec<_>>();
    assert_eq!(session_sequences, vec![1, 2, 3, 4, 5, 6]);
    assert!(events.iter().any(|event| matches!(
        &event.event,
        adk_studio_core::TargetEventKind::Response { content }
            if content["text"] == "Scripted response: hello"
    )));

    let cancelled = host
        .cancel(workspace, started.id, Some("conformance".into()))
        .await
        .unwrap();
    assert_eq!(cancelled.status, LocalRunStatus::Cancelled);
    let stopped = host.stop(workspace, started.id).await.unwrap();
    assert_eq!(stopped.status, LocalRunStatus::Stopped);

    // Terminating the child does not terminate or poison the Studio host.
    let restarted = host
        .start_scripted(workspace, "protocol-user", &snapshot, entrypoint_id)
        .await
        .unwrap();
    assert_ne!(restarted.id, started.id);
    host.stop(workspace, restarted.id).await.unwrap();
}

#[tokio::test]
async fn run_records_and_events_are_workspace_scoped() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot(workspace_id);
    let host = LocalRunManager::with_worker_executable(env!("CARGO_BIN_EXE_adk-studio"));
    let run = host
        .start_scripted(workspace, "owner", &snapshot, entrypoint_id)
        .await
        .unwrap();
    let other = WorkspaceScope::new(Uuid::now_v7());
    assert!(host.record(other, run.id).await.is_err());
    assert!(host.events(other, run.id, 0).await.is_err());
    host.stop(workspace, run.id).await.unwrap();
}

#[tokio::test]
async fn the_runs_list_is_newest_first_workspace_scoped_and_keeps_finished_runs() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot(workspace_id);
    let host = LocalRunManager::with_worker_executable(env!("CARGO_BIN_EXE_adk-studio"));
    assert!(host.list(workspace).await.is_empty());

    let first = host
        .start_scripted(workspace, "owner", &snapshot, entrypoint_id)
        .await
        .unwrap();
    let second = host
        .start_scripted(workspace, "owner", &snapshot, entrypoint_id)
        .await
        .unwrap();
    host.input(workspace, first.id, "hello there".into())
        .await
        .unwrap();

    let listed = host.list(workspace).await;
    assert_eq!(
        listed.iter().map(|run| run.id).collect::<Vec<_>>(),
        vec![second.id, first.id],
        "newest first"
    );
    let ran = &listed[1];
    assert_eq!(ran.project_id, snapshot.project_id);
    assert_eq!(ran.project_name, "Protocol fixture");
    assert_eq!(ran.entrypoint_id, entrypoint_id);
    assert_eq!(ran.entrypoint_name, "Chat");
    assert_eq!(ran.target, SnapshotTarget::Native);
    assert_eq!(ran.status, LocalRunStatus::Completed);
    assert_eq!(ran.started_at, first.created_at);
    // session_started, input, chunk, usage, response, completed.
    assert_eq!(ran.last_sequence, 6);
    assert!(!ran.pending_interrupt);
    // "hello there" and "Scripted response: hello there".
    assert_eq!(ran.tokens_used, 6);
    assert_eq!(ran.max_tokens, None);
    assert_eq!(ran.steps_total, 1);
    assert_eq!(listed[0].status, LocalRunStatus::Ready);
    assert_eq!(listed[0].last_sequence, 1);
    assert_eq!(listed[0].tokens_used, 0);

    // Another workspace sees none of them.
    assert!(
        host.list(WorkspaceScope::new(Uuid::now_v7()))
            .await
            .is_empty()
    );

    // A stopped run stays listed until it is cleared; a live one is not
    // cleared from under its worker.
    host.stop(workspace, first.id).await.unwrap();
    let listed = host.list(workspace).await;
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[1].status, LocalRunStatus::Stopped);
    assert_eq!(host.clear_finished(workspace).await, vec![first.id]);
    let listed = host.list(workspace).await;
    assert_eq!(
        listed.iter().map(|run| run.id).collect::<Vec<_>>(),
        vec![second.id]
    );
    host.stop(workspace, second.id).await.unwrap();
}

#[tokio::test]
async fn steering_a_run_with_no_turn_in_flight_is_refused_and_recorded() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot(workspace_id);
    let host = LocalRunManager::with_worker_executable(env!("CARGO_BIN_EXE_adk-studio"));
    let run = host
        .start_scripted(workspace, "owner", &snapshot, entrypoint_id)
        .await
        .unwrap();

    assert!(matches!(
        host.steer(workspace, run.id, "   ".into()).await,
        Err(LocalRunError::InvalidInput(_))
    ));
    assert!(matches!(
        host.steer(workspace, run.id, "use metric units".into())
            .await,
        Err(LocalRunError::NoActiveTurn)
    ));
    // The refusal is an event of the run, not only an error to the caller.
    let events = host.events(workspace, run.id, 0).await.unwrap();
    assert!(events.iter().any(|event| matches!(
        &event.event,
        adk_studio_core::TargetEventKind::Steer(steer)
            if steer.status == adk_studio_core::TargetSteerStatus::NoActiveTurn
                && steer.steer_id.is_none()
    )));
    // Another workspace cannot steer it, and the run is still usable.
    assert!(
        host.steer(
            WorkspaceScope::new(Uuid::now_v7()),
            run.id,
            "use metric units".into()
        )
        .await
        .is_err()
    );
    let completed = host.input(workspace, run.id, "hello".into()).await.unwrap();
    assert_eq!(completed.status, LocalRunStatus::Completed);

    host.stop(workspace, run.id).await.unwrap();
    assert!(matches!(
        host.steer(workspace, run.id, "too late".into()).await,
        Err(LocalRunError::NoActiveTurn)
    ));
}

#[tokio::test]
async fn a_run_stops_itself_when_it_passes_its_token_ceiling() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot(workspace_id);
    let host = LocalRunManager::with_worker_executable(env!("CARGO_BIN_EXE_adk-studio"));
    let run = host
        .start_scripted(workspace, "owner", &snapshot, entrypoint_id)
        .await
        .unwrap();
    assert!(matches!(
        host.set_token_ceiling(workspace, run.id, Some(0)).await,
        Err(LocalRunError::InvalidInput(_))
    ));
    let limited = host
        .set_token_ceiling(workspace, run.id, Some(10))
        .await
        .unwrap();
    assert_eq!(limited.max_tokens, Some(10));
    assert_eq!(limited.tokens_used, 0);

    // 1 + 3 words: under the ceiling, so the run carries on.
    let first = host.input(workspace, run.id, "hello".into()).await.unwrap();
    assert_eq!(first.status, LocalRunStatus::Completed);
    assert_eq!(first.tokens_used, 4);
    assert_eq!(first.stop_reason, None);

    // 3 + 5 more words: 12 of 10.
    host.input(workspace, run.id, "one two three".into())
        .await
        .unwrap();
    let mut stopped = host.record(workspace, run.id).await.unwrap();
    for _ in 0..100 {
        if stopped.status == LocalRunStatus::Cancelled {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        stopped = host.record(workspace, run.id).await.unwrap();
    }
    assert_eq!(stopped.status, LocalRunStatus::Cancelled);
    assert_eq!(stopped.tokens_used, 12);
    assert_eq!(
        stopped.stop_reason.as_deref(),
        Some("token_budget_exceeded")
    );

    // The log ends with a terminal event that says why.
    let events = host.events(workspace, run.id, 0).await.unwrap();
    assert!(
        events.iter().any(|event| matches!(
            &event.event,
            adk_studio_core::TargetEventKind::Cancelled { reason: Some(reason) }
                if reason.starts_with("run_token_budget_exceeded")
                    && reason.contains("12 of its 10 tokens")
        )),
        "{:?}",
        events.iter().map(|event| &event.event).collect::<Vec<_>>()
    );
    let listed = host.list(workspace).await;
    assert_eq!(listed[0].tokens_used, 12);
    assert_eq!(listed[0].max_tokens, Some(10));
    assert_eq!(
        listed[0].stop_reason.as_deref(),
        Some("token_budget_exceeded")
    );

    // It takes no further turn, and an ordinary stop still works on it.
    assert!(matches!(
        host.input(workspace, run.id, "again".into()).await,
        Err(LocalRunError::BudgetExceeded {
            used: 12,
            ceiling: 10
        })
    ));
    assert!(matches!(
        host.steer(workspace, run.id, "too late".into()).await,
        Err(LocalRunError::NoActiveTurn)
    ));
    let ended = host.stop(workspace, run.id).await.unwrap();
    assert_eq!(ended.status, LocalRunStatus::Stopped);
}

#[tokio::test]
#[ignore = "invokes Cargo; run with --ignored"]
async fn a_steered_message_reaches_a_running_scripted_turn() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot(workspace_id);
    let host = Arc::new(LocalRunManager::default());
    // One tool step: model call, tool result, model call. The steer is sent
    // during the first call and is due before the second.
    let run = host
        .start_deterministic_with_options(
            workspace,
            "steer-user",
            &snapshot,
            entrypoint_id,
            DeterministicRunOptions {
                model_delay_ms: 1_500,
                tool_steps: 1,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let run_id = run.id;

    // Nothing is running yet.
    assert!(matches!(
        host.steer(workspace, run_id, "too early".into()).await,
        Err(LocalRunError::NoActiveTurn)
    ));

    let input_host = host.clone();
    let input =
        tokio::spawn(async move { input_host.input(workspace, run_id, "start".into()).await });
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    let receipt = host
        .steer(workspace, run_id, "use metric units".into())
        .await
        .unwrap();
    assert_eq!(receipt.status, adk_studio_core::TargetSteerStatus::Accepted);
    assert!(receipt.steer_id.starts_with("steer-"));

    // The turn was not restarted: the one input completes.
    assert_eq!(
        input.await.unwrap().unwrap().status,
        LocalRunStatus::Completed
    );
    let events = host.events(workspace, run_id, 0).await.unwrap();
    let position = |status: adk_studio_core::TargetSteerStatus| {
        events.iter().position(|event| {
            matches!(
                &event.event,
                adk_studio_core::TargetEventKind::Steer(steer)
                    if steer.status == status
                        && steer.steer_id.as_deref() == Some(receipt.steer_id.as_str())
            )
        })
    };
    let accepted = position(adk_studio_core::TargetSteerStatus::Accepted).expect("accepted");
    let delivered = position(adk_studio_core::TargetSteerStatus::Delivered).unwrap_or_else(|| {
        panic!(
            "the steered message was never delivered: {:?}",
            events.iter().map(|event| &event.event).collect::<Vec<_>>()
        )
    });
    let completed = events
        .iter()
        .position(|event| matches!(event.event, adk_studio_core::TargetEventKind::Completed))
        .expect("completed");
    assert!(accepted < delivered && delivered < completed);
    assert!(position(adk_studio_core::TargetSteerStatus::Returned).is_none());
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.event, adk_studio_core::TargetEventKind::Completed))
            .count(),
        1
    );
    host.stop(workspace, run_id).await.unwrap();
}

#[tokio::test]
#[ignore = "invokes Cargo; run with --ignored"]
async fn a_steer_the_turn_never_reaches_a_safe_point_for_is_handed_back() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot(workspace_id);
    let host = Arc::new(LocalRunManager::default());
    // No tool step: the agent answers in one model call, so nothing takes
    // the message before the turn ends.
    let run = host
        .start_deterministic_with_options(
            workspace,
            "steer-user",
            &snapshot,
            entrypoint_id,
            DeterministicRunOptions {
                model_delay_ms: 1_500,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let run_id = run.id;
    let input_host = host.clone();
    let input =
        tokio::spawn(async move { input_host.input(workspace, run_id, "start".into()).await });
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    let receipt = host
        .steer(workspace, run_id, "use metric units".into())
        .await
        .unwrap();
    // The handed-back steer arrives after `completed`; the turn still reads
    // as completed.
    assert_eq!(
        input.await.unwrap().unwrap().status,
        LocalRunStatus::Completed
    );
    let mut returned = false;
    for _ in 0..40 {
        returned = host
            .events(workspace, run_id, 0)
            .await
            .unwrap()
            .iter()
            .any(|event| {
                matches!(
                    &event.event,
                    adk_studio_core::TargetEventKind::Steer(steer)
                        if steer.status == adk_studio_core::TargetSteerStatus::Returned
                            && steer.steer_id.as_deref() == Some(receipt.steer_id.as_str())
                )
            });
        if returned {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(returned, "an unused steer must be reported as returned");
    host.stop(workspace, run_id).await.unwrap();
}

#[tokio::test]
#[ignore = "invokes Cargo; run with --ignored"]
async fn generated_target_reports_usage_and_is_stopped_mid_turn_at_its_ceiling() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot(workspace_id);
    let host = Arc::new(LocalRunManager::default());
    // Four model calls of 40 tokens each, 300 ms apart, against a ceiling of
    // 100: the third call passes it and the fourth must never happen.
    let run = host
        .start_deterministic_with_options(
            workspace,
            "budget-user",
            &snapshot,
            entrypoint_id,
            DeterministicRunOptions {
                model_delay_ms: 300,
                tool_steps: 3,
                tokens_per_call: 40,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    host.set_token_ceiling(workspace, run.id, Some(100))
        .await
        .unwrap();
    let after = host.input(workspace, run.id, "start".into()).await.unwrap();
    assert_eq!(after.status, LocalRunStatus::Cancelled);
    assert_eq!(after.tokens_used, 120);
    assert_eq!(after.stop_reason.as_deref(), Some("token_budget_exceeded"));
    let events = host.events(workspace, run.id, 0).await.unwrap();
    assert!(events.iter().any(|event| matches!(
        &event.event,
        adk_studio_core::TargetEventKind::Cancelled { reason: Some(reason) }
            if reason.starts_with("run_token_budget_exceeded")
    )));
    assert!(
        !events
            .iter()
            .any(|event| matches!(event.event, adk_studio_core::TargetEventKind::Completed)),
        "the turn must not run on to completion"
    );
    // The worker is shut down while its turn is still unwinding. Whatever it
    // was writing then, the run stays stopped at its ceiling, not failed.
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    let settled = host.record(workspace, run.id).await.unwrap();
    assert_eq!(settled.status, LocalRunStatus::Cancelled);
    assert_eq!(settled.tokens_used, 120);
    assert!(matches!(
        host.input(workspace, run.id, "again".into()).await,
        Err(LocalRunError::BudgetExceeded { .. })
    ));
    host.stop(workspace, run.id).await.unwrap();
}

#[test]
fn a_live_run_accepts_a_tool_server_the_target_starts_itself() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot_with_toolsets(
        workspace_id,
        60_000,
        "openai",
        "gpt-5-mini",
        vec![studio_as_a_tool_server(std::path::Path::new("."))],
    );
    let manifest = &snapshot.content.entrypoints[&entrypoint_id];
    let describe = |mcp: RuntimeBindingSource| {
        manifest
            .bindings
            .iter()
            .map(|binding| {
                RuntimeBindingDescriptor::for_requirement(
                    binding,
                    match binding.kind {
                        adk_studio_core::BindingKind::Mcp => mcp.clone(),
                        adk_studio_core::BindingKind::Credential => {
                            RuntimeBindingSource::Environment {
                                variable: "OPENAI_API_KEY".into(),
                            }
                        }
                        _ => RuntimeBindingSource::GeneratedTarget,
                    },
                )
                .unwrap()
            })
            .collect::<Vec<_>>()
    };
    let resolved = RuntimeBindingSet::resolve(
        workspace,
        manifest,
        describe(RuntimeBindingSource::GeneratedTarget),
    )
    .unwrap();
    assert!(resolved.bindings.iter().any(|binding| binding.kind
        == adk_studio_core::BindingKind::Mcp
        && binding.key == "studio"));
    // A tool server is a program, not a secret read from a variable.
    assert!(matches!(
        RuntimeBindingSet::resolve(
            workspace,
            manifest,
            describe(RuntimeBindingSource::Environment {
                variable: "STUDIO".into()
            }),
        ),
        Err(LocalRunError::IncompatibleBindingSource { .. })
    ));
}

/// Studio's own MCP server over an empty workspace folder: a real stdio MCP
/// server that needs nothing installed.
fn studio_as_a_tool_server(workspace_dir: &std::path::Path) -> AuthoringToolset {
    AuthoringToolset {
        id: Uuid::now_v7(),
        key: "studio".into(),
        name: "Studio projects".into(),
        command: env!("CARGO_BIN_EXE_adk-studio").into(),
        arguments: vec![
            "--dir".into(),
            workspace_dir.display().to_string(),
            "mcp".into(),
        ],
        credentials: vec![],
        url: None,
        headers: vec![],
        builtin: None,
    }
}

#[tokio::test]
#[ignore = "invokes Cargo; run with --ignored"]
async fn generated_target_calls_a_real_tool_on_an_mcp_server() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let dir = std::env::temp_dir().join(format!("adk-studio-mcp-fixture-{workspace_id}"));
    std::fs::create_dir_all(&dir).unwrap();
    let (snapshot, entrypoint_id) = snapshot_with_toolsets(
        workspace_id,
        60_000,
        "openai",
        "gpt-5-mini",
        vec![studio_as_a_tool_server(&dir)],
    );
    // The snapshot asks the host for the server as a binding.
    assert!(
        snapshot.content.entrypoints[&entrypoint_id]
            .bindings
            .iter()
            .any(|binding| binding.kind == adk_studio_core::BindingKind::Mcp
                && binding.key == "studio")
    );
    let host = LocalRunManager::default();
    let run = host
        .start_deterministic_with_options(
            workspace,
            "tool-user",
            &snapshot,
            entrypoint_id,
            DeterministicRunOptions {
                tool_call: Some(adk_studio::local_run::ScriptedToolCallOption {
                    name: "studio_workspace".into(),
                    arguments: serde_json::json!({}),
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let completed = host
        .input(workspace, run.id, "list my projects".into())
        .await
        .unwrap();
    let events = host.events(workspace, run.id, 0).await.unwrap();
    let kinds = || events.iter().map(|event| &event.event).collect::<Vec<_>>();
    assert_eq!(completed.status, LocalRunStatus::Completed, "{:?}", kinds());
    assert!(
        events.iter().any(|event| matches!(
            &event.event,
            adk_studio_core::TargetEventKind::ToolCall { name, .. } if name == "studio_workspace"
        )),
        "no tool call: {:?}",
        kinds()
    );
    // The result is the server's real answer about the folder it was given.
    let result = events
        .iter()
        .find_map(|event| match &event.event {
            adk_studio_core::TargetEventKind::ToolResult { name, result, .. }
                if name == "studio_workspace" =>
            {
                Some(result.to_string())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no tool result: {:?}", kinds()));
    assert!(result.contains("projects"), "{result}");
    assert!(!result.contains("not found"), "{result}");
    host.stop(workspace, run.id).await.unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

/// Studio's own MCP server over HTTP on a free loopback port, optionally
/// requiring a bearer token. Killed when the guard drops.
struct RemoteStudio {
    child: std::process::Child,
    url: String,
}

impl Drop for RemoteStudio {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn remote_studio(workspace_dir: &std::path::Path, token: Option<&str>) -> RemoteStudio {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_adk-studio"));
    command
        .args(["--dir", &workspace_dir.display().to_string(), "mcp", "--http", &port.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .env_remove("ADK_STUDIO_MCP_TOKEN");
    if let Some(token) = token {
        command.env("ADK_STUDIO_MCP_TOKEN", token);
    }
    let child = command.spawn().unwrap();
    let url = format!("http://127.0.0.1:{port}/mcp");
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    RemoteStudio { child, url }
}

fn remote_tool_server(url: &str, token_slot: Option<&str>) -> AuthoringToolset {
    AuthoringToolset {
        id: Uuid::now_v7(),
        key: "remote_studio".into(),
        name: "Remote studio".into(),
        command: String::new(),
        arguments: vec![],
        credentials: vec![],
        url: Some(url.into()),
        headers: token_slot
            .map(|slot| {
                vec![adk_studio_core::AuthoringToolsetHeader {
                    name: "Authorization".into(),
                    credential: slot.into(),
                    prefix: "Bearer ".into(),
                }]
            })
            .unwrap_or_default(),
        builtin: None,
    }
}

/// Start a scripted run that calls `studio_workspace` on its first model turn
/// and send one message. Returns the turn and, after waiting, any held calls.
async fn scripted_turn_with_approvals(
    toolsets: Vec<AuthoringToolset>,
    approvals: Vec<adk_studio_core::AuthoringToolsetApproval>,
) -> (
    std::sync::Arc<LocalRunManager>,
    WorkspaceScope,
    Uuid,
    Vec<adk_studio::local_run::HeldToolCall>,
    tokio::task::JoinHandle<Result<adk_studio::local_run::LocalRunRecord, adk_studio::local_run::LocalRunError>>,
) {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) =
        snapshot_with_approvals(workspace_id, 60_000, "openai", "gpt-5-mini", toolsets, false, approvals);
    let host = std::sync::Arc::new(LocalRunManager::default());
    let run = host
        .start_deterministic_with_options(
            workspace,
            "tool-user",
            &snapshot,
            entrypoint_id,
            DeterministicRunOptions {
                tool_call: Some(adk_studio::local_run::ScriptedToolCallOption {
                    name: "studio_workspace".into(),
                    arguments: serde_json::json!({}),
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let turn = {
        let host = host.clone();
        tokio::spawn(async move { host.input(workspace, run.id, "list my projects".into()).await })
    };
    let mut held = Vec::new();
    for _ in 0..600 {
        held = host.held_tool_calls(workspace, run.id).await.unwrap();
        if !held.is_empty() || turn.is_finished() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    (host, workspace, run.id, held, turn)
}

fn ran(events: &[adk_studio_core::TargetEvent], tool: &str) -> Option<String> {
    events.iter().find_map(|event| match &event.event {
        adk_studio_core::TargetEventKind::ToolResult { name, result, .. } if name == tool => {
            Some(result.to_string())
        }
        _ => None,
    })
}

#[tokio::test]
#[ignore = "invokes Cargo; run with --ignored"]
async fn only_the_tool_server_that_asks_holds_its_calls() {
    let dir = std::env::temp_dir().join(format!("adk-studio-ask-server-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();

    // Asking before every tool of the server: the agent learns the server's
    // tool names when it is built, and the call is held.
    let server = studio_as_a_tool_server(&dir);
    let every = vec![adk_studio_core::AuthoringToolsetApproval { toolset_id: server.id, tools: vec![] }];
    let (host, workspace, run_id, held, turn) = scripted_turn_with_approvals(vec![server], every).await;
    assert_eq!(held.len(), 1, "the call was not held");
    assert_eq!(held[0].name, "studio_workspace");
    host.decide_tool_call(workspace, run_id, held[0].call_id.clone(), true, None)
        .await
        .unwrap();
    let completed = turn.await.unwrap().unwrap();
    assert_eq!(completed.status, LocalRunStatus::Completed);
    let events = host.events(workspace, run_id, 0).await.unwrap();
    assert!(ran(&events, "studio_workspace").is_some_and(|result| result.contains("projects")));
    host.stop(workspace, run_id).await.unwrap();

    // Asking only before another of its tools: this call runs without a hold.
    let server = studio_as_a_tool_server(&dir);
    let other = vec![adk_studio_core::AuthoringToolsetApproval {
        toolset_id: server.id,
        tools: vec!["studio_check".into()],
    }];
    let (host, workspace, run_id, held, turn) = scripted_turn_with_approvals(vec![server], other).await;
    assert!(held.is_empty(), "a tool nobody asked about was held: {held:?}");
    let completed = turn.await.unwrap().unwrap();
    assert_eq!(completed.status, LocalRunStatus::Completed);
    let events = host.events(workspace, run_id, 0).await.unwrap();
    assert!(
        ran(&events, "studio_workspace").is_some_and(|result| result.contains("projects")),
        "{:?}",
        events.iter().map(|event| &event.event).collect::<Vec<_>>()
    );
    host.stop(workspace, run_id).await.unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
#[ignore = "invokes Cargo; run with --ignored"]
async fn generated_target_calls_a_tool_on_a_remote_mcp_server() {
    let dir = std::env::temp_dir().join(format!("adk-studio-remote-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    // Scripted runs carry no credential values, so this server takes none.
    let remote = remote_studio(&dir, None);
    let (host, workspace, run_id, held, turn) =
        scripted_turn_with_approvals(vec![remote_tool_server(&remote.url, None)], vec![]).await;
    assert!(held.is_empty());
    let completed = turn.await.unwrap().unwrap();
    let events = host.events(workspace, run_id, 0).await.unwrap();
    assert_eq!(
        completed.status,
        LocalRunStatus::Completed,
        "{:?}",
        events.iter().map(|event| &event.event).collect::<Vec<_>>()
    );
    let result = ran(&events, "studio_workspace").expect("the remote tool ran");
    assert!(result.contains("projects"), "{result}");
    host.stop(workspace, run_id).await.unwrap();

    // A remote server that is not there fails the turn and names itself.
    drop(remote);
    let (host, workspace, run_id, _, turn) = scripted_turn_with_approvals(
        vec![remote_tool_server("http://127.0.0.1:9/mcp", None)],
        vec![],
    )
    .await;
    let _ = turn.await.unwrap();
    let events = host.events(workspace, run_id, 0).await.unwrap();
    let failure = events
        .iter()
        .find_map(|event| match &event.event {
            adk_studio_core::TargetEventKind::Failure { message, .. } => Some(message.clone()),
            _ => None,
        })
        .expect("the turn failed");
    assert!(failure.contains("Remote studio"), "{failure}");
    host.stop(workspace, run_id).await.unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
#[ignore = "invokes Cargo and a live model; run with --ignored"]
async fn a_live_model_calls_a_tool_on_a_remote_server_that_needs_a_token() {
    if std::env::var("ANTHROPIC_API_KEY").is_err() {
        eprintln!("skipped: ANTHROPIC_API_KEY is not set");
        return;
    }
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let dir = std::env::temp_dir().join(format!("adk-studio-remote-live-{workspace_id}"));
    std::fs::create_dir_all(&dir).unwrap();
    let token = format!("t-{}", Uuid::now_v7().simple());
    let remote = remote_studio(&dir, Some(&token));
    // The run reads the slot from the host environment, as it would a real token.
    // SAFETY: set before any run starts; no other test reads this variable.
    unsafe { std::env::set_var("STUDIO_REMOTE_TEST_TOKEN", &token) };
    let (snapshot, entrypoint_id) = snapshot_with_toolsets(
        workspace_id,
        120_000,
        "anthropic",
        "claude-opus-5-5",
        vec![remote_tool_server(&remote.url, Some("studio_remote_test_token"))],
    );
    let host = LocalRunManager::default();
    let run = host.start(workspace, "tool-user", &snapshot, entrypoint_id).await.unwrap();
    let completed = host
        .input(
            workspace,
            run.id,
            "Call the studio_workspace tool, then tell me how many projects it lists.".into(),
        )
        .await
        .unwrap();
    let events = host.events(workspace, run.id, 0).await.unwrap();
    assert_eq!(
        completed.status,
        LocalRunStatus::Completed,
        "{:?}",
        events.iter().map(|event| &event.event).collect::<Vec<_>>()
    );
    let result = ran(&events, "studio_workspace").expect("the model called the remote tool");
    assert!(result.contains("projects"), "the token reached the server: {result}");
    host.stop(workspace, run.id).await.unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

/// Start a scripted run whose agent asks before tools and whose first model
/// turn calls `studio_workspace`, send one message, and wait for the hold.
async fn run_holding_a_tool_call(
    turn_timeout_ms: u64,
) -> (
    std::sync::Arc<LocalRunManager>,
    WorkspaceScope,
    Uuid,
    adk_studio::local_run::HeldToolCall,
    tokio::task::JoinHandle<Result<adk_studio::local_run::LocalRunRecord, adk_studio::local_run::LocalRunError>>,
    std::path::PathBuf,
) {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let dir = std::env::temp_dir().join(format!("adk-studio-approval-{workspace_id}"));
    std::fs::create_dir_all(&dir).unwrap();
    let (snapshot, entrypoint_id) = snapshot_with_tools(
        workspace_id,
        turn_timeout_ms,
        "openai",
        "gpt-5-mini",
        vec![studio_as_a_tool_server(&dir)],
        true,
    );
    let host = std::sync::Arc::new(LocalRunManager::default());
    let run = host
        .start_deterministic_with_options(
            workspace,
            "tool-user",
            &snapshot,
            entrypoint_id,
            DeterministicRunOptions {
                tool_call: Some(adk_studio::local_run::ScriptedToolCallOption {
                    name: "studio_workspace".into(),
                    arguments: serde_json::json!({}),
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let turn = {
        let host = host.clone();
        tokio::spawn(async move { host.input(workspace, run.id, "list my projects".into()).await })
    };
    let mut held = Vec::new();
    for _ in 0..600 {
        held = host.held_tool_calls(workspace, run.id).await.unwrap();
        if !held.is_empty() || turn.is_finished() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let events = host.events(workspace, run.id, 0).await.unwrap();
    assert_eq!(
        held.len(),
        1,
        "the call was not held: {:?}",
        events.iter().map(|event| &event.event).collect::<Vec<_>>()
    );
    (host, workspace, run.id, held.remove(0), turn, dir)
}

#[tokio::test]
#[ignore = "invokes Cargo; run with --ignored"]
async fn a_held_tool_call_runs_once_a_person_allows_it() {
    // A turn timeout far shorter than the wait: holding for a person must not
    // count against the agent.
    let (host, workspace, run_id, held, turn, dir) = run_holding_a_tool_call(3_000).await;
    assert_eq!(held.name, "studio_workspace");
    assert_eq!(held.arguments, serde_json::json!({}));
    // The run says it is waiting, and nothing ran yet.
    let listed = host.list(workspace).await;
    assert_eq!(listed[0].held_tool_calls, vec![held.clone()]);
    let before = host.events(workspace, run_id, 0).await.unwrap();
    assert!(!before.iter().any(|event| matches!(
        &event.event,
        adk_studio_core::TargetEventKind::ToolResult { .. }
    )));
    tokio::time::sleep(std::time::Duration::from_secs(4)).await;
    assert!(!turn.is_finished(), "the turn timed out while waiting for a person");

    // A decision for a call that is not held is refused and changes nothing.
    assert!(matches!(
        host.decide_tool_call(workspace, run_id, "nope".into(), true, None).await,
        Err(adk_studio::local_run::LocalRunError::NoHeldToolCall(_))
    ));

    let receipt = host
        .decide_tool_call(workspace, run_id, held.call_id.clone(), true, None)
        .await
        .unwrap();
    assert_eq!(receipt.status, adk_studio_core::TargetToolApprovalStatus::Allowed);
    let completed = turn.await.unwrap().unwrap();
    assert_eq!(completed.status, LocalRunStatus::Completed);
    let events = host.events(workspace, run_id, 0).await.unwrap();
    let result = events
        .iter()
        .find_map(|event| match &event.event {
            adk_studio_core::TargetEventKind::ToolResult { name, result, .. }
                if name == "studio_workspace" =>
            {
                Some(result.to_string())
            }
            _ => None,
        })
        .expect("the allowed call ran");
    assert!(result.contains("projects"), "{result}");
    assert!(host.list(workspace).await[0].held_tool_calls.is_empty());
    // The same call cannot be decided twice.
    assert!(host
        .decide_tool_call(workspace, run_id, held.call_id, false, None)
        .await
        .is_err());
    host.stop(workspace, run_id).await.unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
#[ignore = "invokes Cargo; run with --ignored"]
async fn a_denied_tool_call_does_not_run_and_the_model_is_told_why() {
    let (host, workspace, run_id, held, turn, dir) = run_holding_a_tool_call(60_000).await;
    let receipt = host
        .decide_tool_call(
            workspace,
            run_id,
            held.call_id.clone(),
            false,
            Some("  not while I am away  ".into()),
        )
        .await
        .unwrap();
    assert_eq!(receipt.status, adk_studio_core::TargetToolApprovalStatus::Denied);
    let completed = turn.await.unwrap().unwrap();
    assert_eq!(completed.status, LocalRunStatus::Completed);
    let events = host.events(workspace, run_id, 0).await.unwrap();
    let results = events
        .iter()
        .filter_map(|event| match &event.event {
            adk_studio_core::TargetEventKind::ToolResult { name, result, .. }
                if name == "studio_workspace" =>
            {
                Some(result.to_string())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    // What the model reads in place of a result is the refusal, not the
    // server's answer.
    assert_eq!(results.len(), 1, "{results:?}");
    assert!(results[0].contains("not while I am away"), "{}", results[0]);
    assert!(!results[0].contains("\"projects\""), "{}", results[0]);
    assert!(events.iter().any(|event| matches!(
        &event.event,
        adk_studio_core::TargetEventKind::ToolApproval(approval)
            if approval.status == adk_studio_core::TargetToolApprovalStatus::Denied
                && approval.reason.as_deref() == Some("not while I am away")
    )));
    host.stop(workspace, run_id).await.unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
#[ignore = "uses ANTHROPIC_API_KEY and performs one live turn with a tool call"]
async fn a_live_model_calls_a_tool_on_an_mcp_server() {
    if std::env::var("ANTHROPIC_API_KEY").is_err() {
        eprintln!("skipped: ANTHROPIC_API_KEY is not set");
        return;
    }
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let dir = std::env::temp_dir().join(format!("adk-studio-mcp-live-{workspace_id}"));
    std::fs::create_dir_all(&dir).unwrap();
    let (snapshot, entrypoint_id) = snapshot_with_toolsets(
        workspace_id,
        120_000,
        "anthropic",
        "claude-opus-5-5",
        vec![studio_as_a_tool_server(&dir)],
    );
    let host = LocalRunManager::default();
    let run = host
        .start(workspace, "tool-user", &snapshot, entrypoint_id)
        .await
        .unwrap();
    let completed = host
        .input(
            workspace,
            run.id,
            "Call the studio_workspace tool, then tell me how many projects it lists.".into(),
        )
        .await
        .unwrap();
    let events = host.events(workspace, run.id, 0).await.unwrap();
    let kinds = || events.iter().map(|event| &event.event).collect::<Vec<_>>();
    assert_eq!(completed.status, LocalRunStatus::Completed, "{:?}", kinds());
    assert!(
        events.iter().any(|event| matches!(
            &event.event,
            adk_studio_core::TargetEventKind::ToolCall { name, .. } if name == "studio_workspace"
        )),
        "the model did not call the tool: {:?}",
        kinds()
    );
    assert!(events.iter().any(|event| matches!(
        &event.event,
        adk_studio_core::TargetEventKind::ToolResult { name, .. } if name == "studio_workspace"
    )));
    let said: String = events
        .iter()
        .filter_map(|event| match &event.event {
            adk_studio_core::TargetEventKind::OutputChunk { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(!said.trim().is_empty());
    // Streamed text is not sent again when the model call closes.
    let half = said.len() / 2;
    assert!(
        !(said.len() > 20 && said.is_char_boundary(half) && said[..half] == said[half..]),
        "the reply was sent twice: {said}"
    );
    host.stop(workspace, run.id).await.unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
#[ignore = "invokes Cargo; run with --ignored"]
async fn a_tool_server_that_cannot_start_fails_the_turn_by_name() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let mut server = studio_as_a_tool_server(std::path::Path::new("."));
    server.name = "Orders database".into();
    server.command = "adk-studio-no-such-tool-server".into();
    let (snapshot, entrypoint_id) =
        snapshot_with_toolsets(workspace_id, 60_000, "openai", "gpt-5-mini", vec![server]);
    let host = LocalRunManager::default();
    let run = host
        .start_deterministic(workspace, "tool-user", &snapshot, entrypoint_id)
        .await
        .unwrap();
    let _ = host.input(workspace, run.id, "hello".into()).await;
    let events = host.events(workspace, run.id, 0).await.unwrap();
    let described = format!(
        "{:?}",
        events.iter().map(|event| &event.event).collect::<Vec<_>>()
    );
    assert!(described.contains("tool_server_unavailable"), "{described}");
    assert!(described.contains("Orders database"), "{described}");
    let _ = host.stop(workspace, run.id).await;
}

#[tokio::test]
#[ignore = "invokes Cargo; run with --ignored"]
async fn exact_snapshot_native_target_compiles_and_negotiates() {
    let workspace_id = Uuid::now_v7();
    let (snapshot, entrypoint_id) = snapshot(workspace_id);
    let build = adk_studio::native_target::prepare_native_target(&snapshot, entrypoint_id)
        .await
        .unwrap();
    let mut child = tokio::process::Command::new(build.executable)
        .env_clear()
        .env("OPENAI_API_KEY", "protocol-placeholder-not-used")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap()).lines();
    for command in [
        adk_studio_core::TargetCommand::new(adk_studio_core::TargetCommandKind::Handshake {
            host: "compile-test".into(),
        }),
        adk_studio_core::TargetCommand::new(
            adk_studio_core::TargetCommandKind::DescribeEntrypoints,
        ),
        adk_studio_core::TargetCommand::new(adk_studio_core::TargetCommandKind::Shutdown),
    ] {
        stdin
            .write_all(format!("{}\n", serde_json::to_string(&command).unwrap()).as_bytes())
            .await
            .unwrap();
        stdin.flush().await.unwrap();
        let line = stdout.next_line().await.unwrap().unwrap();
        let event: adk_studio_core::TargetEvent = serde_json::from_str(&line).unwrap();
        event.validate().unwrap();
    }
    assert!(child.wait().await.unwrap().success());
}

#[tokio::test]
#[ignore = "invokes Cargo for each live-provider constructor; run with --ignored"]
async fn generated_target_compiles_for_each_supported_model_provider() {
    for (provider, model) in [
        ("openai", "gpt-5-mini"),
        ("gemini", "gemini-2.5-flash"),
        ("anthropic", "claude-sonnet-4-6"),
    ] {
        let workspace_id = Uuid::now_v7();
        let workspace = WorkspaceScope::new(workspace_id);
        let (snapshot, entrypoint_id) =
            snapshot_for_provider(workspace_id, 60_000, provider, model);
        assert!(matches!(
            snapshot.content.entrypoints[&entrypoint_id].capabilities[&format!("model.{provider}")],
            adk_studio_core::CapabilityResolution::Supported
        ));
        let host = LocalRunManager::default();
        let run = host
            .start_deterministic(workspace, "provider-fixture", &snapshot, entrypoint_id)
            .await
            .unwrap();
        let completed = host.input(workspace, run.id, "hello".into()).await.unwrap();
        assert_eq!(completed.status, LocalRunStatus::Completed, "{provider}");
        host.stop(workspace, run.id).await.unwrap();
    }
}

#[tokio::test]
#[ignore = "invokes Cargo and the published GraphAgent; run with --ignored"]
async fn canonical_workflow_executes_through_the_generated_protocol() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = workflow_snapshot(workspace_id);
    assert!(matches!(
        snapshot.content.entrypoints[&entrypoint_id].capabilities["workflow.declarative"],
        adk_studio_core::CapabilityResolution::Supported
    ));
    assert!(matches!(
        snapshot.content.entrypoints[&entrypoint_id].capabilities["workflow.action.set"],
        adk_studio_core::CapabilityResolution::Supported
    ));
    let host = LocalRunManager::default();
    let run = host
        .start_deterministic(workspace, "workflow-fixture", &snapshot, entrypoint_id)
        .await
        .unwrap();
    let completed = host
        .input(workspace, run.id, "run the workflow".into())
        .await
        .unwrap();
    assert_eq!(completed.status, LocalRunStatus::Completed);
    let events = host.events(workspace, run.id, 0).await.unwrap();
    assert!(events.iter().any(|event| matches!(
        &event.event,
        adk_studio_core::TargetEventKind::OutputChunk { text } if !text.is_empty()
    )));
    assert!(events.iter().any(|event| matches!(
        &event.event,
        adk_studio_core::TargetEventKind::Trace { value }
            if value.get("type").and_then(serde_json::Value::as_str) == Some("node_start")
    )));
    assert!(events.iter().any(|event| matches!(
        &event.event,
        adk_studio_core::TargetEventKind::Trace { value }
            if value.get("type").and_then(serde_json::Value::as_str) == Some("node_end")
                && value.get("duration_ms").and_then(serde_json::Value::as_u64).is_some()
    )));
    host.stop(workspace, run.id).await.unwrap();
}

/// A workflow written the way the canvas writes it: triage, a router on what
/// triage said, and two desks. The router sends `billing_route` to billing
/// and everything else to support.
fn routed_workflow_snapshot(
    workspace_id: Uuid,
    provider: &str,
    model: &str,
    billing_route: &str,
) -> (StoredExecutionSnapshot, Uuid) {
    use adk_studio_core::{
        AuthoringWorkflowEdge, AuthoringWorkflowNode, AuthoringWorkflowNodeKind,
        AuthoringWorkflowRoute, AuthoringWorkflowRouter,
    };
    let agent = |name: &str, instruction: &str| -> AuthoringAgent {
        AuthoringLlmAgent {
            id: Uuid::now_v7(),
            name: name.into(),
            description: String::new(),
            provider: provider.into(),
            model: model.into(),
            instruction: instruction.into(),
            temperature: None,
            max_output_tokens: Some(64),
            x: 0.0,
            y: 0.0,
        }
        .into()
    };
    let agents = vec![
        agent(
            "Triage",
            "Classify the request. Reply with exactly one lowercase word and nothing else: billing if it is about money, charges or invoices, otherwise support.",
        ),
        agent("Billing", "Say in one short sentence that billing has the request."),
        agent("Support", "Say in one short sentence that support has the request."),
    ];
    let step = |key: &str, kind, agent_id: Option<Uuid>| AuthoringWorkflowNode {
        id: Uuid::now_v7(),
        key: key.into(),
        name: key.into(),
        kind,
        agent_id,
        values: Default::default(),
        fan_in: None,
        x: 0.0,
        y: 0.0,
    };
    let triage = step("triage", AuthoringWorkflowNodeKind::Agent, Some(agents[0].id));
    let route = step("route", AuthoringWorkflowNodeKind::Passthrough, None);
    let billing = step("billing", AuthoringWorkflowNodeKind::Agent, Some(agents[1].id));
    let support = step("support", AuthoringWorkflowNodeKind::Agent, Some(agents[2].id));
    let edges = vec![
        AuthoringWorkflowEdge::Entry {
            targets: vec![triage.id],
        },
        AuthoringWorkflowEdge::Direct {
            source: triage.id,
            target: Some(route.id),
        },
        AuthoringWorkflowEdge::Conditional {
            source: route.id,
            router: AuthoringWorkflowRouter::StateField {
                field: "triage".into(),
            },
            routes: vec![
                AuthoringWorkflowRoute {
                    label: billing_route.into(),
                    target: Some(billing.id),
                },
                AuthoringWorkflowRoute {
                    label: "default".into(),
                    target: Some(support.id),
                },
            ],
        },
        AuthoringWorkflowEdge::Direct {
            source: billing.id,
            target: None,
        },
        AuthoringWorkflowEdge::Direct {
            source: support.id,
            target: None,
        },
    ];
    workflow_snapshot_of(
        workspace_id,
        agents,
        adk_studio_core::AuthoringWorkflow {
            id: Uuid::now_v7(),
            name: "Support triage".into(),
            description: "Send a request to the desk that handles it.".into(),
            nodes: vec![triage, route, billing, support],
            edges,
            channels: vec!["triage".into()],
        },
    )
}

/// One workflow, run by one entrypoint, as the canvas saves it. It must have
/// no workflow findings, so what runs is what the editor would let through.
fn workflow_snapshot_of(
    workspace_id: Uuid,
    agents: Vec<AuthoringAgent>,
    workflow: adk_studio_core::AuthoringWorkflow,
) -> (StoredExecutionSnapshot, Uuid) {
    let project_id = Uuid::now_v7();
    let entrypoint_id = Uuid::now_v7();
    let authoring = CanonicalAuthoringProject {
        schema_version: "1.0".into(),
        project_id,
        name: "Workflow fixture".into(),
        description: String::new(),
        agents,
        entrypoints: vec![AuthoringManualEntrypoint {
            id: entrypoint_id,
            activation_id: Uuid::now_v7(),
            key: "run".into(),
            name: "Run".into(),
            mode: AuthoringManualMode::SingleTurn,
            agent_id: None,
            workflow_id: Some(workflow.id),
            team_id: None,
            starters: None,
        }],
        toolsets: vec![],
        tests: None,
        workflows: vec![workflow],
        teams: Vec::new(),
    };
    let mut bundle = CanonicalAuthoringProject::blank(project_id, "Workflow fixture");
    authoring.apply_to(&mut bundle).unwrap();
    let findings = adk_studio::findings::check_bundle(&bundle);
    assert!(
        findings.iter().all(|finding| !finding.code.starts_with("workflow.")),
        "{findings:#?}"
    );
    let content = resolve_execution_snapshot(
        &bundle.project,
        1,
        SnapshotOptions {
            target: SnapshotTarget::Native,
            entrypoint_ids: BTreeSet::from([entrypoint_id]),
        },
    )
    .unwrap();
    (
        StoredExecutionSnapshot {
            id: Uuid::now_v7(),
            workspace_id,
            project_id,
            project_revision: 1,
            target: SnapshotTarget::Native,
            options: content.options.clone(),
            snapshot_checksum: content.snapshot_checksum.clone(),
            source_checksum: content.source_checksum.clone(),
            dependency_lock_checksum: content.dependency_lock.checksum.clone(),
            artifact_id: Uuid::now_v7(),
            retention: SnapshotRetention::Ephemeral,
            expires_at: None,
            promoted: false,
            active_session_count: 0,
            idempotency_key: None,
            created_by: Uuid::now_v7(),
            created_at: "2026-11-21T00:00:00Z".into(),
            content,
        },
        entrypoint_id,
    )
}

/// A scripted agent and a workflow step that runs it.
fn scripted_step(
    name: &str,
    key: &str,
) -> (AuthoringAgent, adk_studio_core::AuthoringWorkflowNode) {
    let agent: AuthoringAgent = AuthoringLlmAgent {
        id: Uuid::now_v7(),
        name: name.into(),
        description: String::new(),
        provider: "gemini".into(),
        model: "gemini-2.5-flash".into(),
        instruction: format!("You are {name}."),
        temperature: None,
        max_output_tokens: Some(64),
        x: 0.0,
        y: 0.0,
    }
    .into();
    let step = plain_step(key, adk_studio_core::AuthoringWorkflowNodeKind::Agent, Some(agent.id));
    (agent, step)
}

fn plain_step(
    key: &str,
    kind: adk_studio_core::AuthoringWorkflowNodeKind,
    agent_id: Option<Uuid>,
) -> adk_studio_core::AuthoringWorkflowNode {
    adk_studio_core::AuthoringWorkflowNode {
        id: Uuid::now_v7(),
        key: key.into(),
        name: key.into(),
        kind,
        agent_id,
        values: Default::default(),
        fan_in: None,
        x: 0.0,
        y: 0.0,
    }
}

/// The final text a run sent, each time it was sent.
fn replies(events: &[adk_studio_core::TargetEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match &event.event {
            adk_studio_core::TargetEventKind::OutputChunk { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
#[ignore = "invokes Cargo and runs a generated GraphAgent with a fan-out and a merge"]
async fn authored_workflow_merges_two_branches() {
    use adk_studio_core::{AuthoringFanIn, AuthoringWorkflowEdge as Edge, AuthoringWorkflowNodeKind};
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (triage_agent, triage) = scripted_step("Triage", "triage");
    let (billing_agent, billing) = scripted_step("Billing", "billing");
    let (support_agent, support) = scripted_step("Support", "support");
    let mut join = plain_step("join", AuthoringWorkflowNodeKind::Merge, None);
    join.values.insert("strategy".into(), serde_json::json!("all"));
    join.fan_in = Some(AuthoringFanIn::Collect);
    let edges = vec![
        Edge::Entry { targets: vec![triage.id] },
        Edge::Direct { source: triage.id, target: Some(billing.id) },
        Edge::Direct { source: triage.id, target: Some(support.id) },
        Edge::Direct { source: billing.id, target: Some(join.id) },
        Edge::Direct { source: support.id, target: Some(join.id) },
        Edge::Direct { source: join.id, target: None },
    ];
    let (snapshot, entrypoint_id) = workflow_snapshot_of(
        workspace_id,
        vec![triage_agent, billing_agent, support_agent],
        adk_studio_core::AuthoringWorkflow {
            id: Uuid::now_v7(),
            name: "Both desks".into(),
            description: String::new(),
            nodes: vec![triage, billing, support, join],
            edges,
            channels: vec![],
        },
    );
    let host = LocalRunManager::default();
    let run = host
        .start_deterministic(workspace, "merge-fixture", &snapshot, entrypoint_id)
        .await
        .unwrap();
    let completed = host.input(workspace, run.id, "Both, please".into()).await.unwrap();
    let events = host.events(workspace, run.id, 0).await.unwrap();
    assert_eq!(
        completed.status,
        LocalRunStatus::Completed,
        "{:?}",
        events.iter().map(|event| &event.event).collect::<Vec<_>>()
    );
    let steps = started_steps(&events);
    for step in ["triage", "billing", "support"] {
        assert!(steps.iter().any(|started| started == step), "{steps:?}");
    }
    host.stop(workspace, run.id).await.unwrap();
}

#[tokio::test]
#[ignore = "invokes Cargo and runs a generated GraphAgent with a round-count router"]
async fn authored_workflow_exits_a_loop_after_its_round_count() {
    use adk_studio_core::{
        AuthoringFanIn, AuthoringWorkflowEdge as Edge, AuthoringWorkflowNodeKind,
        AuthoringWorkflowRoute as Route, AuthoringWorkflowRouter,
    };
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (draft_agent, mut draft) = scripted_step("Draft", "draft");
    let rounds = plain_step("rounds", AuthoringWorkflowNodeKind::Passthrough, None);
    draft.fan_in = Some(AuthoringFanIn::Collect);
    let edges = vec![
        Edge::Entry { targets: vec![draft.id] },
        Edge::Direct { source: draft.id, target: Some(rounds.id) },
        Edge::Conditional {
            source: rounds.id,
            router: AuthoringWorkflowRouter::MaximumIterations { maximum: 3 },
            routes: vec![
                Route { label: "continue".into(), target: Some(draft.id) },
                Route { label: "done".into(), target: None },
            ],
        },
    ];
    let (snapshot, entrypoint_id) = workflow_snapshot_of(
        workspace_id,
        vec![draft_agent],
        adk_studio_core::AuthoringWorkflow {
            id: Uuid::now_v7(),
            name: "Three drafts".into(),
            description: String::new(),
            nodes: vec![draft, rounds],
            edges,
            channels: vec!["iteration".into()],
        },
    );
    let host = LocalRunManager::default();
    let run = host
        .start_deterministic(workspace, "rounds-fixture", &snapshot, entrypoint_id)
        .await
        .unwrap();
    let completed = host.input(workspace, run.id, "Draft it".into()).await.unwrap();
    let events = host.events(workspace, run.id, 0).await.unwrap();
    assert_eq!(
        completed.status,
        LocalRunStatus::Completed,
        "{:?}",
        events.iter().map(|event| &event.event).collect::<Vec<_>>()
    );
    // Three rounds, counted by the router, then out by `done`: the draft
    // said its scripted reply three times.
    let said = replies(&events).concat();
    assert_eq!(said.matches("Draft completed").count(), 3, "{said}");
    host.stop(workspace, run.id).await.unwrap();
}

#[tokio::test]
#[ignore = "invokes Cargo and runs a generated GraphAgent with a loop-back route"]
async fn authored_workflow_loops_back_until_its_exit_route() {
    use adk_studio_core::{
        AuthoringFanIn, AuthoringWorkflowEdge as Edge, AuthoringWorkflowNodeKind,
        AuthoringWorkflowRoute as Route, AuthoringWorkflowRouter,
    };
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (draft_agent, mut draft) = scripted_step("Draft", "draft");
    let (review_agent, review) = scripted_step("Review", "review");
    let check = plain_step("check", AuthoringWorkflowNodeKind::Passthrough, None);
    // Reached from the start and again by the loop-back route.
    draft.fan_in = Some(AuthoringFanIn::Collect);
    let edges = vec![
        Edge::Entry { targets: vec![draft.id] },
        Edge::Direct { source: draft.id, target: Some(review.id) },
        Edge::Direct { source: review.id, target: Some(check.id) },
        Edge::Conditional {
            source: check.id,
            router: AuthoringWorkflowRouter::StateField { field: "review".into() },
            // The way out is the default, so a scripted check finishes.
            routes: vec![
                Route { label: "Revise it".into(), target: Some(draft.id) },
                Route { label: "default".into(), target: None },
            ],
        },
    ];
    let (snapshot, entrypoint_id) = workflow_snapshot_of(
        workspace_id,
        vec![draft_agent, review_agent],
        adk_studio_core::AuthoringWorkflow {
            id: Uuid::now_v7(),
            name: "Draft and review".into(),
            description: String::new(),
            nodes: vec![draft, review, check],
            edges,
            channels: vec!["review".into()],
        },
    );
    let host = LocalRunManager::default();

    // The scripted review says "Review completed": no route names it, so the
    // default, the way out.
    let run = host
        .start_deterministic(workspace, "loop-fixture", &snapshot, entrypoint_id)
        .await
        .unwrap();
    let completed = host.input(workspace, run.id, "Write it".into()).await.unwrap();
    assert_eq!(completed.status, LocalRunStatus::Completed);
    let steps = started_steps(&host.events(workspace, run.id, 0).await.unwrap());
    assert_eq!(steps.iter().filter(|step| *step == "draft").count(), 1, "{steps:?}");
    host.stop(workspace, run.id).await.unwrap();

    // A review that asks to revise goes back to the draft, again and again
    // with a scripted model, until the workflow's step limit stops it.
    let run = host
        .start_deterministic_with_options(
            workspace,
            "loop-fixture",
            &snapshot,
            entrypoint_id,
            DeterministicRunOptions {
                scripted_reply: Some("Revise it".into()),
                ..DeterministicRunOptions::default()
            },
        )
        .await
        .unwrap();
    let _ = host.input(workspace, run.id, "Write it".into()).await;
    let events = host.events(workspace, run.id, 0).await.unwrap();
    let steps = started_steps(&events);
    assert!(steps.iter().filter(|step| *step == "draft").count() > 1, "{steps:?}");
    let described = format!("{:?}", events.iter().map(|event| &event.event).collect::<Vec<_>>());
    assert!(described.to_lowercase().contains("recursion limit"), "{described}");
    let _ = host.stop(workspace, run.id).await;
}

/// A supervisor team as the canvas saves it: a lead that delegates billing
/// questions and hands support over, run by one entrypoint. It must have no
/// team findings.
fn supervisor_team_snapshot(
    workspace_id: Uuid,
    provider: &str,
    model: &str,
) -> (StoredExecutionSnapshot, Uuid) {
    use adk_studio_core::{
        AuthoringTeam, AuthoringTeamInteraction, AuthoringTeamMember, AuthoringTeamMode,
        AuthoringTeamRelationship,
    };
    let project_id = Uuid::now_v7();
    let entrypoint_id = Uuid::now_v7();
    let agent = |name: &str, instruction: &str| -> AuthoringAgent {
        AuthoringLlmAgent {
            id: Uuid::now_v7(),
            name: name.into(),
            description: format!("{name} desk"),
            provider: provider.into(),
            model: model.into(),
            instruction: instruction.into(),
            temperature: None,
            max_output_tokens: Some(256),
            x: 0.0,
            y: 0.0,
        }
        .into()
    };
    let agents = vec![
        agent(
            "Lead",
            "You run a support desk. For anything about money, charges or invoices, call the billing tool with the request and then tell the person, in one sentence, what billing said. Otherwise answer briefly yourself.",
        ),
        agent("Billing", "You handle billing. Answer in one short sentence that billing will refund a duplicate charge."),
        agent("Support", "You handle support questions. Answer in one short sentence."),
    ];
    let member = |agent: &AuthoringAgent, role: &str| AuthoringTeamMember {
        id: Uuid::now_v7(),
        name: agent.name.clone(),
        agent_id: agent.id,
        role: role.into(),
    };
    let (lead, billing, support) = (
        member(&agents[0], "coordinator"),
        member(&agents[1], "billing"),
        member(&agents[2], "support"),
    );
    let team = AuthoringTeam {
        id: Uuid::now_v7(),
        name: "Support desk".into(),
        description: "Answers billing and support questions.".into(),
        coordinator: lead.id,
        mode: AuthoringTeamMode::Hybrid,
        relationships: vec![
            AuthoringTeamRelationship {
                from: lead.id,
                to: billing.id,
                interaction: AuthoringTeamInteraction::Delegate,
            },
            AuthoringTeamRelationship {
                from: lead.id,
                to: support.id,
                interaction: AuthoringTeamInteraction::Handoff,
            },
        ],
        members: vec![lead, billing, support],
        x: 0.0,
        y: 0.0,
    };
    let authoring = CanonicalAuthoringProject {
        schema_version: "1.0".into(),
        project_id,
        name: "Team fixture".into(),
        description: String::new(),
        agents,
        entrypoints: vec![AuthoringManualEntrypoint {
            id: entrypoint_id,
            activation_id: Uuid::now_v7(),
            key: "desk".into(),
            name: "Desk".into(),
            mode: AuthoringManualMode::SingleTurn,
            agent_id: None,
            workflow_id: None,
            team_id: Some(team.id),
            starters: None,
        }],
        toolsets: vec![],
        tests: None,
        workflows: vec![],
        teams: vec![team],
    };
    let mut bundle = CanonicalAuthoringProject::blank(project_id, "Team fixture");
    authoring.apply_to(&mut bundle).unwrap();
    let findings = adk_studio::findings::check_bundle(&bundle);
    assert!(
        findings.iter().all(|finding| !finding.code.starts_with("team.")),
        "{findings:#?}"
    );
    let content = resolve_execution_snapshot(
        &bundle.project,
        1,
        SnapshotOptions {
            target: SnapshotTarget::Native,
            entrypoint_ids: BTreeSet::from([entrypoint_id]),
        },
    )
    .unwrap();
    (
        StoredExecutionSnapshot {
            id: Uuid::now_v7(),
            workspace_id,
            project_id,
            project_revision: 1,
            target: SnapshotTarget::Native,
            options: content.options.clone(),
            snapshot_checksum: content.snapshot_checksum.clone(),
            source_checksum: content.source_checksum.clone(),
            dependency_lock_checksum: content.dependency_lock.checksum.clone(),
            artifact_id: Uuid::now_v7(),
            retention: SnapshotRetention::Ephemeral,
            expires_at: None,
            promoted: false,
            active_session_count: 0,
            idempotency_key: None,
            created_by: Uuid::now_v7(),
            created_at: "2026-11-22T00:00:00Z".into(),
            content,
        },
        entrypoint_id,
    )
}

#[tokio::test]
#[ignore = "invokes Cargo and runs a generated ADK-Rust supervisor team"]
async fn authored_supervisor_team_executes_through_the_generated_protocol() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) =
        supervisor_team_snapshot(workspace_id, "gemini", "gemini-2.5-flash");
    for capability in ["team.execution", "team.topology.supervisor"] {
        assert!(
            matches!(
                snapshot.content.entrypoints[&entrypoint_id].capabilities[capability],
                adk_studio_core::CapabilityResolution::Supported
            ),
            "{capability}"
        );
    }
    let host = LocalRunManager::default();

    // The lead answers itself.
    let run = host
        .start_deterministic(workspace, "team-fixture", &snapshot, entrypoint_id)
        .await
        .unwrap();
    let completed = host.input(workspace, run.id, "Hello".into()).await.unwrap();
    let events = host.events(workspace, run.id, 0).await.unwrap();
    assert_eq!(
        completed.status,
        LocalRunStatus::Completed,
        "{:?}",
        events.iter().map(|event| &event.event).collect::<Vec<_>>()
    );
    assert!(replies(&events).concat().contains("Lead completed"));
    host.stop(workspace, run.id).await.unwrap();

    // The lead delegates to billing: the call reaches the member and its
    // answer comes back as the tool's result.
    let run = host
        .start_deterministic_with_options(
            workspace,
            "team-fixture",
            &snapshot,
            entrypoint_id,
            DeterministicRunOptions {
                tool_call: Some(adk_studio::local_run::ScriptedToolCallOption {
                    name: "billing".into(),
                    arguments: serde_json::json!({"request": "I was charged twice"}),
                }),
                ..DeterministicRunOptions::default()
            },
        )
        .await
        .unwrap();
    let _ = host.input(workspace, run.id, "I was charged twice".into()).await;
    let events = host.events(workspace, run.id, 0).await.unwrap();
    let described = format!("{:?}", events.iter().map(|event| &event.event).collect::<Vec<_>>());
    assert!(
        events.iter().any(|event| matches!(
            &event.event,
            adk_studio_core::TargetEventKind::ToolResult { name, .. } if name == "billing"
        )),
        "{described}"
    );
    let _ = host.stop(workspace, run.id).await;
}

#[tokio::test]
#[ignore = "uses ANTHROPIC_API_KEY and runs a supervisor team live: a few short model calls"]
async fn a_live_supervisor_team_delegates_to_its_member() {
    if std::env::var("ANTHROPIC_API_KEY").is_err() {
        eprintln!("skipped: ANTHROPIC_API_KEY is not set");
        return;
    }
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) =
        supervisor_team_snapshot(workspace_id, "anthropic", "claude-haiku-5-5");
    let host = LocalRunManager::default();
    let run = host
        .start(workspace, "team-live", &snapshot, entrypoint_id)
        .await
        .unwrap();
    let completed = host
        .input(workspace, run.id, "I was charged twice for my subscription this month.".into())
        .await
        .unwrap();
    let events = host.events(workspace, run.id, 0).await.unwrap();
    let described = format!("{:?}", events.iter().map(|event| &event.event).collect::<Vec<_>>());
    assert_eq!(completed.status, LocalRunStatus::Completed, "{described}");
    assert!(
        events.iter().any(|event| matches!(
            &event.event,
            adk_studio_core::TargetEventKind::ToolCall { name, .. } if name == "billing"
        )),
        "the lead did not delegate to billing: {described}"
    );
    eprintln!("said: {}", replies(&events).concat());
    host.stop(workspace, run.id).await.unwrap();
}

fn started_steps(events: &[adk_studio_core::TargetEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match &event.event {
            adk_studio_core::TargetEventKind::Trace { value }
                if value.get("type").and_then(serde_json::Value::as_str) == Some("node_start") =>
            {
                value.get("node").and_then(serde_json::Value::as_str).map(str::to_owned)
            }
            _ => None,
        })
        .collect()
}

#[tokio::test]
#[ignore = "invokes Cargo and runs a generated routed GraphAgent"]
async fn authored_workflow_routes_on_what_a_step_said() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    // The scripted triage reply is "Triage completed", made billing's route.
    let (snapshot, entrypoint_id) =
        routed_workflow_snapshot(workspace_id, "gemini", "gemini-2.5-flash", "Triage completed");
    let host = LocalRunManager::default();

    let run = host
        .start_deterministic(workspace, "routed-fixture", &snapshot, entrypoint_id)
        .await
        .unwrap();
    let completed = host
        .input(workspace, run.id, "I was charged twice".into())
        .await
        .unwrap();
    assert_eq!(completed.status, LocalRunStatus::Completed);
    let events = host.events(workspace, run.id, 0).await.unwrap();
    let steps = started_steps(&events);
    assert!(steps.iter().any(|step| step == "triage"), "{steps:?}");
    assert!(steps.iter().any(|step| step == "billing"), "{steps:?}");
    assert!(!steps.iter().any(|step| step == "support"), "{steps:?}");
    // The last step's reply is the answer, said once: the workflow does not
    // repeat it as its own.
    assert_eq!(steps.last().map(String::as_str), Some("billing"), "{steps:?}");
    let said = replies(&events);
    assert_eq!(said.iter().filter(|text| text.contains("Billing completed")).count(), 1, "{said:?}");
    host.stop(workspace, run.id).await.unwrap();

    // Any other reply takes the default route.
    let run = host
        .start_deterministic_with_options(
            workspace,
            "routed-fixture",
            &snapshot,
            entrypoint_id,
            DeterministicRunOptions {
                scripted_reply: Some("Something else".into()),
                ..DeterministicRunOptions::default()
            },
        )
        .await
        .unwrap();
    let completed = host
        .input(workspace, run.id, "How do I reset my password?".into())
        .await
        .unwrap();
    assert_eq!(completed.status, LocalRunStatus::Completed);
    let steps = started_steps(&host.events(workspace, run.id, 0).await.unwrap());
    assert!(steps.iter().any(|step| step == "support"), "{steps:?}");
    assert!(!steps.iter().any(|step| step == "billing"), "{steps:?}");
    host.stop(workspace, run.id).await.unwrap();
}

#[tokio::test]
#[ignore = "uses ANTHROPIC_API_KEY and runs a routed workflow live: three short model calls"]
async fn a_live_workflow_routes_on_what_triage_said() {
    if std::env::var("ANTHROPIC_API_KEY").is_err() {
        eprintln!("skipped: ANTHROPIC_API_KEY is not set");
        return;
    }
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) =
        routed_workflow_snapshot(workspace_id, "anthropic", "claude-haiku-5-5", "billing");
    let host = LocalRunManager::default();
    let run = host
        .start(workspace, "routed-live", &snapshot, entrypoint_id)
        .await
        .unwrap();
    let completed = host
        .input(workspace, run.id, "I was charged twice for my subscription this month.".into())
        .await
        .unwrap();
    let events = host.events(workspace, run.id, 0).await.unwrap();
    assert_eq!(
        completed.status,
        LocalRunStatus::Completed,
        "{:?}",
        events.iter().map(|event| &event.event).collect::<Vec<_>>()
    );
    let steps = started_steps(&events);
    eprintln!("steps: {steps:?}");
    assert!(steps.iter().any(|step| step == "triage"), "{steps:?}");
    assert!(steps.iter().any(|step| step == "billing"), "{steps:?}");
    assert!(!steps.iter().any(|step| step == "support"), "{steps:?}");
    host.stop(workspace, run.id).await.unwrap();
}

#[tokio::test]
#[ignore = "invokes Cargo and the published GraphAgent interrupt/checkpoint path"]
async fn canonical_workflow_interrupt_response_resumes_the_same_run() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = workflow_snapshot_with_interrupt(workspace_id, true);
    let host = LocalRunManager::default();
    let run = host
        .start_deterministic(workspace, "interrupt-fixture", &snapshot, entrypoint_id)
        .await
        .unwrap();

    let interrupted = host
        .input(workspace, run.id, "run the workflow".into())
        .await
        .unwrap();
    assert_eq!(interrupted.status, LocalRunStatus::Ready);
    let events = host.events(workspace, run.id, 0).await.unwrap();
    let interrupt_id = events
        .iter()
        .find_map(|event| match &event.event {
            adk_studio_core::TargetEventKind::Interrupt { interrupt_id, .. } => Some(*interrupt_id),
            _ => None,
        })
        .expect("generated graph emitted its structured interrupt");
    // The runs list says this one is waiting for a person.
    assert!(host.list(workspace).await[0].pending_interrupt);

    host.interrupt_response(
        workspace,
        run.id,
        interrupt_id,
        serde_json::json!({"text": "approved"}),
    )
    .await
    .unwrap();
    host.resume(workspace, run.id, None).await.unwrap();

    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if host
                .events(workspace, run.id, 0)
                .await
                .unwrap()
                .iter()
                .any(|event| matches!(&event.event, adk_studio_core::TargetEventKind::Completed))
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("resumed graph completed");

    let events = host.events(workspace, run.id, 0).await.unwrap();
    assert!(events.iter().any(|event| matches!(
        &event.event,
        adk_studio_core::TargetEventKind::Resumed { .. }
    )));
    assert!(!host.list(workspace).await[0].pending_interrupt);
    host.stop(workspace, run.id).await.unwrap();
}

#[tokio::test]
#[ignore = "invokes Cargo and the published Monty runtime; run with --ignored"]
async fn all_composition_kinds_execute_through_the_generated_protocol() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = composition_snapshot(workspace_id);
    let host = LocalRunManager::default();
    let run = host
        .start_deterministic(workspace, "composition-user", &snapshot, entrypoint_id)
        .await
        .unwrap();
    let completed = host
        .input(workspace, run.id, "exercise the composition".into())
        .await
        .unwrap();
    assert_eq!(completed.status, LocalRunStatus::Completed);
    let events = host.events(workspace, run.id, 0).await.unwrap();
    let authors = events
        .iter()
        .filter_map(|event| match &event.event {
            adk_studio_core::TargetEventKind::Trace { value } => value
                .get("author")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(authors.iter().any(|author| author == "Leaf"));
    assert!(authors.iter().any(|author| author == "Code"));
    assert!(authors.iter().any(|author| author == "Router"));
    let first_leaf = authors.iter().position(|author| author == "Leaf").unwrap();
    let first_code = authors.iter().position(|author| author == "Code").unwrap();
    assert!(
        first_leaf < first_code,
        "sequential members must retain authored order"
    );
    let branches = events
        .iter()
        .filter_map(|event| match &event.event {
            adk_studio_core::TargetEventKind::Trace { value } => value
                .get("branch")
                .and_then(serde_json::Value::as_str)
                .filter(|branch| !branch.is_empty())
                .map(str::to_owned),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    assert!(
        branches.len() >= 2,
        "parallel members must retain distinct runtime branches"
    );
    assert!(
        events.len() < 100,
        "the authored loop bound must terminate the run"
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event.event, adk_studio_core::TargetEventKind::Completed))
    );
    host.stop(workspace, run.id).await.unwrap();
}

#[tokio::test]
#[ignore = "invokes Cargo; run with --ignored"]
async fn generated_target_cancels_an_in_flight_adk_turn() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot(workspace_id);
    let host = Arc::new(LocalRunManager::default());
    let run = host
        .start_deterministic_with_options(
            workspace,
            "cancel-user",
            &snapshot,
            entrypoint_id,
            DeterministicRunOptions {
                model_delay_ms: 500,
                fail_model: false,
                scripted_reply: None,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let run_id = run.id;
    let input_host = host.clone();
    let input =
        tokio::spawn(async move { input_host.input(workspace, run_id, "wait".into()).await });
    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    let cancelled = host
        .cancel(workspace, run_id, Some("fixture cancellation".into()))
        .await
        .unwrap();
    assert_eq!(cancelled.status, LocalRunStatus::Cancelled);
    assert_eq!(
        input.await.unwrap().unwrap().status,
        LocalRunStatus::Cancelled
    );
    let events = host.events(workspace, run_id, 0).await.unwrap();
    assert!(events.iter().any(|event| matches!(
        event.event,
        adk_studio_core::TargetEventKind::Cancelled { .. }
    )));
    assert!(
        !events
            .iter()
            .any(|event| matches!(event.event, adk_studio_core::TargetEventKind::Completed))
    );
    host.stop(workspace, run_id).await.unwrap();
}

#[tokio::test]
#[ignore = "invokes Cargo; run with --ignored"]
async fn generated_target_enforces_the_authored_turn_timeout() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot_with_timeout(workspace_id, 50);
    let host = LocalRunManager::default();
    let run = host
        .start_deterministic_with_options(
            workspace,
            "timeout-user",
            &snapshot,
            entrypoint_id,
            DeterministicRunOptions {
                model_delay_ms: 500,
                fail_model: false,
                scripted_reply: None,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let error = host
        .input(workspace, run.id, "time out".into())
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        adk_studio::local_run::LocalRunError::ProtocolTimeout("turn completion")
    ));
    assert_eq!(
        host.record(workspace, run.id).await.unwrap().status,
        LocalRunStatus::Failed
    );
    let events = host.events(workspace, run.id, 0).await.unwrap();
    assert!(events.iter().any(|event| matches!(
        event.event,
        adk_studio_core::TargetEventKind::Cancelled { .. }
    )));
    host.stop(workspace, run.id).await.unwrap();
}

#[tokio::test]
#[ignore = "invokes Cargo; run with --ignored"]
async fn generated_target_reports_a_stable_provider_failure_event() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot(workspace_id);
    let host = LocalRunManager::default();
    let run = host
        .start_deterministic_with_options(
            workspace,
            "failure-user",
            &snapshot,
            entrypoint_id,
            DeterministicRunOptions {
                model_delay_ms: 0,
                fail_model: true,
                scripted_reply: None,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let failed = host.input(workspace, run.id, "fail".into()).await.unwrap();
    assert_eq!(failed.status, LocalRunStatus::Failed);
    let events = host.events(workspace, run.id, 0).await.unwrap();
    assert!(events.iter().any(|event| matches!(
        &event.event,
        adk_studio_core::TargetEventKind::Failure { code, .. } if code == "target_turn_failed"
    )));
    host.stop(workspace, run.id).await.unwrap();
}

#[tokio::test]
#[ignore = "uses ANTHROPIC_API_KEY and performs one live turn"]
async fn exact_snapshot_native_target_completes_one_anthropic_turn() {
    if std::env::var("ANTHROPIC_API_KEY").is_err() {
        eprintln!("skipped: ANTHROPIC_API_KEY is not set");
        return;
    }
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) =
        snapshot_for_provider(workspace_id, 60_000, "anthropic", "claude-opus-5-5");
    let host = LocalRunManager::default();
    let run = host
        .start(workspace, "anthropic-probe", &snapshot, entrypoint_id)
        .await
        .unwrap();
    let completed = host
        .input(workspace, run.id, "Reply with ok".into())
        .await
        .unwrap();
    let events = host.events(workspace, run.id, 0).await.unwrap();
    assert_eq!(
        completed.status,
        LocalRunStatus::Completed,
        "the live turn did not complete: {:?}",
        events.iter().map(|event| &event.event).collect::<Vec<_>>()
    );
    assert!(events.iter().any(|event| matches!(
        &event.event,
        adk_studio_core::TargetEventKind::OutputChunk { text } if !text.trim().is_empty()
    )));
    host.stop(workspace, run.id).await.unwrap();
}

#[tokio::test]
#[ignore = "uses OPENAI_API_KEY and performs one live turn"]
async fn exact_snapshot_native_target_completes_one_openai_turn() {
    if std::env::var("OPENAI_API_KEY").is_err() {
        eprintln!("skipped: OPENAI_API_KEY is not set");
        return;
    }
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot(workspace_id);
    let host = LocalRunManager::default();
    let run = host
        .start(workspace, "openai-probe", &snapshot, entrypoint_id)
        .await
        .unwrap();
    let completed = host
        .input(workspace, run.id, "Reply with ok".into())
        .await
        .unwrap();
    let events = host.events(workspace, run.id, 0).await.unwrap();
    // The events say why a live turn failed; the status alone does not.
    assert_eq!(
        completed.status,
        LocalRunStatus::Completed,
        "the live turn did not complete: {:?}",
        events.iter().map(|event| &event.event).collect::<Vec<_>>()
    );
    assert!(events.iter().any(|event| matches!(
        &event.event,
        adk_studio_core::TargetEventKind::OutputChunk { text } if !text.trim().is_empty()
    )));
    host.stop(workspace, run.id).await.unwrap();
}

/// The built-in toolset of drawing tools (forms and cards).
fn drawing_toolset() -> AuthoringToolset {
    AuthoringToolset {
        id: Uuid::now_v7(),
        key: "draw".into(),
        name: "Draws forms and cards".into(),
        command: String::new(),
        arguments: vec![],
        credentials: vec![],
        url: None,
        headers: vec![],
        builtin: Some(adk_studio_core::GENUI_FORMS_ADAPTER.into()),
    }
}

fn web_search_toolset() -> AuthoringToolset {
    AuthoringToolset {
        id: Uuid::now_v7(),
        key: "web_search".into(),
        name: "Web search".into(),
        command: String::new(),
        arguments: vec![],
        credentials: vec![],
        url: None,
        headers: vec![],
        builtin: Some(adk_studio_core::WEB_SEARCH_ADAPTER.into()),
    }
}

fn charts_toolset() -> AuthoringToolset {
    AuthoringToolset {
        id: Uuid::now_v7(),
        key: "charts".into(),
        name: "Draws charts and metrics".into(),
        command: String::new(),
        arguments: vec![],
        credentials: vec![],
        url: None,
        headers: vec![],
        builtin: Some(adk_studio_core::INSIGHT_ADAPTER.into()),
    }
}

#[tokio::test]
#[ignore = "invokes Cargo; run with --ignored"]
async fn generated_target_draws_a_chart() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot_with_toolsets(
        workspace_id,
        120_000,
        "anthropic",
        "claude-opus-5-5",
        vec![charts_toolset()],
    );
    let host = LocalRunManager::default();
    let run = host
        .start_deterministic_with_options(
            workspace,
            "chart-user",
            &snapshot,
            entrypoint_id,
            DeterministicRunOptions {
                tool_call: Some(adk_studio::local_run::ScriptedToolCallOption {
                    name: "render_screen".into(),
                    arguments: serde_json::json!({
                        "surfaceId": "sales",
                        "title": "Sales by region",
                        "components": [
                            { "id": "root", "component": "Column", "children": ["total", "chart"] },
                            { "id": "total", "component": "Metric", "label": "Revenue", "value": { "@path": "/total" }, "format": "currency", "currency": "USD" },
                            { "id": "chart", "component": "Chart", "kind": "bar", "title": "Orders",
                              "data": { "@path": "/rows" }, "x": { "key": "region" }, "series": [{ "key": "orders", "label": "Orders" }] }
                        ],
                        "dataModel": {
                            "total": 48250,
                            "rows": [{ "region": "North", "orders": 120 }, { "region": "South", "orders": 90 }]
                        }
                    }),
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    host.input(workspace, run.id, "Show me sales by region".into()).await.unwrap();
    let events = host.events(workspace, run.id, 0).await.unwrap();
    let drawings = adk_studio::drawn::drawings_in(&events);
    assert_eq!(drawings.len(), 1, "the chart was drawn: {:?}", events.iter().map(|event| &event.event).collect::<Vec<_>>());
    let kinds: Vec<&str> = drawings[0].components.iter().filter_map(|component| component["component"].as_str()).collect();
    assert!(kinds.contains(&"Chart") && kinds.contains(&"Metric"), "{kinds:?}");
    host.stop(workspace, run.id).await.unwrap();
}

#[tokio::test]
#[ignore = "invokes Cargo; run with --ignored"]
async fn generated_target_with_web_search_builds_and_answers() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot_with_toolsets(
        workspace_id,
        60_000,
        "anthropic",
        "claude-opus-5-5",
        vec![web_search_toolset()],
    );
    let host = LocalRunManager::default();
    let run = host
        .start_deterministic(workspace, "search-user", &snapshot, entrypoint_id)
        .await
        .unwrap();
    let completed = host.input(workspace, run.id, "What changed this week?".into()).await.unwrap();
    let events = host.events(workspace, run.id, 0).await.unwrap();
    assert_eq!(
        completed.status,
        LocalRunStatus::Completed,
        "{:?}",
        events.iter().map(|event| &event.event).collect::<Vec<_>>()
    );
    host.stop(workspace, run.id).await.unwrap();
}

#[tokio::test]
#[ignore = "uses ANTHROPIC_API_KEY and performs one live turn that searches the web"]
async fn a_live_model_searches_the_web() {
    if std::env::var("ANTHROPIC_API_KEY").is_err() {
        eprintln!("skipped: ANTHROPIC_API_KEY is not set");
        return;
    }
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let (snapshot, entrypoint_id) = snapshot_with_output(
        workspace_id,
        120_000,
        "anthropic",
        "claude-opus-5-5",
        vec![web_search_toolset()],
        false,
        Vec::new(),
        2_048,
    );
    let host = LocalRunManager::default();
    let run = host.start(workspace, "search-user", &snapshot, entrypoint_id).await.unwrap();
    let completed = host
        .input(
            workspace,
            run.id,
            "Search the web for the latest stable Rust release and give its version number with a link to your source.".into(),
        )
        .await
        .unwrap();
    let events = host.events(workspace, run.id, 0).await.unwrap();
    let kinds = || events.iter().map(|event| &event.event).collect::<Vec<_>>();
    assert_eq!(completed.status, LocalRunStatus::Completed, "{:?}", kinds());
    let said: String = events
        .iter()
        .filter_map(|event| match &event.event {
            adk_studio_core::TargetEventKind::OutputChunk { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    eprintln!("reply: {said}");
    assert!(said.contains("http"), "the reply cites no source: {said} {:?}", kinds());
    // The provider's search shows as a tool step, with what it found.
    assert!(events.iter().any(|event| matches!(
        &event.event,
        adk_studio_core::TargetEventKind::ToolCall { name, .. } if name == "web_search"
    )), "the search is not reported as a tool call: {:?}", kinds());
    let found = events.iter().find_map(|event| match &event.event {
        adk_studio_core::TargetEventKind::ToolResult { name, result, .. } if name == "web_search" => Some(result.clone()),
        _ => None,
    });
    let found = found.expect("the search's results are reported");
    assert!(found["results"].as_array().is_some_and(|results| !results.is_empty() && results[0]["url"].is_string()), "{found}");
    // Nothing but the search is reported as a step.
    assert!(
        events.iter().all(|event| !matches!(
            &event.event,
            adk_studio_core::TargetEventKind::ToolResult { name, .. } | adk_studio_core::TargetEventKind::ToolCall { name, .. }
                if name != "web_search"
        )),
        "{:?}",
        kinds()
    );
    host.stop(workspace, run.id).await.unwrap();
}

#[tokio::test]
#[ignore = "invokes Cargo; run with --ignored"]
async fn generated_target_draws_a_form_and_the_send_reaches_the_agent() {
    let workspace_id = Uuid::now_v7();
    let workspace = WorkspaceScope::new(workspace_id);
    let dir = std::env::temp_dir().join(format!("adk-studio-genui-{workspace_id}"));
    std::fs::create_dir_all(&dir).unwrap();
    let (snapshot, entrypoint_id) = snapshot_with_tools(
        workspace_id,
        30_000,
        "openai",
        "gpt-5-mini",
        vec![studio_as_a_tool_server(&dir), drawing_toolset()],
        false,
    );
    let host = std::sync::Arc::new(LocalRunManager::default());
    // The scripted model draws a form on its first call, then answers in text.
    let run = host
        .start_deterministic_with_options(
            workspace,
            "form-user",
            &snapshot,
            entrypoint_id,
            DeterministicRunOptions {
                tool_call: Some(adk_studio::local_run::ScriptedToolCallOption {
                    name: "render_form".into(),
                    arguments: serde_json::json!({
                        "surfaceId": "refund",
                        "title": "Refund request",
                        "fields": [
                            { "name": "amount", "label": "Amount", "type": "number", "required": true },
                            { "name": "copy", "label": "Send me a copy", "type": "checkbox" }
                        ],
                        "actions": [
                            { "id": "send", "label": "List my projects", "tool": "studio_workspace", "args": {} }
                        ]
                    }),
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    host.input(workspace, run.id, "I want a refund".into()).await.unwrap();
    let events = host.events(workspace, run.id, 0).await.unwrap();
    let drawings = adk_studio::drawn::drawings_in(&events);
    assert_eq!(drawings.len(), 1, "the form was drawn: {:?}", events.iter().map(|event| &event.event).collect::<Vec<_>>());
    let drawing = &drawings[0];
    assert_eq!(drawing.surface_id, "refund");
    assert_eq!(drawing.title.as_deref(), Some("Refund request"));
    assert_eq!(drawing.actions[0]["tool"], "studio_workspace");
    assert!(drawing.components.iter().any(|component| component["component"] == "TextField"));

    // A value that does not fit is refused and starts no turn.
    let bad = adk_studio::drawn::FormSend {
        surface_id: "refund".into(),
        values: serde_json::json!({ "amount": "forty" }).as_object().unwrap().clone(),
        ..Default::default()
    };
    match adk_studio::drawn::send_form(&host, workspace, run.id, &bad).await {
        Err(adk_studio::drawn::FormError::Invalid(message)) => assert_eq!(message, "Amount: expects a number"),
        other => panic!("expected a refusal, got {:?}", other.map(|(sent, _)| sent)),
    }

    let good = adk_studio::drawn::FormSend {
        surface_id: "refund".into(),
        version: Some(drawing.version),
        values: serde_json::json!({ "amount": "40", "copy": true }).as_object().unwrap().clone(),
        ..Default::default()
    };
    // The press is the request, never the approval: the call is held for the
    // person, through the same decision as any held call.
    let sending = {
        let host = host.clone();
        let good = good.clone();
        tokio::spawn(async move { adk_studio::drawn::send_form(&host, workspace, run.id, &good).await })
    };
    let mut held = Vec::new();
    for _ in 0..600 {
        held = host.held_tool_calls(workspace, run.id).await.unwrap();
        if !held.is_empty() || sending.is_finished() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(held.len(), 1, "the form's call was held for the person");
    assert_eq!(held[0].name, "studio_workspace");
    host.decide_tool_call(workspace, run.id, held[0].call_id.clone(), true, None)
        .await
        .unwrap();
    let (sent, record) = sending.await.unwrap().unwrap();
    assert_eq!(sent.tool, "studio_workspace");
    assert_eq!(record.status, LocalRunStatus::Completed);
    let after = host.events(workspace, run.id, 0).await.unwrap();
    let results = after
        .iter()
        .filter(|event| event.sequence > events.last().unwrap().sequence)
        .filter_map(|event| match &event.event {
            adk_studio_core::TargetEventKind::ToolResult { name, result, .. } if name == "studio_workspace" => {
                Some(result.to_string())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    // Held first, then run once on the person's decision.
    assert_eq!(results.len(), 2, "{results:?}");
    assert!(results[0].contains("confirmation_pending"), "{}", results[0]);
    assert!(results[1].contains("projects"), "{}", results[1]);
    // The framework's word on the hold is shown as the held call, not as
    // something the agent said.
    assert!(!after.iter().any(|event| matches!(
        &event.event,
        adk_studio_core::TargetEventKind::OutputChunk { text } if text.contains("approve/deny")
    )));
    // The transcript shows what was sent, not an empty message.
    let inputs = host.inputs(workspace, run.id).await.unwrap();
    assert_eq!(inputs.last().unwrap().text, "List my projects · Refund request — Amount: 40 · Send me a copy: yes");
    // The same version cannot be sent twice.
    assert!(matches!(
        adk_studio::drawn::send_form(&host, workspace, run.id, &good).await,
        Err(adk_studio::drawn::FormError::Invalid(_))
    ));
    host.stop(workspace, run.id).await.unwrap();
    let _ = std::fs::remove_dir_all(dir);
}
