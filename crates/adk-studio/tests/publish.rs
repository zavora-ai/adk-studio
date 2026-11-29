//! Publishing. Four destinations, each with its own prerequisites, all reported
//! before the attempt. Requirements 8.2–8.4.

use adk_studio::eval::{CaseSchema, Criteria};
use adk_studio::publish::*;
use adk_studio::schema::*;

/// A project ready to publish. A new one already has an agent wired in, so this
/// configures it rather than adding a second.
fn ready(name: &str) -> ProjectSchema {
    let mut p = ProjectSchema::new(name);
    p.description = "Does a useful thing.".into();
    let node = agent_of(&mut p);
    node.kind = NodeKind::Agent {
        model: "gemini-2.5-flash".into(),
        instruction: "Be useful.".into(),
        tools: vec![],
    };
    p.workflows.get_mut("main").unwrap().channels = vec!["out".into()];
    p.cases = vec![CaseSchema {
        id: "c1".into(),
        description: String::new(),
        input: "x".into(),
        scripted_response: "y".into(),
        scripted_calls: vec![],
        expect_text: "y".into(),
        expect_calls: vec![],
        criteria: Criteria::default(),
        tags: vec![],
    }];
    p
}

fn agent_of(p: &mut ProjectSchema) -> &mut NodeSchema {
    p.workflows
        .get_mut("main")
        .expect("main")
        .nodes
        .iter_mut()
        .find(|n| matches!(n.kind, NodeKind::Agent { .. }))
        .expect("a new project has an agent")
}

#[test]
fn export_needs_only_a_project_without_errors() {
    let p = ready("exportable");
    assert!(preflight(&p, Destination::Export, true).is_empty());
    let files = produce(&p, Destination::Export, true).expect("exports");
    assert!(files.iter().any(|f| f.path == "src/main.rs"));
    assert!(files.iter().any(|f| f.path == "Cargo.toml"));
}

#[test]
fn a_design_time_error_blocks_every_destination() {
    let mut p = ready("blocked");
    // An artifact tool with no store: the project would fail on first call.
    if let NodeKind::Agent { tools, .. } = &mut agent_of(&mut p).kind {
        tools.push(ToolRef {
            key: "art_load".into(),
            name: "Load Artifact".into(),
        });
    }
    for dest in [
        Destination::Export,
        Destination::ReusableNode,
        Destination::Template,
        Destination::Deploy,
    ] {
        let blockers = preflight(&p, dest, true);
        assert!(
            blockers.iter().any(|b| b.reason.contains("artifact store")),
            "{:?} should be blocked: {blockers:?}",
            dest
        );
    }
}

#[test]
fn a_reusable_node_needs_one_workflow_with_declared_channels() {
    let mut p = ready("node");
    assert!(preflight(&p, Destination::ReusableNode, true).is_empty());

    // Channels are its interface; without them nothing can map in or out.
    p.workflows.get_mut("main").unwrap().channels.clear();
    let b = preflight(&p, Destination::ReusableNode, true);
    assert!(
        b.iter().any(|x| x.reason.contains("declares no channels")),
        "{b:?}"
    );

    // And a team of several has no single thing to publish.
    let mut team = ready("node");
    team.workflows
        .insert("second".into(), WorkflowSchema::with_entry("second"));
    team.team.members.push(TeamMember {
        id: "m1".into(),
        label: "Second".into(),
        workflow: "second".into(),
        position: (0.0, 0.0),
    });
    let b = preflight(&team, Destination::ReusableNode, true);
    assert!(
        b.iter().any(|x| x.reason.contains("several members")),
        "{b:?}"
    );
}

#[test]
fn a_reusable_node_publishes_a_skill_document() {
    let files = produce(&ready("Lead Intake"), Destination::ReusableNode, true).expect("publishes");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "lead-intake.skill.md");
    assert!(files[0].contents.starts_with("---\n"), "frontmatter first");
}

#[test]
fn a_template_needs_a_name_and_a_description() {
    let mut p = ready("untitled");
    p.name = "untitled".into();
    p.description = String::new();
    let b = preflight(&p, Destination::Template, true);
    assert!(
        b.iter()
            .any(|x| x.reason.contains("name people can search")),
        "{b:?}"
    );
    assert!(
        b.iter().any(|x| x.reason.contains("needs a description")),
        "{b:?}"
    );
}

#[test]
fn a_template_carries_both_the_document_and_the_project() {
    // One format that is browsable *and* deployable — the 197 metadata-only
    // rows and the 26 graph-only templates were the two halves of this.
    let files = produce(&ready("Support Triage"), Destination::Template, true).expect("publishes");
    assert_eq!(files.len(), 2);
    assert!(files.iter().any(|f| f.path == "template.agent.md"));
    assert!(files.iter().any(|f| f.path == "template.json"));
    let json = &files
        .iter()
        .find(|f| f.path == "template.json")
        .unwrap()
        .contents;
    let back: ProjectSchema = serde_json::from_str(json).expect("the project round-trips");
    assert_eq!(back.name, "Support Triage");
}

#[test]
fn deploying_a_graph_project_without_a_toolchain_says_so_first() {
    let p = ready("graphy");
    let b = preflight(&p, Destination::Deploy, false);
    assert!(
        b.iter().any(|x| x.reason.contains("no Cargo toolchain")),
        "the constraint belongs before the attempt: {b:?}"
    );
    // The managed target has no such constraint.
    let mut managed = ready("managed");
    managed.runtime = RuntimeTarget::Managed;
    let b = preflight(&managed, Destination::Deploy, false);
    assert!(!b.iter().any(|x| x.reason.contains("toolchain")), "{b:?}");
}

#[test]
fn deploying_without_cases_is_blocked_with_the_reason() {
    let mut p = ready("untested");
    p.cases.clear();
    let b = preflight(&p, Destination::Deploy, true);
    assert!(
        b.iter()
            .any(|x| x.reason.contains("whether this still works")),
        "{b:?}"
    );
}

fn history() -> Vec<Deployment> {
    vec![
        Deployment {
            id: "3".into(),
            environment: "prod".into(),
            version: "1.3".into(),
            status: "live".into(),
            active: true,
        },
        Deployment {
            id: "2".into(),
            environment: "prod".into(),
            version: "1.2".into(),
            status: "superseded".into(),
            active: false,
        },
        Deployment {
            id: "1".into(),
            environment: "staging".into(),
            version: "1.4".into(),
            status: "live".into(),
            active: true,
        },
    ]
}

#[test]
fn promote_carries_the_active_version_forward() {
    let h = history();
    let d = promote(&h, "staging", "prod").expect("promotes");
    assert_eq!(d.version, "1.4");
    assert_eq!(d.environment, "prod");
    assert!(!d.active, "a promotion starts pending, not live");
}

#[test]
fn promote_refuses_the_cases_that_make_no_sense() {
    let h = history();
    assert!(
        promote(&h, "dev", "prod").is_err(),
        "dev has nothing active"
    );
    let e = promote(&h, "prod", "prod").expect_err("self-promotion");
    assert!(e.contains("into itself"), "{e}");
}

#[test]
fn rollback_returns_the_previous_version_not_the_active_one() {
    let h = history();
    let d = rollback(&h, "prod").expect("rolls back");
    assert_eq!(d.version, "1.2");
    // staging has only one version, so there is nothing to go back to.
    let e = rollback(&h, "staging").expect_err("nothing earlier");
    assert!(e.contains("no earlier version"), "{e}");
    let e = rollback(&h, "dev").expect_err("never deployed");
    assert!(e.contains("never been deployed"), "{e}");
}
