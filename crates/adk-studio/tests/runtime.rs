//! Runtime mapping. The load-bearing property is that *every* obstacle is
//! reported, so a user fixes the set rather than discovering them one at a
//! time. Requirement 2.4.

use adk_studio::runtime::{buildable_here, plan_managed};
use adk_studio::schema::*;

fn agent(id: &str) -> NodeSchema {
    NodeSchema {
        id: id.into(),
        label: id.into(),
        kind: NodeKind::Agent {
            model: "gemini-2.5-flash".into(),
            instruction: "Be useful.".into(),
            tools: vec![ToolRef {
                key: "t_url".into(),
                name: "url_context".into(),
            }],
        },
        ports: Vec::new(),
        config: Default::default(),
        position: (0.0, 0.0),
    }
}

fn action(id: &str, kind: &str) -> NodeSchema {
    NodeSchema {
        id: id.into(),
        label: id.into(),
        kind: NodeKind::Action {
            action: kind.into(),
        },
        ports: Vec::new(),
        config: Default::default(),
        position: (0.0, 0.0),
    }
}

/// Replace the default agent, so a project has exactly what a test means. A new
/// project arrives with one wired in.
fn only_agents(p: &mut ProjectSchema, nodes: Vec<NodeSchema>) {
    let wf = p.workflows.get_mut("main").expect("main");
    wf.nodes
        .retain(|n| !matches!(n.kind, NodeKind::Agent { .. }));
    wf.nodes.extend(nodes);
}

/// A single-agent project is the case that maps almost field-for-field.
#[test]
fn one_agent_maps_to_a_managed_plan() {
    let mut p = ProjectSchema::new("solo");
    only_agents(&mut p, vec![agent("a1")]);

    let plan = plan_managed(&p).expect("a single agent maps");
    assert_eq!(plan.name, "solo");
    assert_eq!(plan.model, "gemini-2.5-flash");
    assert_eq!(plan.system, "Be useful.");
    assert_eq!(plan.tools, vec!["url_context"]);
}

#[test]
fn a_project_with_no_agent_says_so() {
    let mut p = ProjectSchema::new("empty");
    only_agents(&mut p, vec![]);
    let obstacles = plan_managed(&p).expect_err("nothing to run");
    assert!(obstacles.iter().any(|o| o.construct == "agent"));
}

/// The property that matters: all obstacles at once, not the first.
#[test]
fn every_obstacle_is_reported_together() {
    let mut p = ProjectSchema::new("tangled");
    p.workflows
        .insert("child".into(), WorkflowSchema::with_entry("child"));
    only_agents(&mut p, vec![agent("a1"), agent("a2")]); // one surplus
    {
        let wf = p.workflows.get_mut("main").unwrap();
        wf.nodes.push(action("sw", "switch")); // control flow
        wf.nodes.push(action("http", "http")); // action node
        wf.nodes.push(NodeSchema {
            id: "sg".into(),
            label: "Child".into(),
            kind: NodeKind::Subgraph {
                workflow: "child".into(),
            },
            ports: Vec::new(),
            config: Default::default(),
            position: (0.0, 0.0),
        });
    }
    // and a team that actually orchestrates
    p.team.members.push(TeamMember {
        id: "m1".into(),
        label: "Second".into(),
        workflow: "child".into(),
        position: (0.0, 0.0),
    });
    p.team.edges.push(TeamEdge {
        from: "m0".into(),
        to: "m1".into(),
        mode: Reach::Delegate,
    });

    let obstacles = plan_managed(&p).expect_err("cannot map");
    let kinds: Vec<&str> = obstacles.iter().map(|o| o.construct).collect();

    for expected in [
        "team",
        "workflows",
        "extra agent",
        "action node",
        "subgraph",
    ] {
        assert!(
            kinds.contains(&expected),
            "missing `{expected}` in {kinds:?}"
        );
    }
    assert!(
        obstacles.len() >= 5,
        "expected the whole set, got {}",
        obstacles.len()
    );
}

#[test]
fn obstacles_name_where_they_are() {
    let mut p = ProjectSchema::new("located");
    only_agents(&mut p, vec![agent("a1")]);
    p.workflows
        .get_mut("main")
        .unwrap()
        .nodes
        .push(action("loop1", "loop"));

    let obstacles = plan_managed(&p).expect_err("loop does not map");
    let located = obstacles.iter().find(|o| o.at.as_deref() == Some("loop1"));
    assert!(located.is_some(), "the offending node should be named");
    assert!(
        located
            .unwrap()
            .reason
            .contains("branch, loop, fan-in or delay"),
        "reason should say why: {}",
        located.unwrap().reason
    );
}

#[test]
fn a_swarm_is_named_as_its_own_obstacle() {
    let mut p = ProjectSchema::new("swarming");
    only_agents(&mut p, vec![agent("a1")]);
    p.team.swarms.push(Swarm {
        id: "sw1".into(),
        label: "Research".into(),
        members: vec!["m0".into()],
        shared_state: false,
        position: (0.0, 0.0),
    });

    let obstacles = plan_managed(&p).expect_err("a swarm cannot map");
    assert!(
        obstacles
            .iter()
            .any(|o| o.construct == "swarm" && o.at.as_deref() == Some("sw1"))
    );
}

/// A trigger is not an obstacle — every project has a way in.
#[test]
fn the_entry_point_is_not_an_obstacle() {
    let mut p = ProjectSchema::new("with entry");
    only_agents(&mut p, vec![agent("a1")]);
    assert!(
        plan_managed(&p).is_ok(),
        "START, END and the trigger must not block mapping"
    );
}

#[test]
fn the_toolchain_constraint_is_reported_before_deploy() {
    // Managed runs anywhere.
    assert!(buildable_here(RuntimeTarget::Managed, false).is_ok());
    // Graph needs a toolchain, and the message must offer the way out.
    let err = buildable_here(RuntimeTarget::Graph, false).expect_err("graph needs a toolchain");
    assert!(
        err.contains("managed runtime"),
        "should point at the alternative: {err}"
    );
    assert!(buildable_here(RuntimeTarget::Graph, true).is_ok());
}
