//! `studio_talk`: what an agent is told when a conversation cannot start.
//! The conversation itself needs a built target and is exercised by the
//! ignored protocol tests and by `adk-studio run`.

use adk_studio::local_host::LocalHost;
use adk_studio::mcp::call_tool;
use adk_studio::store::{RevisionedProjectStore, WorkspaceScope};
use serde_json::json;
use uuid::Uuid;

async fn host_with(start: &str) -> (LocalHost, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("adk-studio-talk-{}", Uuid::now_v7().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let host = LocalHost::open(&dir).await.unwrap();
    let bundle = adk_studio::cli::starter_bundle("Desk", start).unwrap();
    host.files
        .create_revisioned(WorkspaceScope::local(), Uuid::nil(), &bundle)
        .await
        .unwrap();
    (host, dir)
}

#[tokio::test]
async fn a_conversation_that_cannot_start_says_why() {
    let (host, dir) = host_with("agent").await;
    let talk = |arguments| {
        let host = host.clone();
        async move { call_tool(&host, "studio_talk", &arguments).await.unwrap_err() }
    };
    assert_eq!(
        talk(json!({ "message": "  " })).await,
        "`message` is empty: say something to the agent"
    );
    assert_eq!(
        talk(json!({ "message": "hi", "entrypoint": "nope" })).await,
        "no entrypoint `nope` in this project (it has: chat)"
    );
    assert_eq!(
        talk(json!({ "message": "hi", "run_id": "not-an-id" })).await,
        "`run_id` is not a run id: pass the one a previous reply returned"
    );
    assert_eq!(
        talk(json!({ "decision": { "call_id": "c1", "allow": true } })).await,
        "a `decision` answers a held tool call, so it needs the `run_id` that is holding it"
    );
    assert_eq!(
        talk(json!({ "message": "hi", "run_id": Uuid::now_v7(), "decision": { "allow": true } })).await,
        "`decision.call_id` is required: use the one in `held`"
    );
    let gone = Uuid::now_v7();
    let unknown = talk(json!({ "message": "hi", "run_id": gone })).await;
    assert!(unknown.starts_with(&format!("no open conversation `{gone}`")), "{unknown}");
    assert!(unknown.contains("Leave run_id out"), "{unknown}");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_project_with_nothing_to_talk_to_says_so() {
    let (host, dir) = host_with("blank").await;
    let refused = call_tool(&host, "studio_talk", &json!({ "message": "hi" })).await.unwrap_err();
    assert!(refused.contains("no entrypoint"), "{refused}");
    assert!(refused.contains("Add a trigger"), "{refused}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_tool_is_listed_with_its_cost_spelled_out() {
    let tools = adk_studio::mcp::tools();
    let talk = tools
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "studio_talk")
        .expect("studio_talk is listed");
    let description = talk["description"].as_str().unwrap();
    assert!(description.contains("costs tokens"));
    assert!(description.contains("scripted"));
    // A decision on a held tool call is sent without a message.
    assert!(talk["inputSchema"]["required"].is_null());
    assert!(description.contains("held"));
    assert_eq!(
        talk["inputSchema"]["properties"]["decision"]["required"],
        json!(["call_id", "allow"])
    );
}
