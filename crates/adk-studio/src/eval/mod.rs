//! Verification cases.
//!
//! Shaped after `adk_eval::EvalCase` and `EvaluationCriteria`, with one honest
//! restriction: of the four criteria adk-eval carries, only two can be scored
//! without calling a model. Trajectory is a set comparison and similarity is a
//! string metric; semantic match and rubric quality need a judge, so they are
//! reported as needing a model rather than given an invented number.
//!
//! Cases run against `adk_managed::testing::ScriptedLlm`, which is what makes
//! them runnable with no provider key and no cost.

pub mod baseline;
pub mod score;

pub use baseline::{Baseline, Regression, Verdict, compare, junit};
pub use score::{score, score_all, similarity, trajectory};

use serde::{Deserialize, Serialize};

/// Thresholds a case must meet. Mirrors `adk_eval::EvaluationCriteria`; the
/// judge-based criteria are named so the UI can say what they need.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Criteria {
    /// Did it call the expected tools, in order.
    pub tool_trajectory: f64,
    /// Text similarity against the expectation.
    pub response_similarity: f64,
    /// Needs an LLM judge; `None` until a model is available.
    #[serde(default)]
    pub semantic_match: Option<f64>,
    /// Needs a rubric judge.
    #[serde(default)]
    pub rubric_quality: Option<f64>,
}

impl Default for Criteria {
    fn default() -> Self {
        Self {
            tool_trajectory: 1.0,
            response_similarity: 0.6,
            semantic_match: None,
            rubric_quality: None,
        }
    }
}

/// One case. `scripted_*` fields are the `ScriptedLlm` turn: what the double
/// returns and which tools it calls. That is what makes the run deterministic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaseSchema {
    pub id: String,
    #[serde(default)]
    pub description: String,
    pub input: String,
    /// What the scripted double replies.
    pub scripted_response: String,
    /// Which tools the scripted turn calls, in order.
    #[serde(default)]
    pub scripted_calls: Vec<String>,
    /// Text the reply is expected to contain.
    #[serde(default)]
    pub expect_text: String,
    /// Tools the case expects to be called, in order.
    #[serde(default)]
    pub expect_calls: Vec<String>,
    #[serde(default)]
    pub criteria: Criteria,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Outcome of scoring one case.
#[derive(Debug, Clone, PartialEq)]
pub struct CaseOutcome {
    pub id: String,
    pub trajectory: f64,
    pub similarity: f64,
    /// Expected tools the agent cannot reach. A case naming one cannot be
    /// judged, which is a different state from failing — and a run containing
    /// one must never be summarised as "no regressions".
    pub unreachable_tools: Vec<String>,
    pub passed: bool,
}

impl CaseOutcome {
    pub fn unrunnable(&self) -> bool {
        !self.unreachable_tools.is_empty()
    }
}
