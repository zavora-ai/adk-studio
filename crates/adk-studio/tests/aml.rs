//! The document. Its frontmatter is parsed with a real YAML parser, because
//! hand-built YAML that only looks right is how a "human-readable standard"
//! stops being machine-readable.

use adk_studio::aml::render;
use adk_studio::schema::*;

fn frontmatter(doc: &str) -> serde_yaml::Value {
    let body = doc.strip_prefix("---\n").expect("starts with frontmatter");
    let end = body.find("\n---").expect("frontmatter is closed");
    serde_yaml::from_str(&body[..end]).expect("frontmatter must parse as YAML")
}

fn sample() -> ProjectSchema {
    let mut p = ProjectSchema::new("Acme pod");
    p.description = "Three workflows: one team.".into();
    let mut child = WorkflowSchema::with_entry("enrichment");
    child.channels = vec!["record".into(), "score".into()];
    p.workflows.insert("child".into(), child);
    p.workflows.get_mut("main").unwrap().nodes.push(NodeSchema {
        id: "intake".into(),
        label: "Intake".into(),
        kind: NodeKind::Agent {
            model: "gemini-2.5-flash".into(),
            instruction: "Classify: return nothing you were not given.".into(),
            tools: vec![ToolRef {
                key: "t_url".into(),
                name: "url_context".into(),
            }],
        },
        ports: Vec::new(),
        config: Default::default(),
        position: (0.0, 0.0),
    });
    p.workflows.get_mut("main").unwrap().nodes.push(NodeSchema {
        id: "enr".into(),
        label: "Enrichment".into(),
        kind: NodeKind::Subgraph {
            workflow: "child".into(),
        },
        ports: vec![
            Port {
                side: PortSide::In,
                parent: "lead".into(),
                child: "record".into(),
            },
            Port {
                side: PortSide::Out,
                parent: "lead_score".into(),
                child: "score".into(),
            },
        ],
        config: Default::default(),
        position: (0.0, 0.0),
    });
    p
}

#[test]
fn the_team_frontmatter_parses_as_yaml() {
    let fm = frontmatter(&render(&sample(), None));
    assert_eq!(fm["kind"], "team");
    assert_eq!(fm["name"], "Acme pod");
    assert_eq!(fm["runtime"], "graph");
    assert_eq!(fm["max_depth"], 2);
}

#[test]
fn retrieval_nests_rather_than_hanging_off_a_scalar() {
    let mut p = sample();
    p.services.artifact = ArtifactBackend::File;
    p.services.rag = Some(RagService {
        store: RagStore::PgVector,
        config: RagConfig {
            chunk_size: 256,
            chunk_overlap: 32,
            top_k: 5,
            similarity_threshold: 0.25,
        },
        embedder: Embedder::Gemini,
    });
    let fm = frontmatter(&render(&p, None));
    // A scalar cannot carry an indented block; this is the shape that parses.
    assert_eq!(fm["services"]["artifact"], "file");
    assert_eq!(fm["services"]["rag"]["store"], "pg_vector");
    assert_eq!(fm["services"]["rag"]["chunk"], 256);
    assert_eq!(fm["services"]["rag"]["embedder"], "gemini");
}

#[test]
fn a_colon_in_an_instruction_does_not_break_the_document() {
    let p = sample();
    let doc = render(&p, Some("main"));
    // The instruction contains a colon; it lives in the body, but the workflow
    // description would sit in frontmatter, so both paths are quoted.
    let _ = frontmatter(&doc);
    assert!(doc.contains("Classify: return nothing"), "{doc}");
}

#[test]
fn a_description_with_a_colon_is_quoted_in_frontmatter() {
    let mut p = sample();
    p.workflows.get_mut("main").unwrap().description = "Intake: classify and route".into();
    let fm = frontmatter(&render(&p, Some("main")));
    assert_eq!(fm["description"], "Intake: classify and route");
}

/// The verbs distinguish two different relationships.
#[test]
fn containment_says_uses_and_an_rpc_says_calls() {
    let mut p = sample();
    p.workflows.get_mut("main").unwrap().nodes.push(NodeSchema {
        id: "r".into(),
        label: "Policy".into(),
        kind: NodeKind::Remote {
            agent: "policy-check".into(),
            environment: "prod".into(),
        },
        ports: Vec::new(),
        config: Default::default(),
        position: (0.0, 0.0),
    });
    let doc = render(&p, Some("main"));
    assert!(
        doc.contains("uses: ./enrichment.agent.md"),
        "a subgraph is contained: {doc}"
    );
    assert!(
        doc.contains("calls: managed://policy-check"),
        "a remote agent is called: {doc}"
    );
}

#[test]
fn a_subgraph_records_its_channel_mapping_in_both_directions() {
    let doc = render(&sample(), Some("main"));
    assert!(doc.contains("in:  lead → record"), "{doc}");
    assert!(doc.contains("out: score ← lead_score"), "{doc}");
}

#[test]
fn a_member_nothing_reaches_says_so() {
    let mut p = sample();
    p.workflows
        .insert("extra".into(), WorkflowSchema::with_entry("extra"));
    p.team.members.push(TeamMember {
        id: "m1".into(),
        label: "Orphan".into(),
        workflow: "extra".into(),
        position: (0.0, 0.0),
    });
    let doc = render(&p, None);
    assert!(doc.contains("reached_by: nothing"), "{doc}");
}

#[test]
fn delegation_modes_appear_with_their_direction() {
    let mut p = sample();
    p.workflows
        .insert("second".into(), WorkflowSchema::with_entry("second"));
    p.team.members.push(TeamMember {
        id: "m1".into(),
        label: "Second".into(),
        workflow: "second".into(),
        position: (0.0, 0.0),
    });
    p.team = p.team.clone().with_coordinator("gemini-2.5-flash");
    p.team.edges.push(TeamEdge {
        from: "coordinator".into(),
        to: "m1".into(),
        mode: Reach::Handoff,
    });
    let doc = render(&p, None);
    assert!(doc.contains("coordinator —handoff→ m1"), "{doc}");
    assert!(doc.contains("reached_by: handoff coordinator"), "{doc}");
}

#[test]
fn action_configuration_appears_in_the_document() {
    let mut p = sample();
    let mut cfg = std::collections::BTreeMap::new();
    cfg.insert("url".to_string(), "https://api.example.com".to_string());
    cfg.insert("method".to_string(), "POST".to_string());
    cfg.insert("unset".to_string(), String::new());
    p.workflows.get_mut("main").unwrap().nodes.push(NodeSchema {
        id: "f".into(),
        label: "Fetch".into(),
        kind: NodeKind::Action {
            action: "http".into(),
        },
        ports: Vec::new(),
        config: cfg,
        position: (0.0, 0.0),
    });
    let doc = render(&p, Some("main"));
    assert!(doc.contains("## Fetch · http"), "{doc}");
    assert!(doc.contains("method: POST"), "{doc}");
    assert!(!doc.contains("unset:"), "an unset field is omitted: {doc}");
}

#[test]
fn the_flow_is_derived_from_the_edges() {
    let doc = render(&sample(), Some("main"));
    assert!(doc.contains("## flow"), "{doc}");
    assert!(doc.contains("START → Manual"), "{doc}");
}

#[test]
fn an_agent_with_no_instruction_yet_draws_no_quote() {
    // The default agent arrives without one. An empty styled quote reads as a
    // rendering fault rather than an absence.
    let mut p = ProjectSchema::new("fresh");
    let doc = render(&p, Some("main"));
    assert!(!doc.contains("\n> \n"), "no empty quote: {doc:?}");
    assert!(
        doc.contains("## Agent · agent"),
        "the agent still appears: {doc}"
    );

    // And once it has one, the quote is there.
    let node = p
        .workflows
        .get_mut("main")
        .unwrap()
        .nodes
        .iter_mut()
        .find(|n| matches!(n.kind, NodeKind::Agent { .. }))
        .unwrap();
    if let NodeKind::Agent { instruction, .. } = &mut node.kind {
        *instruction = "Classify the input.".into();
    }
    assert!(render(&p, Some("main")).contains("> Classify the input."));
}
