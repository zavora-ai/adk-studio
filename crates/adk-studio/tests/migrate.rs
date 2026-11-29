//! Migration is tested against the real checked-in v2 projects, not a fixture
//! written to match the parser. Design §11.

use adk_studio::migrate::{MigrateError, migrate};
use adk_studio::schema::*;

const CHATBOT: &str = include_str!("../../adk-studio-core/tests/fixtures/v1_chatbot.json");
const SEQUENTIAL: &str = include_str!("../../adk-studio-core/tests/fixtures/v1_sequential.json");

#[test]
fn the_real_chatbot_project_migrates() {
    let p = migrate(CHATBOT).expect("chatbot migrates");

    assert_eq!(p.version, SCHEMA_VERSION);
    assert_eq!(p.name, "Simple Chatbot");
    // A singular workflow becomes a team of one that adds no orchestration.
    assert!(p.team.is_trivial());
    assert_eq!(p.workflows.len(), 1);

    let wf = p.workflows.get("main").expect("main");
    // The project-level agent map became nodes inside the workflow.
    assert_eq!(wf.agents().count(), 1, "one agent carried over");
    let agent = wf.agents().next().unwrap();
    assert_eq!(agent.id, "assistant");
    match &agent.kind {
        NodeKind::Agent {
            model, instruction, ..
        } => {
            assert!(model.starts_with("gemini"), "model preserved: {model}");
            assert!(
                instruction.contains("helpful assistant"),
                "instruction preserved"
            );
        }
        other => panic!("expected an agent, got {other:?}"),
    }
}

#[test]
fn terminals_are_renamed_so_edges_still_resolve() {
    let p = migrate(CHATBOT).expect("migrates");
    let wf = p.workflows.get("main").unwrap();

    // v2 writes START/END; v3 uses lowercase ids. If the rename missed the
    // edges, every node would come out unreachable.
    assert!(
        wf.edges
            .iter()
            .any(|e| e.from == "start" && e.to == "assistant")
    );
    assert!(
        wf.edges
            .iter()
            .any(|e| e.from == "assistant" && e.to == "end")
    );
    assert!(
        wf.unreachable().is_empty(),
        "nothing should be orphaned after migration, got {:?}",
        wf.unreachable()
    );
}

#[test]
fn the_real_sequential_project_migrates_with_every_agent() {
    let p = migrate(SEQUENTIAL).expect("sequential migrates");
    let wf = p.workflows.get("main").unwrap();

    assert!(
        wf.agents().count() >= 2,
        "a sequential project has several agents"
    );
    assert!(
        wf.unreachable().is_empty(),
        "orphaned after migration: {:?}",
        wf.unreachable()
    );
}

#[test]
fn a_migrated_project_keeps_the_runtime_it_was_built_for() {
    // Silently retargeting a graph-shaped project to the managed runtime would
    // change what the project is.
    let p = migrate(CHATBOT).expect("migrates");
    assert_eq!(p.runtime, RuntimeTarget::Graph);
}

#[test]
fn node_order_is_deterministic() {
    // Agents come from a HashMap, so without sorting the emitted node order
    // would vary between runs and so would generated code.
    let a = migrate(SEQUENTIAL).expect("first");
    let b = migrate(SEQUENTIAL).expect("second");
    let ids = |p: &ProjectSchema| -> Vec<String> {
        p.workflows["main"]
            .nodes
            .iter()
            .map(|n| n.id.clone())
            .collect()
    };
    assert_eq!(ids(&a), ids(&b));
}

#[test]
fn migration_is_one_way() {
    let v3 = serde_json::to_string(&ProjectSchema::new("already current")).unwrap();
    match migrate(&v3) {
        Err(MigrateError::AlreadyCurrent(v)) => assert!(v.starts_with('3')),
        other => panic!("expected AlreadyCurrent, got {other:?}"),
    }
}

#[test]
fn a_migrated_project_still_round_trips() {
    let p = migrate(CHATBOT).expect("migrates");
    let json = serde_json::to_string(&p).unwrap();
    let back: ProjectSchema = serde_json::from_str(&json).expect("v3 round trip");
    assert_eq!(
        back.workflows["main"].nodes.len(),
        p.workflows["main"].nodes.len()
    );
}
