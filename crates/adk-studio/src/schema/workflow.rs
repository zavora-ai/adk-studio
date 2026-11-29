//! The workflow plane. Edges here mean "then" — data flows and order matters.

use super::services::ServiceKind;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Which side of a subgraph boundary a channel sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortSide {
    In,
    Out,
}

/// A subgraph channel mapping. `adk-graph` checks these when the parent
/// compiles and reports `SubgraphChannelMismatch` naming the channel and the
/// side, so Studio can report the same thing while the user is still wiring.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Port {
    pub side: PortSide,
    /// Channel name on the parent graph.
    pub parent: String,
    /// Channel name inside the child graph.
    pub child: String,
}

/// A tool attached to an agent, carrying the palette key so its service
/// requirement stays recoverable. v2 stored only a display-derived slug, which
/// lost that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolRef {
    pub key: String,
    pub name: String,
}

impl ToolRef {
    /// The project service this tool needs, if any.
    pub fn requires(&self) -> Option<ServiceKind> {
        match self.key.as_str() {
            "art_load" | "art_save" => Some(ServiceKind::Artifact),
            "mem_rag" => Some(ServiceKind::Rag),
            "mem_sem" => Some(ServiceKind::Memory),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NodeKind {
    Start,
    End,
    /// An entry point — webhook, cron, or manual.
    Trigger {
        mode: String,
    },
    /// An LLM agent.
    Agent {
        model: String,
        instruction: String,
        tools: Vec<ToolRef>,
    },
    /// One of the 14 carried-over action types, keyed by its type name.
    Action {
        action: String,
    },
    /// Another workflow compiled into this one. Channel-checked.
    Subgraph {
        workflow: String,
    },
    /// A deployed managed agent called over `/managed/v1`. An RPC, not an
    /// embedded agent — the callee owns its own tools, vault and permissions.
    Remote {
        agent: String,
        environment: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeSchema {
    pub id: String,
    pub label: String,
    #[serde(flatten)]
    pub kind: NodeKind,
    #[serde(default)]
    pub ports: Vec<Port>,
    /// Per-node configuration, keyed by the field schema the UI declares.
    ///
    /// Deliberately a flat string map rather than a variant per action type:
    /// v2 spent 8,729 lines on fourteen bespoke panels and the field sets drifted
    /// apart. One shape means a field cannot exist in a panel and nowhere in the
    /// project. `BTreeMap` so serialisation is stable and diffs are readable.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub config: BTreeMap<String, String>,
    #[serde(default)]
    pub position: (f32, f32),
}

impl NodeSchema {
    /// A configured value, if set and non-empty.
    pub fn setting(&self, key: &str) -> Option<&str> {
        self.config
            .get(key)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeSchema {
    pub from: String,
    pub to: String,
    /// The channel carried, if the upstream node declares an output.
    #[serde(default)]
    pub channel: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowSchema {
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub nodes: Vec<NodeSchema>,
    #[serde(default)]
    pub edges: Vec<EdgeSchema>,
    /// Channels this workflow exposes across a subgraph boundary. Known before
    /// anything runs, which is what makes the mismatch a compile-time error.
    #[serde(default)]
    pub channels: Vec<String>,
}

impl WorkflowSchema {
    /// A workflow that arrives connected: START → Manual → Agent → END.
    ///
    /// Not just an entry point. A blank canvas is the worst thing to hand
    /// someone, and so is a canvas holding three disconnected boxes — the first
    /// thing anyone does is wire them, so it arrives wired. It also means the
    /// guide's "add an agent" step is already satisfied and the shape is
    /// runnable from the first moment.
    pub fn with_entry(label: impl Into<String>) -> Self {
        let term = |id: &str, name: &str, kind: NodeKind, x: f32| NodeSchema {
            id: id.into(),
            label: name.into(),
            kind,
            ports: Vec::new(),
            config: BTreeMap::new(),
            position: (x, 218.0),
        };
        Self {
            label: label.into(),
            description: String::new(),
            nodes: vec![
                term("start", "START", NodeKind::Start, 40.0),
                term(
                    "entry",
                    "Manual",
                    NodeKind::Trigger {
                        mode: "manual".into(),
                    },
                    160.0,
                ),
                NodeSchema {
                    id: "agent".into(),
                    label: "Agent".into(),
                    kind: NodeKind::Agent {
                        model: "gemini-2.5-flash".into(),
                        instruction: String::new(),
                        tools: Vec::new(),
                    },
                    ports: Vec::new(),
                    config: BTreeMap::new(),
                    position: (410.0, 210.0),
                },
                term("end", "END", NodeKind::End, 680.0),
            ],
            edges: vec![
                EdgeSchema {
                    from: "start".into(),
                    to: "entry".into(),
                    channel: String::new(),
                },
                EdgeSchema {
                    from: "entry".into(),
                    to: "agent".into(),
                    channel: "input".into(),
                },
                EdgeSchema {
                    from: "agent".into(),
                    to: "end".into(),
                    channel: "output".into(),
                },
            ],
            channels: vec!["input".into(), "output".into()],
        }
    }

    pub fn agents(&self) -> impl Iterator<Item = &NodeSchema> {
        self.nodes
            .iter()
            .filter(|n| matches!(n.kind, NodeKind::Agent { .. }))
    }

    /// Nodes with no path from START. A node nothing reaches will never run.
    pub fn unreachable(&self) -> Vec<&str> {
        let mut reached = vec!["start"];
        let mut grew = true;
        while grew {
            grew = false;
            for e in &self.edges {
                if reached.contains(&e.from.as_str()) && !reached.contains(&e.to.as_str()) {
                    reached.push(&e.to);
                    grew = true;
                }
            }
        }
        self.nodes
            .iter()
            .filter(|n| !matches!(n.kind, NodeKind::Start))
            .map(|n| n.id.as_str())
            .filter(|id| !reached.contains(id))
            .collect()
    }
}
