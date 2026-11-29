//! Tool servers across the surfaces: the readable document, the probe over
//! HTTP, and the MCP tool a coding agent or the builder calls.
//!
//! The server under test is Studio's own `adk-studio mcp`: a real stdio MCP
//! server that needs nothing installed.

use adk_studio::local_host::LocalHost;
use adk_studio::store::{RevisionedProjectStore, WorkspaceScope};
use adk_studio_core::{CanonicalAuthoringProject, ToolsetSpec};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

const STUDIO: &str = env!("CARGO_BIN_EXE_adk-studio");

fn scratch() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("adk-studio-tools-{}", Uuid::now_v7().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A workspace holding the `tools` example, its server swapped for Studio's.
async fn host_with_a_tool_server(command: &str) -> (LocalHost, std::path::PathBuf, Uuid) {
    let dir = scratch();
    let host = LocalHost::open(&dir).await.unwrap();
    let mut bundle = adk_studio::cli::starter_bundle("Desk", "tools").unwrap();
    for toolset in bundle.project.toolsets.values_mut() {
        toolset.spec = ToolsetSpec::Mcp {
            command: command.into(),
            arguments: vec!["--dir".into(), dir.display().to_string(), "mcp".into()],
            credentials: vec![],
        };
    }
    let loaded = host
        .files
        .create_revisioned(WorkspaceScope::local(), Uuid::nil(), &bundle)
        .await
        .unwrap();
    (host, dir, loaded.metadata.id)
}

#[tokio::test]
async fn the_tools_example_is_a_valid_project_the_canvas_can_open() {
    let bundle = adk_studio::cli::starter_bundle("Desk", "tools").unwrap();
    let errors: Vec<_> = adk_studio::findings::check_bundle(&bundle)
        .into_iter()
        .filter(|finding| finding.severity == adk_studio::findings::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let authoring = CanonicalAuthoringProject::from_bundle(&bundle).unwrap();
    assert_eq!(authoring.toolsets.len(), 1);
    assert_eq!(authoring.agents[0].toolsets, vec![authoring.toolsets[0].id]);
    assert!(
        adk_studio::cli::starter_bundle("Desk", "agent")
            .unwrap()
            .project
            .toolsets
            .is_empty(),
        "the plain agent start stays plain"
    );
}

#[tokio::test]
async fn the_readable_document_lists_tool_servers_and_who_uses_them() {
    let (host, dir, _) = host_with_a_tool_server(STUDIO).await;
    let described = adk_studio::mcp::call_tool(&host, "studio_describe_project", &json!({}))
        .await
        .unwrap();
    let text = described["description"].as_str().unwrap();
    assert!(text.contains("tools: Files"), "{text}");
    assert!(text.contains("## Files · tool server"), "{text}");
    assert!(text.contains("key: files"), "{text}");
    assert!(text.contains("used by: Assistant"), "{text}");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn the_readable_document_lists_workflow_steps_and_routes() {
    let dir = scratch();
    let host = LocalHost::open(&dir).await.unwrap();
    let bundle = adk_studio::cli::starter_bundle("Desk", "graph").unwrap();
    host.files
        .create_revisioned(WorkspaceScope::local(), Uuid::nil(), &bundle)
        .await
        .unwrap();
    let described = adk_studio::mcp::call_tool(&host, "studio_describe_project", &json!({}))
        .await
        .unwrap();
    let text = described["description"].as_str().unwrap();
    assert!(text.contains("## Support triage · workflow"), "{text}");
    assert!(text.contains("start: triage"), "{text}");
    assert!(text.contains("- triage (agent Triage) -> route"), "{text}");
    assert!(
        text.contains("- route (pass) -> by text in triage (billing -> billing; default -> support)"),
        "{text}"
    );
    assert!(text.contains("- billing (agent Billing) -> end"), "{text}");
    assert!(text.contains("runs: workflow Support triage"), "{text}");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn the_readable_document_lists_a_team_and_who_it_reaches() {
    let dir = scratch();
    let host = LocalHost::open(&dir).await.unwrap();
    let bundle = adk_studio::cli::starter_bundle("Desk", "supervisor").unwrap();
    host.files
        .create_revisioned(WorkspaceScope::local(), Uuid::nil(), &bundle)
        .await
        .unwrap();
    let described = adk_studio::mcp::call_tool(&host, "studio_describe_project", &json!({}))
        .await
        .unwrap();
    let text = described["description"].as_str().unwrap();
    assert!(text.contains("## Support desk · team"), "{text}");
    assert!(text.contains("supervisor (delegate), coordinator: Lead"), "{text}");
    assert!(
        text.contains("- Billing (billing specialist) runs agent Billing; Lead delegates"),
        "{text}"
    );
    assert!(text.contains("runs: team Support desk"), "{text}");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn testing_a_tool_server_lists_its_real_tools() {
    let (host, dir, _) = host_with_a_tool_server(STUDIO).await;
    for wanted in ["files", "Files"] {
        let answer = adk_studio::mcp::call_tool(
            &host,
            "studio_test_tool_server",
            &json!({ "toolset": wanted }),
        )
        .await
        .unwrap();
        assert_eq!(answer["ok"], true, "{answer:#}");
        assert_eq!(answer["toolset"]["key"], "files");
        assert!(answer["server"].as_str().unwrap().starts_with("adk-studio"));
        let names: Vec<&str> = answer["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"studio_workspace"), "{names:?}");
        assert!(
            answer["tools"][0]["description"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
    }
    let missing = adk_studio::mcp::call_tool(
        &host,
        "studio_test_tool_server",
        &json!({ "toolset": "crm" }),
    )
    .await
    .unwrap_err();
    assert!(missing.contains("the project has: files"), "{missing}");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_server_that_cannot_start_is_an_answer_not_a_failure() {
    let (host, dir, _) = host_with_a_tool_server("adk-studio-no-such-tool-server").await;
    let answer = adk_studio::mcp::call_tool(
        &host,
        "studio_test_tool_server",
        &json!({ "toolset": "files" }),
    )
    .await
    .unwrap();
    assert_eq!(answer["ok"], false);
    assert_eq!(answer["code"], "tool_server_not_started");
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("no such program")
    );
    let _ = std::fs::remove_dir_all(dir);
}

async fn post(host: &LocalHost, path: &str, body: Value) -> (StatusCode, Value) {
    let response = host
        .router()
        .oneshot(
            Request::post(path)
                .header("host", "127.0.0.1:8788")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn the_probe_route_answers_for_a_server_that_is_not_saved_yet() {
    let dir = scratch();
    let host = LocalHost::open(&dir).await.unwrap();
    let (status, answer) = post(
        &host,
        "/api/v1/studio/toolsets/probe",
        json!({ "command": STUDIO, "arguments": ["--dir", dir.display().to_string(), "mcp"] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["ok"], true, "{answer:#}");
    assert!(
        answer["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "studio_check")
    );
    assert_eq!(answer["missing_credentials"], json!([]));

    let (status, answer) = post(
        &host,
        "/api/v1/studio/toolsets/probe",
        json!({ "command": "  ", "arguments": [] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["ok"], false);
    assert_eq!(answer["code"], "tool_server_command_empty");

    // A slot with no value on this machine is reported, and the server is
    // still asked.
    let (_, answer) = post(
        &host,
        "/api/v1/studio/toolsets/probe",
        json!({
            "command": STUDIO,
            "arguments": ["--dir", dir.display().to_string(), "mcp"],
            "credentials": ["adk_studio_test_slot_nobody_sets"],
        }),
    )
    .await;
    assert_eq!(answer["ok"], true);
    assert_eq!(
        answer["missing_credentials"],
        json!(["adk_studio_test_slot_nobody_sets"])
    );
    let _ = std::fs::remove_dir_all(dir);
}
