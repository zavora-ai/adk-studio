//! `studio_edit_project`: an agent changes the fields it names, and a refusal
//! tells it exactly what to correct.

use adk_studio::local_host::LocalHost;
use adk_studio::mcp::call_tool;
use adk_studio::store::{RevisionedProjectStore, WorkspaceScope};
use serde_json::{Value, json};
use uuid::Uuid;

async fn host_with_a_project() -> (LocalHost, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("adk-studio-edit-{}", Uuid::now_v7().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let host = LocalHost::open(&dir).await.unwrap();
    let bundle = adk_studio::cli::starter_bundle("Desk", "agent").unwrap();
    host.files
        .create_revisioned(WorkspaceScope::local(), Uuid::nil(), &bundle)
        .await
        .unwrap();
    (host, dir)
}

async fn document(host: &LocalHost) -> Value {
    call_tool(host, "studio_read_project", &json!({})).await.unwrap()["document"].clone()
}

#[tokio::test]
async fn an_edit_changes_the_named_fields_and_nothing_else() {
    let (host, dir) = host_with_a_project().await;
    let before = document(&host).await;
    let agent = before["agents"].as_object().unwrap().keys().next().unwrap().clone();
    let entrypoint = before["entrypoints"].as_object().unwrap().keys().next().unwrap().clone();

    let saved = call_tool(
        &host,
        "studio_edit_project",
        &json!({ "edits": [
            { "op": "set", "path": format!("/agents/{agent}/name"), "value": "Front desk" },
            { "op": "append", "path": "/evaluation_suites", "value": {
                "id": Uuid::now_v7(), "name": "Smoke", "entrypoint_id": entrypoint,
                "cases": [{
                    "id": Uuid::now_v7(), "name": "Greets", "input": { "text": "hello" },
                    "scripted": { "text": "Hello! How can I help?" },
                    "expected": { "contains_text": ["Hello"] }
                }]
            } },
        ] }),
    )
    .await
    .unwrap();
    assert_eq!(saved["project"]["revision"], 2);
    let codes = saved["findings"].as_array().unwrap().iter()
        .map(|finding| finding["code"].as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    assert!(!codes.contains(&"evaluation.suite_missing".to_string()), "{codes:?}");

    let mut expected = before.clone();
    let after = document(&host).await;
    expected["agents"][&agent]["name"] = json!("Front desk");
    expected["evaluation_suites"] = after["evaluation_suites"].clone();
    assert_eq!(after, expected, "only the named fields changed");
    // Criteria the case did not name were filled in, not required.
    assert_eq!(after["evaluation_suites"][0]["cases"][0]["expected"]["excludes_text"], json!([]));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_refused_edit_writes_nothing_and_names_what_to_correct() {
    let (host, dir) = host_with_a_project().await;
    let before = document(&host).await;
    let agent = before["agents"].as_object().unwrap().keys().next().unwrap().clone();

    // A path that is not there: the error lists what is.
    let missing = call_tool(
        &host,
        "studio_edit_project",
        &json!({ "edits": [{ "op": "set", "path": "/agents/nobody/name", "value": "x" }] }),
    )
    .await
    .unwrap_err();
    assert!(missing.starts_with("edit 1 at `/agents/nobody/name`: nothing named `nobody` under `/agents`"), "{missing}");
    assert!(missing.contains(&agent), "{missing}");

    // A value of the wrong shape: the error names the field, not just the type.
    let wrong = call_tool(
        &host,
        "studio_edit_project",
        &json!({ "edits": [{ "op": "set", "path": format!("/agents/{agent}/name"), "value": 7 }] }),
    )
    .await
    .unwrap_err();
    assert!(wrong.contains(&format!("at `agents.{agent}.name`")), "{wrong}");
    assert!(wrong.contains("Nothing was written"), "{wrong}");

    // An edit list that is not one says what one looks like.
    let shape = call_tool(&host, "studio_edit_project", &json!({ "edits": [{ "path": "/name" }] }))
        .await
        .unwrap_err();
    assert!(shape.contains("Each edit is"), "{shape}");

    // A stale revision is still a conflict when the caller names one.
    let stale = call_tool(
        &host,
        "studio_edit_project",
        &json!({ "expected_revision": 9, "edits": [{ "op": "set", "path": "/name", "value": "x" }] }),
    )
    .await;
    assert!(stale.is_err());

    assert_eq!(document(&host).await, before, "nothing was written");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn edits_and_documents_sent_as_strings_of_json_are_read() {
    let (host, dir) = host_with_a_project().await;
    let edits = json!([{ "op": "set", "path": "/description", "value": "Answers the desk" }]).to_string();
    let saved = call_tool(&host, "studio_edit_project", &json!({ "edits": edits })).await.unwrap();
    assert_eq!(saved["project"]["revision"], 2);

    let current = document(&host).await;
    let written = call_tool(
        &host,
        "studio_write_project",
        &json!({ "expected_revision": 2, "document": current.to_string() }),
    )
    .await
    .unwrap();
    assert_eq!(written["project"]["revision"], 3);

    let mut broken = current.clone();
    broken["entrypoints"] = json!("none");
    let refused = call_tool(
        &host,
        "studio_write_project",
        &json!({ "expected_revision": 3, "document": broken }),
    )
    .await
    .unwrap_err();
    assert!(refused.contains("at `entrypoints`"), "{refused}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Tests can be run again after an edit that changes only the tests, or only
/// something the tests do not touch. Both reuse evidence recorded at an
/// earlier revision, which used to be refused as "no project with that id".
#[tokio::test]
#[ignore = "builds and runs a real generated target"]
async fn tests_run_again_after_edits_that_reuse_earlier_evidence() {
    let (host, dir) = host_with_a_project().await;
    let run = |host: LocalHost| async move {
        let loaded = adk_studio::cli::resolve(&host, None).await.unwrap();
        adk_studio::test_run::run_tests(&host, &loaded).await
    };
    let first = run(host.clone()).await;
    assert_eq!(first.totals.passed, 1, "{:?}", first.suites[0].error);

    // Only the test changes: the snapshot is the earlier one.
    call_tool(
        &host,
        "studio_edit_project",
        &json!({ "edits": [{ "op": "set", "path": "/evaluation_suites/0/cases/0/expected/contains_text", "value": ["refund"] }] }),
    )
    .await
    .unwrap();
    let second = run(host.clone()).await;
    assert_eq!(second.suites[0].error, None);
    assert_eq!(second.totals.failed, 1);
    assert_eq!(second.suites[0].cases[0].reasons, vec!["The reply does not contain \"refund\".".to_string()]);
    assert!(second.failed());

    // Only something else changes: the suite version is the earlier one.
    call_tool(
        &host,
        "studio_edit_project",
        &json!({ "edits": [{ "op": "set", "path": "/description", "value": "Edited" }] }),
    )
    .await
    .unwrap();
    let third = run(host.clone()).await;
    assert_eq!(third.suites[0].error, None);
    assert_eq!(third.totals.failed, 1);

    let answer = call_tool(&host, "studio_run_tests", &json!({})).await.unwrap();
    assert_eq!(answer["summary"], "1 failed");
    let _ = std::fs::remove_dir_all(dir);
}

/// The Tests panel edits a few fields of a case; everything else a case holds
/// in the file survives the save.
#[test]
fn editing_tests_through_the_authoring_contract_keeps_what_it_does_not_show() {
    use adk_studio_core::CanonicalAuthoringProject;
    let mut bundle = adk_studio::cli::starter_bundle("Desk", "agent").unwrap();
    let tool = Uuid::now_v7();
    {
        let suite = &mut bundle.project.evaluation_suites[0];
        suite.tags.insert("smoke".into());
        let case = &mut suite.cases[0];
        case.metadata.insert("owner".into(), json!("support"));
        case.expected.forbidden_tools.insert(tool);
        case.input = json!({ "text": "Hello", "locale": "en" });
    }
    let mut authoring = CanonicalAuthoringProject::from_bundle(&bundle).unwrap();
    let tests = authoring.tests.as_mut().unwrap();
    assert_eq!(tests[0].cases[0].input, "Hello");
    assert!(tests[0].cases[0].more_in_file);
    tests[0].cases[0].name = "Greets politely".into();
    tests[0].cases[0].contains = vec!["Hello".into()];
    let mut added = tests[0].cases[0].clone();
    added.id = Uuid::now_v7();
    added.input = "Where is my refund?".into();
    added.reply = None;
    tests[0].cases.push(added);

    let mut edited = bundle.clone();
    authoring.apply_to(&mut edited).unwrap();
    let suite = &edited.project.evaluation_suites[0];
    assert!(suite.tags.contains("smoke"));
    let case = &suite.cases[0];
    assert_eq!(case.name, "Greets politely");
    assert_eq!(case.expected.contains_text, vec!["Hello".to_string()]);
    assert!(case.expected.forbidden_tools.contains(&tool));
    assert_eq!(case.metadata["owner"], json!("support"));
    assert_eq!(case.input, json!({ "text": "Hello", "locale": "en" }), "an input nobody retyped keeps its shape");
    assert_eq!(suite.cases[1].input, json!({ "text": "Where is my refund?" }));
    assert!(suite.cases[1].scripted.is_none());

    // A save that does not mention tests leaves them alone.
    authoring.tests = None;
    let mut untouched = edited.clone();
    authoring.apply_to(&mut untouched).unwrap();
    assert_eq!(untouched.project.evaluation_suites, edited.project.evaluation_suites);

    // Removing the entrypoint removes its tests; a suite for a missing one is refused.
    let mut orphan = CanonicalAuthoringProject::from_bundle(&edited).unwrap();
    orphan.entrypoints.clear();
    let mut without = edited.clone();
    orphan.apply_to(&mut without).unwrap();
    assert!(without.project.evaluation_suites.is_empty());
}
