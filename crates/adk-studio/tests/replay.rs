//! `studio_replay`: what an agent is told when a conversation cannot be
//! replayed. The replay itself needs a built target; it is exercised by hand
//! and by `adk-studio replay` against real runs.

use adk_studio::local_host::LocalHost;
use adk_studio::mcp::call_tool;
use serde_json::json;
use uuid::Uuid;

#[tokio::test]
async fn a_replay_that_cannot_happen_says_why() {
    let dir = std::env::temp_dir().join(format!("adk-studio-replay-{}", Uuid::now_v7().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let host = LocalHost::open(&dir).await.unwrap();
    assert_eq!(
        call_tool(&host, "studio_replay", &json!({ "run_id": "nope" })).await.unwrap_err(),
        "`run_id` must be a run's id"
    );
    let missing = Uuid::now_v7();
    let refused = call_tool(&host, "studio_replay", &json!({ "run_id": missing })).await.unwrap_err();
    assert_eq!(refused, format!("no run `{missing}` in this workspace's history"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_tool_is_listed_and_says_what_it_costs() {
    let tools = adk_studio::mcp::tools();
    let replay = tools
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "studio_replay")
        .expect("studio_replay is listed");
    let description = replay["description"].as_str().unwrap();
    assert!(description.contains("costs tokens"));
    assert!(description.contains("declined"));
    assert_eq!(replay["inputSchema"]["required"], json!(["run_id"]));
}
