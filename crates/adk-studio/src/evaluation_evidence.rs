//! Durable, workspace-scoped evidence produced by canonical evaluation runs.

use adk_studio_core::{EvaluationSuite, Sha256Digest};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Version of the deterministic evaluation runner recorded with every run.
pub const EVALUATION_RUNNER_VERSION: &str = "canonical-scripted-v1";

/// Immutable authored suite content pinned to one project revision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredEvaluationSuiteVersion {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub project_id: Uuid,
    pub project_revision: u64,
    pub suite_id: Uuid,
    pub version: u64,
    pub checksum: Sha256Digest,
    pub suite: EvaluationSuite,
    pub created_by: Uuid,
    pub created_at: String,
}

/// Evaluation execution mode. Modes with provider cost require explicit
/// runtime bindings and are never inferred from a scripted fixture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvaluationRunMode {
    Scripted,
    Live,
    Judge,
}

/// Durable run state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvaluationRunStatus {
    Running,
    Passed,
    Failed,
    Unrunnable,
}

/// One stable-code failure or blocker for an evaluation case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvaluationCaseFinding {
    pub code: String,
    pub message: String,
}

/// Observed deterministic evidence and its expectation verdict.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvaluationCaseEvidence {
    pub case_id: Uuid,
    pub passed: bool,
    pub runnable: bool,
    /// Raw output is retained by the standalone store. Enterprise persistence
    /// sets this to `None` unless evaluation payload capture is explicitly on.
    pub output_text: Option<String>,
    pub output_sha256: Sha256Digest,
    pub called_tools: Vec<Uuid>,
    pub latency_ms: u64,
    pub findings: Vec<EvaluationCaseFinding>,
}

/// A metric that became worse than the selected baseline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvaluationRegressionEvidence {
    pub case_id: Uuid,
    pub metric: String,
    pub baseline_value: f64,
    pub current_value: f64,
}

/// One run pinned to exact source, runtime, and binding identity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredEvaluationRun {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub project_id: Uuid,
    pub project_revision: u64,
    pub suite_version_id: Uuid,
    pub snapshot_id: Uuid,
    pub binding_fingerprint: Sha256Digest,
    pub runner_version: String,
    pub mode: EvaluationRunMode,
    pub status: EvaluationRunStatus,
    pub cases: Vec<EvaluationCaseEvidence>,
    pub regressions: Vec<EvaluationRegressionEvidence>,
    pub created_by: Uuid,
    pub created_at: String,
    pub completed_at: Option<String>,
}

/// Inputs fixed when a run starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateEvaluationRun {
    pub workspace_id: Uuid,
    pub project_id: Uuid,
    pub project_revision: u64,
    pub suite_version_id: Uuid,
    pub snapshot_id: Uuid,
    pub binding_fingerprint: Sha256Digest,
    pub mode: EvaluationRunMode,
    pub created_by: Uuid,
}

/// Terminal evidence written once execution finishes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompleteEvaluationRun {
    pub status: EvaluationRunStatus,
    pub cases: Vec<EvaluationCaseEvidence>,
    pub regressions: Vec<EvaluationRegressionEvidence>,
}

/// Persisted baseline selection. History is append-only; the newest selection
/// for a suite is the active comparison baseline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredEvaluationBaseline {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub project_id: Uuid,
    pub suite_id: Uuid,
    pub suite_version_id: Uuid,
    pub run_id: Uuid,
    pub created_by: Uuid,
    pub created_at: String,
}
