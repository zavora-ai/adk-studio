//! v1/v2 → v3 migration.
//!
//! Older projects keep agents in a project-level map and hold a single
//! `workflow` that is little more than a list of edges referencing those agent
//! keys. v3 puts nodes inside workflows and allows many workflows, so migration
//! folds the agent map and the edge list into one workflow, then wraps it in a
//! team of one.
//!
//! One-way and lossless for everything v3 can express. Design §1.

use crate::schema::*;
use serde::Deserialize;
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum MigrateError {
    #[error("not a project document: {0}")]
    Shape(#[from] serde_json::Error),
    #[error("project is already v{0}; migration is one-way")]
    AlreadyCurrent(String),
    #[error("legacy project contains fields the current importer cannot preserve: {0}")]
    Unsupported(String),
}

#[derive(Deserialize)]
struct LegacyProject {
    #[serde(default)]
    id: Option<Uuid>,
    #[serde(default)]
    version: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    settings: HashMap<String, serde_json::Value>,
    #[serde(default)]
    agents: HashMap<String, LegacyAgent>,
    #[serde(default)]
    tools: HashMap<String, LegacyTool>,
    #[serde(default, alias = "toolConfigs")]
    tool_configs: HashMap<String, serde_json::Value>,
    #[serde(default, rename = "actionNodes")]
    action_nodes: HashMap<String, serde_json::Value>,
    #[serde(default)]
    workflow: LegacyWorkflow,
    #[serde(default)]
    created_at: Option<serde_json::Value>,
    #[serde(default)]
    updated_at: Option<serde_json::Value>,
    #[serde(flatten)]
    extra: HashMap<String, serde_json::Value>,
}

#[derive(Deserialize, Default)]
struct LegacyAgent {
    #[serde(default = "legacy_llm", rename = "type")]
    agent_type: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    instruction: String,
    #[serde(default)]
    tools: Vec<String>,
    #[serde(default)]
    position: LegacyPos,
    #[serde(flatten)]
    extra: HashMap<String, serde_json::Value>,
}

fn legacy_llm() -> String {
    "llm".to_string()
}

#[derive(Deserialize, Default)]
struct LegacyTool {
    #[serde(default, rename = "type")]
    tool_type: String,
    #[serde(default)]
    config: serde_json::Value,
    #[serde(default)]
    description: String,
    #[serde(flatten)]
    extra: HashMap<String, serde_json::Value>,
}

#[derive(Deserialize, Default, Clone, Copy)]
struct LegacyPos {
    #[serde(default)]
    x: f32,
    #[serde(default)]
    y: f32,
}

#[derive(Deserialize, Default)]
struct LegacyWorkflow {
    #[serde(default, rename = "type")]
    workflow_type: String,
    #[serde(default)]
    edges: Vec<LegacyEdge>,
    #[serde(default)]
    conditions: Vec<serde_json::Value>,
    #[serde(flatten)]
    extra: HashMap<String, serde_json::Value>,
}

#[derive(Deserialize)]
struct LegacyEdge {
    from: String,
    to: String,
    #[serde(default)]
    condition: Option<String>,
    #[serde(default, rename = "fromPort")]
    from_port: Option<String>,
    #[serde(default, rename = "toPort")]
    to_port: Option<String>,
}

fn has_value(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(value) => *value,
        serde_json::Value::String(value) => !value.is_empty(),
        serde_json::Value::Array(value) => !value.is_empty(),
        serde_json::Value::Object(value) => !value.is_empty(),
        serde_json::Value::Number(_) => true,
    }
}

fn unsupported_features(legacy: &LegacyProject) -> Vec<String> {
    let mut unsupported = Vec::new();

    for (key, value) in &legacy.settings {
        if key != "default_model" && has_value(value) {
            unsupported.push(format!("settings.{key}"));
        }
    }

    for (key, agent) in &legacy.agents {
        if agent.agent_type != "llm" {
            unsupported.push(format!("agents.{key}.type={}", agent.agent_type));
        }
        for (field, value) in &agent.extra {
            if has_value(value) {
                unsupported.push(format!("agents.{key}.{field}"));
            }
        }
    }

    for (key, tool) in &legacy.tools {
        let supported_builtin = tool.tool_type == "builtin"
            && matches!(key.as_str(), "google_search" | "t_gsearch")
            && !has_value(&tool.config)
            && tool.extra.values().all(|value| !has_value(value));
        if !supported_builtin {
            unsupported.push(format!("tools.{key}"));
        }
        let _ = &tool.description;
    }

    if !legacy.tool_configs.is_empty() {
        unsupported.push("tool_configs".to_string());
    }
    if !legacy.action_nodes.is_empty() {
        unsupported.push("actionNodes".to_string());
    }
    if !legacy.workflow.conditions.is_empty() {
        unsupported.push("workflow.conditions".to_string());
    }
    for (index, edge) in legacy.workflow.edges.iter().enumerate() {
        if edge
            .condition
            .as_deref()
            .is_some_and(|value| !value.is_empty())
        {
            unsupported.push(format!("workflow.edges[{index}].condition"));
        }
        if edge
            .from_port
            .as_deref()
            .is_some_and(|value| !value.is_empty())
        {
            unsupported.push(format!("workflow.edges[{index}].fromPort"));
        }
        if edge
            .to_port
            .as_deref()
            .is_some_and(|value| !value.is_empty())
        {
            unsupported.push(format!("workflow.edges[{index}].toPort"));
        }
    }
    for (field, value) in &legacy.workflow.extra {
        if has_value(value) {
            unsupported.push(format!("workflow.{field}"));
        }
    }
    for (field, value) in &legacy.extra {
        if has_value(value) {
            unsupported.push(field.clone());
        }
    }

    unsupported.sort();
    unsupported.dedup();
    unsupported
}

/// Terminal ids differ between versions: v2 writes `START`/`END`, v3 uses
/// lowercase so they sit in the same namespace as generated node ids.
fn node_id(raw: &str) -> String {
    match raw {
        "START" => "start".to_string(),
        "END" => "end".to_string(),
        other => other.to_string(),
    }
}

/// Migrate a legacy project document into v3.
pub fn migrate(json: &str) -> Result<ProjectSchema, MigrateError> {
    let legacy: LegacyProject = serde_json::from_str(json)?;
    if legacy.version.starts_with('3') {
        return Err(MigrateError::AlreadyCurrent(legacy.version));
    }
    let unsupported = unsupported_features(&legacy);
    if !unsupported.is_empty() {
        return Err(MigrateError::Unsupported(unsupported.join(", ")));
    }

    // These are accepted source metadata but are intentionally not executable
    // project semantics. Keeping the fields explicit prevents them from being
    // mistaken for unknown data in the refusal above.
    let _ = (
        &legacy.created_at,
        &legacy.updated_at,
        &legacy.workflow.workflow_type,
    );

    let mut nodes = vec![
        NodeSchema {
            id: "start".into(),
            label: "START".into(),
            kind: NodeKind::Start,
            ports: Vec::new(),
            config: std::collections::BTreeMap::new(),
            position: (40.0, 210.0),
        },
        NodeSchema {
            id: "end".into(),
            label: "END".into(),
            kind: NodeKind::End,
            ports: Vec::new(),
            config: std::collections::BTreeMap::new(),
            position: (700.0, 210.0),
        },
    ];

    // Agent keys become node ids, so the edge list needs no rewriting beyond
    // the terminals.
    let mut keys: Vec<&String> = legacy.agents.keys().collect();
    keys.sort(); // deterministic node order regardless of map iteration
    for key in keys {
        let a = &legacy.agents[key];
        nodes.push(NodeSchema {
            id: key.clone(),
            label: key.clone(),
            kind: NodeKind::Agent {
                model: a.model.clone(),
                instruction: a.instruction.clone(),
                tools: a
                    .tools
                    .iter()
                    .map(|t| ToolRef {
                        key: t.clone(),
                        name: t.clone(),
                    })
                    .collect(),
            },
            ports: Vec::new(),
            config: std::collections::BTreeMap::new(),
            position: (a.position.x, a.position.y),
        });
    }

    let edges = legacy
        .workflow
        .edges
        .iter()
        .map(|e| EdgeSchema {
            from: node_id(&e.from),
            to: node_id(&e.to),
            channel: String::new(),
        })
        .collect();

    let label = if legacy.name.is_empty() {
        "workflow".to_string()
    } else {
        legacy.name.clone()
    };
    let workflow = WorkflowSchema {
        label: label.clone(),
        description: legacy.description.clone(),
        nodes,
        edges,
        channels: Vec::new(),
    };

    let mut workflows = HashMap::new();
    workflows.insert("main".to_string(), workflow);

    Ok(ProjectSchema {
        // A v1/v2 project named no provider; Gemini is what its code called.
        provider: crate::schema::Provider::Gemini,
        id: legacy.id.unwrap_or_else(Uuid::now_v7),
        version: SCHEMA_VERSION.to_string(),
        name: label.clone(),
        description: legacy.description,
        // A migrated project keeps the runtime it was built for. Its workflow
        // may well be graph-shaped, and silently retargeting it would change
        // what the project is.
        runtime: RuntimeTarget::Graph,
        team: TeamSchema::of_one(&label, "main"),
        workflows,
        services: ProjectServices::default(),
        cases: Vec::new(),
    })
}
