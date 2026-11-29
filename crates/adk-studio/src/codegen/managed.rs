//! Managed emission: a project becomes a `ManagedAgentDef` document.
//!
//! No Rust, no Cargo, no toolchain — which is why this path works in the hosted
//! product where `RUNTIME_BUILDS_ENABLED=false` and the image carries no
//! compiler. Requirement 2.2, task C5.

use crate::runtime::{Obstacle, plan_managed};
use crate::schema::{ProjectSchema, ToolRef};
use serde_json::{Map, Value, json};

/// Map a tool onto a `ToolConfig` variant.
///
/// `adk_managed::types::ToolConfig` has five server-side built-ins plus
/// `Custom`. Anything without a built-in equivalent becomes `Custom` with a
/// declared input schema rather than being silently dropped.
fn tool_config(t: &ToolRef) -> Value {
    match t.key.as_str() {
        "t_bash" => json!({ "type": "bash" }),
        "t_fs" => json!({ "type": "filesystem" }),
        "t_wsearch" | "t_gsearch" => json!({ "type": "web_search" }),
        "t_fetch" | "t_url" => json!({ "type": "web_fetch" }),
        "t_code" => json!({ "type": "code_execution" }),
        _ => json!({
            "type": "custom",
            "name": t.key,
            "description": t.name,
            "input_schema": { "type": "object", "properties": {} }
        }),
    }
}

/// Emit the managed agent document, or every reason it cannot be emitted.
pub fn emit(p: &ProjectSchema) -> Result<String, Vec<Obstacle>> {
    let plan = plan_managed(p)?;

    // Pull the tools off the single agent the plan identified.
    let key = p.primary_workflow().unwrap_or("main");
    let tools: Vec<Value> = p
        .workflows
        .get(key)
        .into_iter()
        .flat_map(|w| w.nodes.iter())
        .filter_map(|n| match &n.kind {
            crate::schema::NodeKind::Agent { tools, .. } => Some(tools),
            _ => None,
        })
        .flatten()
        .map(tool_config)
        .collect();

    let mut doc = Map::new();
    doc.insert("name".into(), json!(plan.name));
    doc.insert("model".into(), json!(plan.model));
    if !plan.system.is_empty() {
        doc.insert("system".into(), json!(plan.system));
    }
    if !p.description.is_empty() {
        doc.insert("description".into(), json!(p.description));
    }
    if !tools.is_empty() {
        doc.insert("tools".into(), json!(tools));
    }
    // Studio does not yet author per-tool permissions, and emitting a policy
    // the user never set would be inventing governance.
    Ok(serde_json::to_string_pretty(&Value::Object(doc)).expect("json"))
}
