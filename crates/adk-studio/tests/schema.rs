//! Schema v3: round-trip, defaults, and the reachability rules the checks rely
//! on. Requirement 3.1, design §1.

use adk_studio::schema::*;

#[test]
fn a_new_project_is_a_team_of_one_that_adds_nothing() {
    let p = ProjectSchema::new("Acme pod");

    // A team of one with no edges compiles to exactly what a single-workflow
    // project always compiled to. The team level must cost nothing until used.
    assert!(
        p.team.is_trivial(),
        "a fresh team must add no orchestration"
    );
    assert_eq!(p.team.members.len(), 1);
    assert_eq!(p.workflows.len(), 1);
    assert_eq!(p.version, SCHEMA_VERSION);
}

#[test]
fn a_new_workflow_has_a_way_in_already_placed() {
    let p = ProjectSchema::new("x");
    let wf = p.workflows.get("main").expect("main workflow");

    let has_entry = wf
        .nodes
        .iter()
        .any(|n| matches!(n.kind, NodeKind::Trigger { .. }));
    assert!(
        has_entry,
        "a blank canvas with no entry point is the worst first thing to hand someone"
    );
    // START -> entry is wired, so the entry is not itself orphaned.
    assert!(!wf.unreachable().contains(&"entry"));
}

#[test]
fn round_trips_through_json() {
    let p = ProjectSchema::new("round trip");
    let json = serde_json::to_string_pretty(&p).expect("serialize");
    let back: ProjectSchema = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(back.id, p.id);
    assert_eq!(back.name, p.name);
    assert_eq!(back.workflows.len(), p.workflows.len());
    assert_eq!(back.runtime, p.runtime);
}

#[test]
fn absent_optional_sections_default() {
    // A project written by an older tool omits the new sections entirely.
    let minimal = r#"{
        "id": "018f0000-0000-7000-8000-000000000000",
        "version": "3.0",
        "name": "minimal"
    }"#;
    let p: ProjectSchema = serde_json::from_str(minimal).expect("minimal project");
    assert_eq!(p.runtime, RuntimeTarget::Graph);
    assert!(p.workflows.is_empty());
    assert_eq!(p.services.artifact, ArtifactBackend::None);
    assert!(p.cases.is_empty());
}

#[test]
fn only_the_graph_target_needs_a_toolchain() {
    // Load-bearing: production sets RUNTIME_BUILDS_ENABLED=false and ships no
    // toolchain, so a Graph project cannot run there while Managed can.
    assert!(RuntimeTarget::Graph.needs_toolchain());
    assert!(!RuntimeTarget::Managed.needs_toolchain());
}

#[test]
fn reachability_follows_members_then_subgraphs() {
    let mut p = ProjectSchema::new("nested");
    p.workflows
        .insert("child".into(), WorkflowSchema::with_entry("child"));
    p.workflows
        .insert("stranded".into(), WorkflowSchema::with_entry("stranded"));

    // main composes child; nothing composes stranded.
    p.workflows.get_mut("main").unwrap().nodes.push(NodeSchema {
        id: "sg".into(),
        label: "Child".into(),
        kind: NodeKind::Subgraph {
            workflow: "child".into(),
        },
        ports: Vec::new(),
        config: Default::default(),
        position: (300.0, 200.0),
    });

    let mut reachable = p.reachable_workflows();
    reachable.sort_unstable();
    assert_eq!(reachable, vec!["child", "main"]);
    assert_eq!(p.orphan_workflows(), vec!["stranded"]);
}

#[test]
fn a_member_may_be_reached_by_different_modes_from_different_callers() {
    // This is why the mode lives on the edge and not on the member. With it on
    // the member, two callers reaching one workflow differently is inexpressible.
    let mut p = ProjectSchema::new("two callers");
    p.team.members.push(TeamMember {
        id: "m1".into(),
        label: "Outreach".into(),
        workflow: "main".into(),
        position: (600.0, 200.0),
    });
    p.team.edges.push(TeamEdge {
        from: "m0".into(),
        to: "m1".into(),
        mode: Reach::Handoff,
    });
    p.team.edges.push(TeamEdge {
        from: "lead".into(),
        to: "m1".into(),
        mode: Reach::Delegate,
    });

    let modes: Vec<Reach> = p.team.edges_into("m1").map(|e| e.mode).collect();
    assert_eq!(modes, vec![Reach::Handoff, Reach::Delegate]);
}

#[test]
fn coordinator_is_derived_from_delegating_not_declared() {
    // Mirrors adk: an LlmAgent's transfer_targets come from the sub-agents it
    // was given. There is no coordinator type.
    let mut p = ProjectSchema::new("derived");
    assert!(
        !p.team.is_coordinator("m0"),
        "no edges yet, so not a coordinator"
    );

    p.team.members.push(TeamMember {
        id: "m1".into(),
        label: "Worker".into(),
        workflow: "main".into(),
        position: (600.0, 200.0),
    });
    p.team.edges.push(TeamEdge {
        from: "m0".into(),
        to: "m1".into(),
        mode: Reach::Delegate,
    });
    assert!(
        p.team.is_coordinator("m0"),
        "it delegates, so it is a coordinator"
    );
}

#[test]
fn tools_declare_the_service_they_need() {
    let art = ToolRef {
        key: "art_load".into(),
        name: "Load Artifact".into(),
    };
    let rag = ToolRef {
        key: "mem_rag".into(),
        name: "RAG Retriever".into(),
    };
    let plain = ToolRef {
        key: "t_gsearch".into(),
        name: "Google Search".into(),
    };

    // v2 stored only a display-derived slug, which lost the requirement.
    assert_eq!(art.requires(), Some(ServiceKind::Artifact));
    assert_eq!(rag.requires(), Some(ServiceKind::Rag));
    assert_eq!(plain.requires(), None);
}

#[test]
fn a_store_that_needs_absent_infrastructure_says_so() {
    assert!(RagStore::InMemory.missing_prerequisite().is_none());
    assert!(RagStore::PgVector.missing_prerequisite().is_some());
}

#[test]
fn the_primary_workflow_is_the_first_members_not_a_traversal_artifact() {
    // Regression: reachable_workflows() popped from the back, so the first
    // entry was the last member's workflow. plan_managed then inspected a child
    // and reported "no agent" while the real workflow went unexamined.
    let mut p = ProjectSchema::new("ordered");
    p.workflows
        .insert("child".into(), WorkflowSchema::with_entry("child"));
    p.team.members.push(TeamMember {
        id: "m1".into(),
        label: "Second".into(),
        workflow: "child".into(),
        position: (0.0, 0.0),
    });

    assert_eq!(p.primary_workflow(), Some("main"));
    assert_eq!(
        p.reachable_workflows(),
        vec!["main", "child"],
        "member declaration order must be preserved"
    );
}

#[test]
fn a_new_workflow_arrives_connected_end_to_end() {
    // Three disconnected boxes is barely better than a blank canvas: the first
    // thing anyone does is wire them, so it arrives wired.
    let p = ProjectSchema::new("connected");
    let wf = p.workflows.get("main").expect("main");

    let ids: Vec<&str> = wf.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, vec!["start", "entry", "agent", "end"]);
    assert!(
        wf.nodes
            .iter()
            .any(|n| matches!(n.kind, NodeKind::Agent { .. }))
    );

    // START → Manual → Agent → END, with channels on the hops that carry data.
    let hops: Vec<(&str, &str, &str)> = wf
        .edges
        .iter()
        .map(|e| (e.from.as_str(), e.to.as_str(), e.channel.as_str()))
        .collect();
    assert_eq!(
        hops,
        vec![
            ("start", "entry", ""),
            ("entry", "agent", "input"),
            ("agent", "end", "output")
        ]
    );
    assert!(
        wf.unreachable().is_empty(),
        "nothing dangling: {:?}",
        wf.unreachable()
    );
}

#[test]
fn a_new_project_already_satisfies_the_add_an_agent_step() {
    // The guide is gated on state, so a default that includes an agent means the
    // step is genuinely done rather than skipped.
    let p = ProjectSchema::new("guided");
    assert_eq!(p.workflows["main"].agents().count(), 1);
}
