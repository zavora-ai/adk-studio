//! Running a project's tests and saying what happened in plain words.
//!
//! The canvas, `adk-studio test` and the `studio_run_tests` tool all come
//! here, so a test passes or fails for the same stated reason everywhere. The
//! running itself is the evaluation API's: this module asks it once per suite
//! and turns the evidence into a report a person can read.

use crate::cli::ProjectRef;
use crate::evaluation_evidence::{EvaluationCaseEvidence, StoredEvaluationRun};
use crate::local_host::LocalHost;
use crate::store::LoadedProject;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use serde::Serialize;
use tower::ServiceExt;
use uuid::Uuid;

/// How one case ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Passed,
    Failed,
    /// The case could not be run as written (no scripted reply, criteria this
    /// runner cannot check). Not a verdict on the project.
    NotRun,
}

#[derive(Debug, Clone, Serialize)]
pub struct CaseReport {
    pub id: Uuid,
    pub name: String,
    pub outcome: Outcome,
    /// Why it did not pass, one sentence each. Empty for a pass.
    pub reasons: Vec<String>,
    /// What the entrypoint answered.
    pub output: String,
    /// Passed in the baseline run and fails now.
    pub regressed: bool,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SuiteReport {
    pub id: Uuid,
    pub name: String,
    pub entrypoint_id: Uuid,
    pub entrypoint: String,
    /// The stored run, for setting it as the baseline. Absent when the suite
    /// could not be started at all.
    pub run_id: Option<Uuid>,
    /// Why the suite could not be started, when it could not.
    pub error: Option<String>,
    pub cases: Vec<CaseReport>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Totals {
    pub passed: usize,
    pub failed: usize,
    pub not_run: usize,
    pub regressed: usize,
}

#[derive(Serialize)]
pub struct TestReport {
    pub project: ProjectRef,
    pub totals: Totals,
    pub suites: Vec<SuiteReport>,
    /// The project revision the results are for. Older than the project's
    /// current revision means they may no longer hold.
    pub tested_revision: u64,
    /// Read back from the workspace's test history rather than run just now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_history: bool,
}

impl TestReport {
    /// Whether a script should treat this run as a failure: something failed,
    /// or a suite could not be started.
    pub fn failed(&self) -> bool {
        self.totals.failed > 0 || self.suites.iter().any(|suite| suite.error.is_some())
    }
}

/// One sentence for a finding code, for a person who has not read the runner.
pub fn plain_reason(code: &str, message: &str) -> String {
    let quoted = || {
        message
            .split('`')
            .nth(1)
            .map(str::to_owned)
            .unwrap_or_else(|| message.to_owned())
    };
    match code {
        "evaluation_expected_text_missing" => {
            format!("The reply does not contain \"{}\".", quoted())
        }
        "evaluation_forbidden_text_present" => {
            format!("The reply contains \"{}\", which it must not.", quoted())
        }
        "evaluation_required_tool_missing" => "A tool the case requires was not called.".into(),
        "evaluation_forbidden_tool_called" => "A tool the case forbids was called.".into(),
        "evaluation_scripted_fixture_missing" => {
            "This case has no scripted reply, so it cannot run without a provider key. Give it one."
                .into()
        }
        "evaluation_scripted_tool_execution_unavailable" => {
            "This case scripts tool calls, which scripted tests cannot replay yet.".into()
        }
        "evaluation_judge_binding_required" => {
            "This case is scored by a judge model, which scripted tests do not call.".into()
        }
        "evaluation_output_schema_validator_unavailable" => {
            "This case validates the output against a schema, which this target cannot do yet."
                .into()
        }
        "evaluation_target_start_failed" => format!("The project could not be built or started: {message}"),
        "evaluation_turn_failed" => format!("The run failed before it answered: {message}"),
        _ => message.to_owned(),
    }
}

fn case_report(name: &str, evidence: &EvaluationCaseEvidence, regressed: bool) -> CaseReport {
    CaseReport {
        id: evidence.case_id,
        name: name.to_owned(),
        outcome: if !evidence.runnable {
            Outcome::NotRun
        } else if evidence.passed {
            Outcome::Passed
        } else {
            Outcome::Failed
        },
        reasons: evidence
            .findings
            .iter()
            .map(|finding| plain_reason(&finding.code, &finding.message))
            .collect(),
        output: evidence.output_text.clone().unwrap_or_default(),
        regressed,
        latency_ms: evidence.latency_ms,
    }
}

async fn start_suite(host: &LocalHost, project_id: Uuid, suite_id: Uuid) -> Result<StoredEvaluationRun, String> {
    let request = Request::post(format!(
        "{}/projects/{project_id}/eval-runs",
        crate::server::CANONICAL_MOUNT_PREFIX
    ))
    .header("host", "127.0.0.1")
    .header("content-type", "application/json")
    .body(Body::from(serde_json::json!({ "suite_id": suite_id }).to_string()))
    .map_err(|error| error.to_string())?;
    let response = host
        .router()
        .oneshot(request)
        .await
        .map_err(|error| error.to_string())?;
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .map_err(|error| error.to_string())?
        .to_bytes();
    if !status.is_success() {
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
        let reason = body["error"]
            .as_str()
            .or_else(|| body["message"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("the test run was refused ({status})"));
        return Err(match reason.as_str() {
            "evaluation_suite_empty" => "This suite has no cases yet.".to_owned(),
            _ => reason,
        });
    }
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}

/// Run every suite of a project, scripted, and report.
pub async fn run_tests(host: &LocalHost, loaded: &LoadedProject) -> TestReport {
    let document = &loaded.revision.bundle.project;
    let mut totals = Totals::default();
    let mut suites = Vec::new();
    for suite in &document.evaluation_suites {
        let entrypoint = document
            .entrypoints
            .get(&suite.entrypoint_id)
            .map(|entrypoint| entrypoint.name.clone())
            .unwrap_or_else(|| "a missing entrypoint".into());
        let mut report = SuiteReport {
            id: suite.id,
            name: suite.name.clone(),
            entrypoint_id: suite.entrypoint_id,
            entrypoint,
            run_id: None,
            error: None,
            cases: Vec::new(),
        };
        match start_suite(host, loaded.metadata.id, suite.id).await {
            Ok(run) => add_run(&mut report, suite, &run, &mut totals),
            Err(error) => report.error = Some(error),
        }
        suites.push(report);
    }
    TestReport {
        project: ProjectRef::of(host, loaded),
        totals,
        suites,
        tested_revision: loaded.revision.revision,
        from_history: false,
    }
}

/// Fill a suite's report from one finished evaluation run.
fn add_run(
    report: &mut SuiteReport,
    suite: &adk_studio_core::EvaluationSuite,
    run: &StoredEvaluationRun,
    totals: &mut Totals,
) {
    report.run_id = Some(run.id);
    for evidence in &run.cases {
        let name = suite
            .cases
            .iter()
            .find(|case| case.id == evidence.case_id)
            .map_or("Unnamed case", |case| case.name.as_str());
        let regressed = run
            .regressions
            .iter()
            .any(|regression| regression.case_id == evidence.case_id);
        let case = case_report(name, evidence, regressed);
        match case.outcome {
            Outcome::Passed => totals.passed += 1,
            Outcome::Failed => totals.failed += 1,
            Outcome::NotRun => totals.not_run += 1,
        }
        totals.regressed += usize::from(regressed);
        report.cases.push(case);
    }
}

/// The newest saved result of each of the project's suites, as one report,
/// or `None` when no suite has been run. Nothing is run.
pub async fn latest_report(host: &LocalHost, loaded: &LoadedProject) -> Option<TestReport> {
    use crate::evaluation_evidence::EvaluationRunStatus;
    let document = &loaded.revision.bundle.project;
    let workspace = crate::store::WorkspaceScope::local();
    let mut totals = Totals::default();
    let mut suites = Vec::new();
    let mut tested_revision: Option<u64> = None;
    for suite in &document.evaluation_suites {
        let entrypoint = document
            .entrypoints
            .get(&suite.entrypoint_id)
            .map(|entrypoint| entrypoint.name.clone())
            .unwrap_or_else(|| "a missing entrypoint".into());
        let mut report = SuiteReport {
            id: suite.id,
            name: suite.name.clone(),
            entrypoint_id: suite.entrypoint_id,
            entrypoint,
            run_id: None,
            error: None,
            cases: Vec::new(),
        };
        let newest = host
            .studio
            .evaluation_store
            .list_evaluation_runs(workspace, loaded.metadata.id, Some(suite.id))
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|run| run.status != EvaluationRunStatus::Running)
            .max_by_key(|run| run.id);
        if let Some(run) = newest {
            add_run(&mut report, suite, &run, &mut totals);
            // The oldest revision among the suites: the report holds only as
            // far as its least recent part.
            tested_revision = Some(tested_revision.map_or(run.project_revision, |seen| seen.min(run.project_revision)));
        }
        suites.push(report);
    }
    Some(TestReport {
        project: ProjectRef::of(host, loaded),
        totals,
        suites,
        tested_revision: tested_revision?,
        from_history: true,
    })
}

/// The one-line verdict: "3 passed", "2 passed, 1 failed (1 regression)".
pub fn summary_line(totals: Totals) -> String {
    if totals.passed + totals.failed + totals.not_run == 0 {
        return "no tests".into();
    }
    let mut parts = Vec::new();
    if totals.passed > 0 {
        parts.push(format!("{} passed", totals.passed));
    }
    if totals.failed > 0 {
        parts.push(format!("{} failed", totals.failed));
    }
    if totals.not_run > 0 {
        parts.push(format!("{} not run", totals.not_run));
    }
    let mut line = parts.join(", ");
    if totals.regressed > 0 {
        line.push_str(&format!(
            " ({} regression{})",
            totals.regressed,
            if totals.regressed == 1 { "" } else { "s" }
        ));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasons_are_sentences_about_the_reply() {
        assert_eq!(
            plain_reason("evaluation_expected_text_missing", "output did not contain `refund`"),
            "The reply does not contain \"refund\"."
        );
        assert_eq!(
            plain_reason(
                "evaluation_forbidden_text_present",
                "output contained forbidden text `password`"
            ),
            "The reply contains \"password\", which it must not."
        );
        assert!(plain_reason("evaluation_scripted_fixture_missing", "x").contains("no scripted reply"));
        assert_eq!(plain_reason("something_new", "as the runner said"), "as the runner said");
    }

    #[test]
    fn the_summary_names_only_what_happened() {
        let totals = |passed, failed, not_run, regressed| Totals { passed, failed, not_run, regressed };
        assert_eq!(summary_line(totals(0, 0, 0, 0)), "no tests");
        assert_eq!(summary_line(totals(3, 0, 0, 0)), "3 passed");
        assert_eq!(summary_line(totals(2, 1, 0, 1)), "2 passed, 1 failed (1 regression)");
        assert_eq!(summary_line(totals(0, 2, 1, 2)), "2 failed, 1 not run (2 regressions)");
    }
}
