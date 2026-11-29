//! Presentation-only state kept outside executable project semantics.

use crate::{JsonValue, SchemaVersion};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Presentation document whose checksum changes independently from execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectLayoutDocument {
    pub schema_version: SchemaVersion,
    pub project_id: Uuid,
    pub canvases: BTreeMap<Uuid, CanvasLayout>,
    pub editor: EditorLayout,
    pub extensions: BTreeMap<String, JsonValue>,
}

/// Layout for one workflow or team canvas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct CanvasLayout {
    pub nodes: BTreeMap<Uuid, NodeLayout>,
    pub viewport: Viewport,
    pub groups: BTreeMap<Uuid, GroupLayout>,
}

/// Presentation coordinates and collapsed state for one entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeLayout {
    pub x: f64,
    pub y: f64,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub collapsed: bool,
}

/// Canvas viewport state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
        }
    }
}

/// Visual grouping that has no execution meaning.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupLayout {
    pub name: String,
    pub members: Vec<Uuid>,
    pub color: Option<String>,
}

/// Editor tabs and selection state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct EditorLayout {
    pub active_canvas: Option<Uuid>,
    pub selected_entities: Vec<Uuid>,
    pub open_panels: Vec<String>,
}
