//! Table-driven: one case per code, plus a clean project that must produce
//! nothing. Design §4, §11.

use adk_studio::check::{Anchor, Severity, check};
use adk_studio::schema::*;

fn codes(p: &ProjectSchema) -> Vec<&'static str> {
    check(p).into_iter().map(|f| f.code).collect()
}

fn agent_with(id: &str, tools: Vec<ToolRef>) -> NodeSchema {
    NodeSchema {
        id: id.into(),
        label: id.into(),
        kind: NodeKind::Agent {
            model: "gemini-2.5-flash".into(),
            instruction: "Be useful.".into(),
            tools,
        },
        ports: Vec::new(),
        config: Default::default(),
        position: (0.0, 0.0),
    }
}

fn member(id: &str, wf: &str) -> TeamMember {
    TeamMember {
        id: id.into(),
        label: id.into(),
        workflow: wf.into(),
        position: (0.0, 0.0),
    }
}

/// The baseline every other case is measured against.
#[test]
fn a_clean_project_produces_nothing() {
    let mut p = ProjectSchema::new("clean");
    p.workflows
        .get_mut("main")
        .unwrap()
        .nodes
        .push(agent_with("a1", vec![]));
    assert_eq!(codes(&p), Vec::<&str>::new(), "{:#?}", check(&p));
}

#[test]
fn service_unmet_fires_and_clears() {
    let mut p = ProjectSchema::new("artifacts");
    p.workflows.get_mut("main").unwrap().nodes.push(agent_with(
        "a1",
        vec![ToolRef {
            key: "art_load".into(),
            name: "Load Artifact".into(),
        }],
    ));

    let f = check(&p);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].code, "service_unmet");
    assert_eq!(f[0].severity, Severity::Error);
    // The message must say what happens if ignored, not just that it is unset.
    assert!(
        f[0].message.contains("fails on the first call"),
        "{}",
        f[0].message
    );

    // Configuring the service clears it — the step is self-clearing.
    p.services.artifact = ArtifactBackend::File;
    assert!(check(&p).is_empty());
}

#[test]
fn service_unmet_is_anchored_to_the_node() {
    let mut p = ProjectSchema::new("anchored");
    p.workflows.get_mut("main").unwrap().nodes.push(agent_with(
        "intake",
        vec![ToolRef {
            key: "mem_rag".into(),
            name: "RAG Retriever".into(),
        }],
    ));
    let f = check(&p);
    assert_eq!(
        f[0].anchor,
        Anchor::Node {
            workflow: "main".into(),
            node: "intake".into()
        },
        "the UI needs to know which node to mark"
    );
}

#[test]
fn channel_mismatch_names_the_channel_and_the_side() {
    let mut p = ProjectSchema::new("subgraph");
    let mut child = WorkflowSchema::with_entry("child");
    child.channels = vec!["record".into(), "score".into()];
    p.workflows.insert("child".into(), child);
    p.workflows.get_mut("main").unwrap().nodes.push(NodeSchema {
        id: "sg".into(),
        label: "Enrichment".into(),
        kind: NodeKind::Subgraph {
            workflow: "child".into(),
        },
        ports: vec![Port {
            side: PortSide::Out,
            parent: "score".into(),
            child: "confidence".into(),
        }],
        config: Default::default(),
        position: (0.0, 0.0),
    });

    let f = check(&p);
    let m = f
        .iter()
        .find(|f| f.code == "channel_mismatch")
        .expect("mismatch found");
    assert!(
        m.message.contains("confidence"),
        "names the channel: {}",
        m.message
    );
    assert!(
        m.message.contains("output"),
        "names the side: {}",
        m.message
    );
    assert!(
        m.message.contains("record, score"),
        "lists what is declared: {}",
        m.message
    );
}

#[test]
fn a_correct_channel_mapping_is_silent() {
    let mut p = ProjectSchema::new("subgraph ok");
    let mut child = WorkflowSchema::with_entry("child");
    child.channels = vec!["record".into(), "score".into()];
    p.workflows.insert("child".into(), child);
    p.workflows.get_mut("main").unwrap().nodes.push(NodeSchema {
        id: "sg".into(),
        label: "Enrichment".into(),
        kind: NodeKind::Subgraph {
            workflow: "child".into(),
        },
        ports: vec![Port {
            side: PortSide::Out,
            parent: "lead_score".into(),
            child: "score".into(),
        }],
        config: Default::default(),
        position: (0.0, 0.0),
    });
    assert!(!codes(&p).contains(&"channel_mismatch"), "{:#?}", check(&p));
}

#[test]
fn member_unreachable_fires_only_once_a_team_orchestrates() {
    let mut p = ProjectSchema::new("roster");
    // A team of one has nothing to delegate; silence is correct.
    assert!(!codes(&p).contains(&"member_unreachable"));

    p.workflows
        .insert("second".into(), WorkflowSchema::with_entry("second"));
    p.team.members.push(member("m1", "second"));
    p.team.edges.push(TeamEdge {
        from: "m0".into(),
        to: "m1".into(),
        mode: Reach::Delegate,
    });
    p.team.members.push(member("m2", "second")); // nothing reaches m2

    let f = check(&p);
    let u: Vec<_> = f
        .iter()
        .filter(|f| f.code == "member_unreachable")
        .collect();
    assert_eq!(u.len(), 1, "only m2 is unreached: {:#?}", f);
    assert_eq!(u[0].anchor, Anchor::Member("m2".into()));
    assert!(
        u[0].message.contains("tool schema"),
        "says what it costs: {}",
        u[0].message
    );
}

#[test]
fn a_swarm_member_counts_as_reached() {
    let mut p = ProjectSchema::new("swarmed");
    p.workflows
        .insert("second".into(), WorkflowSchema::with_entry("second"));
    p.team.members.push(member("m1", "second"));
    p.team.swarms.push(Swarm {
        id: "sw".into(),
        label: "Research".into(),
        members: vec!["m0".into(), "m1".into()],
        shared_state: false,
        position: (0.0, 0.0),
    });
    assert!(
        !codes(&p).contains(&"member_unreachable"),
        "a swarm reaches its members: {:#?}",
        check(&p)
    );
}

#[test]
fn handoff_escape_catches_the_composition_of_two_sound_modes() {
    let mut p = ProjectSchema::new("escape");
    p.workflows
        .insert("research".into(), WorkflowSchema::with_entry("research"));
    p.workflows
        .insert("outreach".into(), WorkflowSchema::with_entry("outreach"));
    p.team.members.push(member("m_research", "research"));
    p.team.members.push(member("m_outreach", "outreach"));
    // lead delegates to research; research hands off to outreach
    p.team.edges.push(TeamEdge {
        from: "m0".into(),
        to: "m_research".into(),
        mode: Reach::Delegate,
    });
    p.team.edges.push(TeamEdge {
        from: "m_research".into(),
        to: "m_outreach".into(),
        mode: Reach::Handoff,
    });

    let f = check(&p);
    let e = f
        .iter()
        .find(|f| f.code == "handoff_escape")
        .expect("escape found");
    assert_eq!(e.severity, Severity::Error);
    assert_eq!(e.anchor, Anchor::Edge(1), "anchored to the offending edge");
    assert!(
        e.message.contains("never receives a reply"),
        "{}",
        e.message
    );

    // Switching the second edge to delegate resolves it: both are then
    // call-and-return, so the reply comes back.
    p.team.edges[1].mode = Reach::Delegate;
    assert!(!codes(&p).contains(&"handoff_escape"));
}

#[test]
fn a_handoff_from_a_non_delegated_caller_is_fine() {
    // A coordinator that hands off directly is the ordinary triage pattern.
    let mut p = ProjectSchema::new("triage");
    p.workflows
        .insert("spec".into(), WorkflowSchema::with_entry("spec"));
    p.team.members.push(member("m1", "spec"));
    p.team.edges.push(TeamEdge {
        from: "m0".into(),
        to: "m1".into(),
        mode: Reach::Handoff,
    });
    assert!(!codes(&p).contains(&"handoff_escape"), "{:#?}", check(&p));
}

#[test]
fn runtime_obstacle_only_applies_to_the_managed_target() {
    let mut p = ProjectSchema::new("graphy");
    let wf = p.workflows.get_mut("main").unwrap();
    wf.nodes.push(agent_with("a1", vec![]));
    wf.nodes.push(NodeSchema {
        id: "sw".into(),
        label: "Route".into(),
        kind: NodeKind::Action {
            action: "switch".into(),
        },
        ports: Vec::new(),
        config: Default::default(),
        position: (0.0, 0.0),
    });

    // On the graph target a switch is ordinary.
    assert!(!codes(&p).contains(&"runtime_obstacle"), "{:#?}", check(&p));

    // On managed it is an obstacle, and it says why.
    p.runtime = RuntimeTarget::Managed;
    let f = check(&p);
    let o = f
        .iter()
        .find(|f| f.code == "runtime_obstacle")
        .expect("obstacle");
    assert!(o.message.contains("managed runtime"), "{}", o.message);
}

#[test]
fn orphan_workflow_is_reported() {
    let mut p = ProjectSchema::new("stranded");
    p.workflows
        .get_mut("main")
        .unwrap()
        .nodes
        .push(agent_with("a1", vec![]));
    p.workflows
        .insert("nobody".into(), WorkflowSchema::with_entry("nobody"));

    let f = check(&p);
    let o = f
        .iter()
        .find(|f| f.code == "orphan_workflow")
        .expect("orphan");
    assert_eq!(o.severity, Severity::Warning);
    assert!(o.message.contains("nobody"), "{}", o.message);
}

#[test]
fn errors_sort_before_warnings() {
    let mut p = ProjectSchema::new("mixed");
    p.workflows.get_mut("main").unwrap().nodes.push(agent_with(
        "a1",
        vec![ToolRef {
            key: "art_load".into(),
            name: "Load Artifact".into(),
        }],
    ));
    p.workflows
        .insert("nobody".into(), WorkflowSchema::with_entry("nobody"));

    let f = check(&p);
    assert!(f.len() >= 2);
    assert_eq!(
        f[0].severity,
        Severity::Error,
        "most severe first: {:#?}",
        f
    );
    assert_eq!(f.last().unwrap().severity, Severity::Warning);
}

#[test]
fn the_entry_member_and_any_caller_are_not_unreachable() {
    // Regression: the entry member was flagged because nothing delegates to it —
    // but nothing delegates to a root by definition, and a member with outgoing
    // edges is itself a caller.
    let mut p = ProjectSchema::new("roots");
    p.workflows
        .insert("mid".into(), WorkflowSchema::with_entry("mid"));
    p.workflows
        .insert("leaf".into(), WorkflowSchema::with_entry("leaf"));
    p.team.members.push(member("m_mid", "mid"));
    p.team.members.push(member("m_leaf", "leaf"));
    // m0 (entry) -> m_mid -> m_leaf : a chain, nothing dangling
    p.team.edges.push(TeamEdge {
        from: "m0".into(),
        to: "m_mid".into(),
        mode: Reach::Delegate,
    });
    p.team.edges.push(TeamEdge {
        from: "m_mid".into(),
        to: "m_leaf".into(),
        mode: Reach::Delegate,
    });

    assert!(
        !codes(&p).contains(&"member_unreachable"),
        "a fully connected chain has nothing unreachable: {:#?}",
        check(&p)
    );
}
