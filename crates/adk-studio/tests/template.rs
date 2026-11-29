//! One template format, carrying both a graph and catalog metadata. The two
//! halves v2 kept in separate, disjoint systems. Requirement 1.4.

use adk_studio::codegen::generate;
use adk_studio::template::*;

#[test]
fn every_builtin_template_declares_its_metadata() {
    for t in builtin() {
        assert!(!t.name.is_empty(), "{} has no name", t.id);
        assert!(!t.description.is_empty(), "{} has no description", t.id);
        assert!(!t.vertical.is_empty(), "{} has no vertical", t.id);
    }
}

#[test]
fn a_template_with_a_graph_produces_a_project_that_generates() {
    for t in builtin().into_iter().filter(Template::deployable) {
        let p = t.project.clone().expect("deployable");
        generate(&p).unwrap_or_else(|e| panic!("`{}` should generate: {e}", t.id));
    }
}

/// The honest half of the merge: a catalog entry without a graph says so.
#[test]
fn a_catalog_entry_without_a_graph_is_browsable_but_not_deployable() {
    let stub = builtin()
        .into_iter()
        .find(|t| t.project.is_none())
        .expect("one stub exists");
    // It still carries everything the catalog needs to show it.
    assert!(!stub.description.is_empty());
    assert!(!stub.vertical.is_empty());
    let why = stub.unavailable(&[]).expect("unavailable");
    assert!(why.contains("no workflow yet"), "{why}");
    assert!(
        why.contains("read but not deployed"),
        "says what it can still do: {why}"
    );
}

#[test]
fn a_template_needing_a_capability_the_plan_lacks_says_so_before_it_is_opened() {
    let t = builtin()
        .into_iter()
        .find(|t| !t.needs.capabilities.is_empty())
        .expect("one exists");
    let missing = t.missing_capabilities(&[]);
    assert!(!missing.is_empty(), "{:?}", t.needs);
    let why = t
        .unavailable(&[])
        .expect("unavailable without the capability");
    // This one is also a stub, so the graph reason wins — check the capability
    // path directly on a deployable template instead.
    assert!(!why.is_empty());

    let mut deployable = builtin()
        .into_iter()
        .find(|t| t.deployable())
        .expect("one exists");
    deployable.needs.capabilities = vec!["custom_code".into()];
    let why = deployable.unavailable(&[]).expect("plan lacks it");
    assert!(why.contains("custom_code"), "{why}");
    assert!(
        deployable
            .unavailable(&["custom_code".to_string()])
            .is_none(),
        "granted, so available"
    );
}

#[test]
fn a_template_arrives_with_the_service_it_needs_configured() {
    // The retrieval template declares rag, so the project is not handed over in
    // a state where its retriever fails on first call.
    let t = builtin()
        .into_iter()
        .find(|t| t.id == "retrieval_assistant")
        .expect("exists");
    assert!(t.needs.services.contains(&"rag".to_string()));
    let p = t.project.clone().expect("has a graph");
    assert!(
        p.services.rag.is_some(),
        "the service is configured, not just declared"
    );
    let why = t
        .unavailable(&[])
        .expect("its native RAG emitter is not implemented");
    assert!(why.contains("mem_rag"), "{why}");
    assert!(
        generate(&p).is_err(),
        "unsupported retrieval must not silently become another tool"
    );
}

#[test]
fn preserved_templates_with_unsupported_tools_are_not_advertised_as_runnable() {
    for id in ["lead_intake", "retrieval_assistant"] {
        let t = builtin().into_iter().find(|t| t.id == id).expect("exists");
        assert!(
            t.project.is_some(),
            "the source graph remains available for migration"
        );
        assert!(!t.deployable(), "{id} must not claim runtime support");
        assert!(
            t.unavailable(&[])
                .expect("blocked")
                .contains("no native Rust emitter")
        );
    }
}

#[test]
fn templates_ship_with_verification_cases() {
    // A template whose first experience includes running tests is the point of
    // carrying cases in the project.
    let t = builtin()
        .into_iter()
        .find(|t| t.id == "lead_intake")
        .expect("exists");
    let p = t.project.expect("has a graph");
    assert!(
        !p.cases.is_empty(),
        "a template should demonstrate verification"
    );
}

#[test]
fn a_template_round_trips_through_json() {
    let all = builtin();
    let json = serde_json::to_string(&all).expect("serialises");
    let back: Vec<Template> = serde_json::from_str(&json).expect("deserialises");
    assert_eq!(back.len(), all.len());
    assert_eq!(
        back.iter().filter(|t| t.deployable()).count(),
        all.iter().filter(|t| t.deployable()).count()
    );
}
