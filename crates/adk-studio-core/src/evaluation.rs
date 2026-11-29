//! Evaluation suites that travel with a canonical project.

use crate::{ExtensionRef, JsonValue};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Cases and criteria evaluated against one stable entrypoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvaluationSuite {
    pub id: Uuid,
    pub name: String,
    pub entrypoint_id: Uuid,
    pub cases: Vec<EvaluationCase>,
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

/// Provider-free input and expected behavior for one evaluation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvaluationCase {
    pub id: Uuid,
    pub name: String,
    pub input: JsonValue,
    /// Deterministic provider response used by provider-free Test runs. Live
    /// and judge-backed runs ignore this fixture and resolve explicit bindings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scripted: Option<ScriptedEvaluationTurn>,
    /// What must hold of the reply. Omitted, a case only checks that the
    /// entrypoint answers.
    #[serde(default)]
    pub expected: EvaluationExpectation,
    #[serde(default)]
    pub metadata: BTreeMap<String, JsonValue>,
}

/// One deterministic model turn. This travels with the suite, never with a
/// runtime binding set, so the same project revision always replays the same
/// provider-free test input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScriptedEvaluationTurn {
    pub text: Option<String>,
    #[serde(default)]
    pub tool_calls: Vec<ScriptedEvaluationToolCall>,
}

/// Tool invocation returned by a deterministic evaluation model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScriptedEvaluationToolCall {
    pub tool_id: Uuid,
    pub input: JsonValue,
}

/// Deterministic and extension-based evaluation criteria.
///
/// Every criterion is optional when read: a hand-written case names only the
/// ones it cares about. All of them are always written back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EvaluationExpectation {
    pub output_schema_valid: bool,
    pub contains_text: Vec<String>,
    pub excludes_text: Vec<String>,
    pub required_tools: BTreeSet<Uuid>,
    pub forbidden_tools: BTreeSet<Uuid>,
    pub judge: Option<ExtensionRef>,
}
