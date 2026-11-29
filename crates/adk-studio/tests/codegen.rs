//! Codegen. Structure is asserted here; whether the output *compiles* is
//! checked by `tests/compile.rs`, because string assertions have previously
//! passed against a program that did not build. Design §11.

use adk_studio::codegen::{CodegenError, generate};
use adk_studio::schema::*;

fn agent(id: &str, tools: Vec<ToolRef>) -> NodeSchema {
    NodeSchema {
        id: id.into(),
        label: id.into(),
        kind: NodeKind::Agent {
            model: "gemini-2.5-flash".into(),
            instruction: "Classify the input.".into(),
            tools,
        },
        ports: Vec::new(),
        config: Default::default(),
        position: (0.0, 0.0),
    }
}

/// A project with exactly one agent. A new project already has one, so this
/// renames the default rather than adding a second — otherwise every managed
/// mapping fails on a surplus agent.
fn solo(name: &str) -> ProjectSchema {
    let mut p = ProjectSchema::new(name);
    let wf = p.workflows.get_mut("main").unwrap();
    let node = wf
        .nodes
        .iter_mut()
        .find(|n| matches!(n.kind, NodeKind::Agent { .. }))
        .unwrap();
    node.id = "intake".into();
    node.label = "intake".into();
    node.kind = NodeKind::Agent {
        model: "gemini-2.5-flash".into(),
        instruction: "Classify the input.".into(),
        tools: vec![],
    };
    // The default wires entry → agent → end by id, so those follow the rename.
    for e in &mut wf.edges {
        if e.from == "agent" {
            e.from = "intake".into()
        }
        if e.to == "agent" {
            e.to = "intake".into()
        }
    }
    p
}

#[test]
fn a_team_of_one_emits_no_wrapper() {
    // The property that makes opening on the team plane safe: the team level
    // costs nothing until it is used.
    let g = generate(&solo("solo")).expect("generates");
    let main = g.get("src/main.rs").expect("main.rs");

    assert!(
        main.contains(r#"let root = Arc::new(GraphAgent::from_graph("main", build_main()?)) as Arc<dyn Agent>;"#),
        "{main}"
    );
    assert!(
        !main.contains("AgentTool"),
        "no delegation wrapper for a team of one"
    );
    assert!(!main.contains("ParallelAgent"), "no swarm wrapper either");
}

#[test]
fn every_workflow_becomes_a_graph_agent() {
    let mut p = solo("multi");
    p.workflows
        .insert("research".into(), WorkflowSchema::with_entry("research"));
    p.workflows
        .get_mut("research")
        .unwrap()
        .nodes
        .push(agent("summarise", vec![]));
    p.team.members.push(TeamMember {
        id: "m1".into(),
        label: "Research".into(),
        workflow: "research".into(),
        position: (0.0, 0.0),
    });
    p.team = p.team.clone().with_coordinator("gemini-2.5-flash");
    p.team.edges.push(TeamEdge {
        from: "coordinator".into(),
        to: "m1".into(),
        mode: Reach::Delegate,
    });

    let main = generate(&p)
        .expect("generates")
        .get("src/main.rs")
        .unwrap()
        .to_string();
    // v2 could emit one GraphAgent; the point of v3 is that it emits many.
    assert!(main.contains("fn build_main()"), "{main}");
    assert!(main.contains("fn build_research()"), "{main}");
    // Regression: the coordinator used to replace the entry member, so
    // build_main() was emitted and never called — that workflow's work was
    // silently dropped.
    assert!(
        main.contains("build_research()?"),
        "the delegate is reached: {main}"
    );
    assert!(
        main.contains("fn build_main()"),
        "the entry workflow is still emitted: {main}"
    );
}

#[test]
fn delegate_emits_agent_tool_and_handoff_emits_a_sub_agent() {
    let mut p = solo("modes");
    for (key, id) in [("research", "m1"), ("outreach", "m2")] {
        p.workflows
            .insert(key.into(), WorkflowSchema::with_entry(key));
        p.workflows
            .get_mut(key)
            .unwrap()
            .nodes
            .push(agent("worker", vec![]));
        p.team.members.push(TeamMember {
            id: id.into(),
            label: key.into(),
            workflow: key.into(),
            position: (0.0, 0.0),
        });
    }
    p.team = p.team.clone().with_coordinator("gemini-2.5-flash");
    p.team.edges.push(TeamEdge {
        from: "coordinator".into(),
        to: "m1".into(),
        mode: Reach::Delegate,
    });
    p.team.edges.push(TeamEdge {
        from: "coordinator".into(),
        to: "m2".into(),
        mode: Reach::Handoff,
    });

    let main = generate(&p)
        .expect("generates")
        .get("src/main.rs")
        .unwrap()
        .to_string();
    assert!(
        main.contains("AgentTool::new(Arc::new(GraphAgent::from_graph(\"research\""),
        "{main}"
    );
    assert!(
        main.contains(".sub_agent(Arc::new(GraphAgent::from_graph(\"outreach\""),
        "{main}"
    );
}

#[test]
fn a_swarm_emits_a_parallel_agent_over_its_members() {
    let mut p = solo("swarm");
    p.workflows
        .insert("a".into(), WorkflowSchema::with_entry("a"));
    p.workflows
        .insert("b".into(), WorkflowSchema::with_entry("b"));
    p.team.members.push(TeamMember {
        id: "ma".into(),
        label: "A".into(),
        workflow: "a".into(),
        position: (0.0, 0.0),
    });
    p.team.members.push(TeamMember {
        id: "mb".into(),
        label: "B".into(),
        workflow: "b".into(),
        position: (0.0, 0.0),
    });
    p.team.swarms.push(Swarm {
        id: "sw".into(),
        label: "Research swarm".into(),
        members: vec!["ma".into(), "mb".into()],
        shared_state: true,
        position: (0.0, 0.0),
    });
    p.team.execution = ToolExecutionStrategy::Parallel;

    let main = generate(&p)
        .expect("generates")
        .get("src/main.rs")
        .unwrap()
        .to_string();
    assert!(main.contains("ParallelAgent::new"), "{main}");
    assert!(main.contains("build_a()?"), "{main}");
    assert!(main.contains("build_b()?"), "{main}");
    // A shared-state swarm must carry the warning into the source, where the
    // person maintaining it will actually see it.
    assert!(main.contains("last write wins"), "{main}");
}

/// The inherited defect this crate exists to fix.
#[test]
fn a_configured_artifact_store_is_actually_emitted() {
    let mut p = ProjectSchema::new("artifacts");
    p.services.artifact = ArtifactBackend::File;
    p.workflows.get_mut("main").unwrap().nodes.push(agent(
        "intake",
        vec![ToolRef {
            key: "art_load".into(),
            name: "Load Artifact".into(),
        }],
    ));

    let main = generate(&p)
        .expect("generates")
        .get("src/main.rs")
        .unwrap()
        .to_string();
    assert!(
        main.contains("FileArtifactService"),
        "the service is constructed: {main}"
    );
    assert!(
        main.contains(".artifact_service(artifacts.clone())"),
        "and handed to the runner — v2 documents this call and never emits it: {main}"
    );
    assert!(
        main.contains("LoadArtifactsTool"),
        "and the tool is attached"
    );
    assert!(
        generate(&p)
            .unwrap()
            .get("Cargo.toml")
            .unwrap()
            .contains("adk-artifact"),
        "with the dependency declared"
    );
}

/// The counterpart: an unconfigured service must stop generation, not produce a
/// program that compiles and then fails on first call.
#[test]
fn an_artifact_tool_without_a_store_refuses_to_generate() {
    let mut p = ProjectSchema::new("unmet");
    p.workflows.get_mut("main").unwrap().nodes.push(agent(
        "intake",
        vec![ToolRef {
            key: "art_load".into(),
            name: "Load Artifact".into(),
        }],
    ));

    match generate(&p) {
        Err(CodegenError::Unresolved(msg)) => {
            assert!(
                msg.contains("artifact store"),
                "says what is missing: {msg}"
            );
            assert!(
                msg.contains("fails on the first call"),
                "and what happens: {msg}"
            );
        }
        Ok(_) => panic!("generated a program that would fail at run time"),
        Err(e) => panic!("unexpected error: {e}"),
    }
}

#[test]
fn a_tool_without_an_emitter_is_refused_instead_of_substituted() {
    let mut p = solo("unsupported tool");
    let wf = p.workflows.get_mut("main").unwrap();
    let node = wf
        .nodes
        .iter_mut()
        .find(|n| matches!(n.kind, NodeKind::Agent { .. }))
        .unwrap();
    if let NodeKind::Agent { tools, .. } = &mut node.kind {
        tools.push(ToolRef {
            key: "crm_lookup".into(),
            name: "CRM lookup".into(),
        });
    }

    match generate(&p) {
        Err(CodegenError::Unresolved(msg)) => {
            assert!(msg.contains("CRM lookup"), "names the tool: {msg}");
            assert!(
                msg.contains("no native Rust emitter"),
                "names the missing capability: {msg}"
            );
        }
        other => panic!("an unsupported tool must not become a different tool: {other:?}"),
    }
}

#[test]
fn retrieval_emits_the_pipeline_and_its_config() {
    let mut p = solo("rag");
    p.services.rag = Some(RagService {
        store: RagStore::InMemory,
        config: RagConfig {
            chunk_size: 256,
            chunk_overlap: 32,
            top_k: 5,
            similarity_threshold: 0.25,
        },
        embedder: Embedder::Gemini,
    });
    let main = generate(&p)
        .expect("generates")
        .get("src/main.rs")
        .unwrap()
        .to_string();
    assert!(main.contains("chunk_size: 256"), "{main}");
    assert!(main.contains("top_k: 5"), "{main}");
    assert!(main.contains("similarity_threshold: 0.25"), "{main}");
    assert!(main.contains("GeminiEmbeddingProvider"), "{main}");
}

#[test]
fn a_workflow_key_that_is_not_an_identifier_is_rejected_not_sanitised() {
    let mut p = solo("bad key");
    p.workflows
        .insert("not a key!".into(), WorkflowSchema::with_entry("x"));
    p.team.members.push(TeamMember {
        id: "m1".into(),
        label: "X".into(),
        workflow: "not a key!".into(),
        position: (0.0, 0.0),
    });
    p.team.edges.push(TeamEdge {
        from: "m0".into(),
        to: "m1".into(),
        mode: Reach::Delegate,
    });

    p.team = p.team.clone().with_coordinator("gemini-2.5-flash");
    match generate(&p) {
        Err(CodegenError::NotAnIdentifier { value, .. }) => assert_eq!(value, "not a key!"),
        other => panic!("project data must never silently become a different symbol: {other:?}"),
    }
}

#[test]
fn instructions_are_escaped_into_the_source() {
    let mut p = ProjectSchema::new("escaping");
    p.workflows.get_mut("main").unwrap().nodes.push(NodeSchema {
        id: "a1".into(),
        label: "a1".into(),
        kind: NodeKind::Agent {
            model: "gemini-2.5-flash".into(),
            // A quote and a backslash: unescaped, these close the literal.
            instruction: r#"Say "hi" \ then stop"#.into(),
            tools: vec![],
        },
        ports: Vec::new(),
        config: Default::default(),
        position: (0.0, 0.0),
    });
    let main = generate(&p)
        .expect("generates")
        .get("src/main.rs")
        .unwrap()
        .to_string();
    assert!(main.contains(r#"Say \"hi\" \\ then stop"#), "{main}");
}

#[test]
fn the_package_name_is_always_a_valid_cargo_name() {
    for name in ["Acme Pod!", "  ", "---", "Ünicode Name"] {
        let mut p = ProjectSchema::new(name);
        p.workflows
            .get_mut("main")
            .unwrap()
            .nodes
            .push(agent("a1", vec![]));
        let toml = generate(&p)
            .expect("generates")
            .get("Cargo.toml")
            .unwrap()
            .to_string();
        let line = toml.lines().find(|l| l.starts_with("name = ")).unwrap();
        let value = line.trim_start_matches("name = \"").trim_end_matches('"');
        assert!(!value.is_empty(), "empty package name from `{name}`");
        assert!(
            value
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
            "invalid cargo name `{value}` from `{name}`"
        );
    }
}

#[test]
fn the_managed_target_emits_a_document_not_a_cargo_project() {
    let mut p = solo("managed");
    p.runtime = RuntimeTarget::Managed;

    let g = generate(&p).expect("a single agent maps to managed");
    // No Cargo.toml and no Rust: that absence is the whole point, because the
    // hosted product has no toolchain.
    assert!(
        g.get("Cargo.toml").is_none(),
        "managed needs no Cargo project"
    );
    assert!(g.get("src/main.rs").is_none());

    let doc: serde_json::Value = serde_json::from_str(g.get("agent.json").unwrap()).unwrap();
    assert_eq!(doc["name"], "managed");
    assert_eq!(doc["model"], "gemini-2.5-flash");
    assert_eq!(doc["system"], "Classify the input.");
    // No permission_policy: Studio does not author one, and emitting a policy
    // the user never set would be inventing governance.
    assert!(doc.get("permission_policy").is_none());
}

#[test]
fn managed_maps_builtin_tools_and_falls_back_to_custom() {
    // Attach to the default agent rather than adding a second: a managed
    // definition is one agent, so a surplus one is an obstacle by design.
    let mut p = solo("tools");
    p.runtime = RuntimeTarget::Managed;
    let wf = p.workflows.get_mut("main").unwrap();
    let node = wf
        .nodes
        .iter_mut()
        .find(|n| matches!(n.kind, NodeKind::Agent { .. }))
        .unwrap();
    if let NodeKind::Agent { tools, .. } = &mut node.kind {
        tools.push(ToolRef {
            key: "t_wsearch".into(),
            name: "Web Search".into(),
        });
        tools.push(ToolRef {
            key: "t_weird".into(),
            name: "Something Bespoke".into(),
        });
    }
    let doc: serde_json::Value =
        serde_json::from_str(generate(&p).unwrap().get("agent.json").unwrap()).unwrap();
    let tools = doc["tools"].as_array().unwrap();
    assert_eq!(tools[0]["type"], "web_search");
    assert_eq!(tools[1]["type"], "custom", "unmapped tools must not vanish");
    assert_eq!(tools[1]["description"], "Something Bespoke");
}

#[test]
fn a_graph_shaped_project_on_the_managed_target_reports_every_obstacle() {
    let mut p = solo("too big");
    p.runtime = RuntimeTarget::Managed;
    p.workflows
        .get_mut("main")
        .unwrap()
        .nodes
        .push(agent("extra", vec![]));

    match generate(&p) {
        Err(CodegenError::Unresolved(msg)) => {
            assert!(msg.contains("agent"), "names the surplus agent: {msg}");
        }
        other => panic!("expected obstacles, got {other:?}"),
    }
}

#[test]
fn action_configuration_reaches_the_generated_project() {
    // The point of a config panel is that what you set survives into the
    // project. v2 had fourteen panels and nothing checked them against the
    // runtime; here the document is validated before it is written.
    let mut p = solo("actions");
    let mut cfg = std::collections::BTreeMap::new();
    cfg.insert("method".to_string(), "post".to_string());
    cfg.insert(
        "url".to_string(),
        "https://api.example.com/leads".to_string(),
    );
    cfg.insert("headers".to_string(), "X-Trace=1".to_string());
    p.workflows.get_mut("main").unwrap().nodes.push(NodeSchema {
        id: "fetch".into(),
        label: "Fetch".into(),
        kind: NodeKind::Action {
            action: "http".into(),
        },
        ports: Vec::new(),
        config: cfg,
        position: (0.0, 0.0),
    });

    let g = generate(&p).expect("generates");
    let main = g.get("src/main.rs").unwrap();
    // The runtime parses its own type, so the project cannot drift from it.
    assert!(
        main.contains("let fetch_config: ActionNodeConfig ="),
        "{main}"
    );
    assert!(
        main.contains(r#""method":"POST""#),
        "upper-cased for the runtime: {main}"
    );
    assert!(main.contains("https://api.example.com/leads"), "{main}");
    assert!(
        main.contains(r#""X-Trace":"1""#),
        "key=value became a map: {main}"
    );
    assert!(
        main.contains("ActionNodeExecutor::new(fetch_config)"),
        "{main}"
    );

    let toml = g.get("Cargo.toml").unwrap();
    assert!(toml.contains("adk-action"), "dependency declared");
    // adk-graph gates its action module, so the feature must be requested or
    // the generated import does not resolve.
    assert!(
        toml.contains(r#"features = ["action"]"#),
        "feature requested: {toml}"
    );
}

#[test]
fn an_action_the_runtime_would_reject_stops_generation() {
    // All fourteen types are mapped, so the refusal path is for anything
    // outside that closed set — and for a value the runtime has no variant for.
    let mut p = solo("unmapped");
    p.workflows.get_mut("main").unwrap().nodes.push(NodeSchema {
        id: "x".into(),
        label: "Teleport".into(),
        kind: NodeKind::Action {
            action: "teleport".into(),
        },
        ports: Vec::new(),
        config: Default::default(),
        position: (0.0, 0.0),
    });
    match generate(&p) {
        Err(CodegenError::Unresolved(msg)) => {
            assert!(msg.contains("teleport"), "names the type: {msg}");
            assert!(
                msg.contains("fourteen action types"),
                "names the closed set: {msg}"
            );
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_config_value_the_runtime_has_no_variant_for_stops_generation() {
    // Python is not a CodeLanguage; the old panel offered it anyway.
    let mut p = solo("bad language");
    let mut cfg = std::collections::BTreeMap::new();
    cfg.insert("language".to_string(), "python".to_string());
    cfg.insert("source".to_string(), "x = 1".to_string());
    p.workflows.get_mut("main").unwrap().nodes.push(NodeSchema {
        id: "s".into(),
        label: "Script".into(),
        kind: NodeKind::Action {
            action: "code".into(),
        },
        ports: Vec::new(),
        config: cfg,
        position: (0.0, 0.0),
    });
    match generate(&p) {
        Err(CodegenError::Unresolved(msg)) => {
            assert!(
                msg.contains("rust, javascript or typescript"),
                "offers the alternatives: {msg}"
            );
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_body_containing_quotes_survives_into_the_document() {
    let mut p = solo("escaped");
    let mut cfg = std::collections::BTreeMap::new();
    cfg.insert("url".to_string(), "https://x".to_string());
    cfg.insert("body_type".to_string(), "json".to_string());
    cfg.insert("body".to_string(), r#"{"q": "acme"}"#.to_string());
    p.workflows.get_mut("main").unwrap().nodes.push(NodeSchema {
        id: "n".into(),
        label: "N".into(),
        kind: NodeKind::Action {
            action: "http".into(),
        },
        ports: Vec::new(),
        config: cfg,
        position: (0.0, 0.0),
    });
    let main = generate(&p)
        .unwrap()
        .get("src/main.rs")
        .unwrap()
        .to_string();
    // A raw literal carries the JSON verbatim, and its fence widens past any
    // `"#` run in the value rather than terminating early.
    assert!(
        main.contains("from_str(r"),
        "a raw literal carries it: {main}"
    );
    assert!(main.contains("acme"), "the body survives verbatim: {main}");
}

/// The graph must declare where it begins. Without this the project compiled
/// and then refused to run: "No entry point defined (missing edge from START)".
/// String assertions could not have caught that, which is why `tests/run.rs`
/// exists — but once known, it is worth pinning cheaply here too.
#[test]
fn a_workflow_declares_its_entry_and_its_exit() {
    let p = solo("entry");
    let main = generate(&p)
        .expect("generates")
        .get("src/main.rs")
        .unwrap()
        .to_string();
    assert!(main.contains(".add_edge(START, \"intake\")"), "{main}");
    assert!(main.contains(".add_edge(\"intake\", END)"), "{main}");
    // The terminals are the graph's own, so they must be imported.
    assert!(main.contains("END, START"), "{main}");
    // And no edge may name a schema terminal as though it were a step.
    assert!(!main.contains("\"start\""), "{main}");
    assert!(!main.contains("\"end\""), "{main}");
}

/// A trigger says how a run begins; it is not a step. So `start -> trigger ->
/// agent` contracts to one entry edge rather than referencing a node that was
/// never added to the graph.
#[test]
fn a_trigger_contracts_into_the_entry_edge() {
    let p = ProjectSchema::new("triggered");
    let main = generate(&p)
        .expect("generates")
        .get("src/main.rs")
        .unwrap()
        .to_string();
    assert!(main.contains(".add_edge(START, \"agent\")"), "{main}");
    assert!(
        !main.contains("\"entry\""),
        "the trigger became a graph node: {main}"
    );
}

/// A remote agent emits no graph node, so wiring an edge to it produced a graph
/// referencing a node that does not exist. Refusing is the honest answer until
/// calling one is implemented.
#[test]
fn a_remote_node_is_refused_rather_than_emitted_as_a_comment() {
    let mut p = solo("remote");
    let wf = p.workflows.get_mut("main").unwrap();
    wf.nodes.push(NodeSchema {
        id: "policy".into(),
        label: "Policy".into(),
        kind: NodeKind::Remote {
            agent: "policy-check".into(),
            environment: "prod".into(),
        },
        ports: Vec::new(),
        config: Default::default(),
        position: (0.0, 0.0),
    });
    match generate(&p) {
        Err(CodegenError::Unresolved(why)) => {
            assert!(why.contains("policy-check"), "{why}");
            assert!(why.contains("not implemented"), "{why}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// A workflow with steps but nothing connecting START to one of them cannot
/// run, and that is decidable at generate time rather than at the first turn.
#[test]
fn a_workflow_with_no_way_in_is_refused() {
    let mut p = solo("orphan");
    let wf = p.workflows.get_mut("main").unwrap();
    // Drop the edges that reach the agent, leaving it unreachable from START.
    wf.edges.retain(|e| e.to != "intake");
    match generate(&p) {
        Err(CodegenError::Unresolved(why)) => assert!(why.contains("no way in"), "{why}"),
        other => panic!("expected a refusal, got {other:?}"),
    }
}
