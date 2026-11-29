//! Test results kept in the workspace, so they outlive the server.
//!
//! Evaluation evidence (each test run's per-case results, and the baseline a
//! later run is compared with) lives in the session store, in memory. The
//! standalone host writes it to `.studio/tests.json` after every change and
//! reads it back on start, so the Tests tab, `adk-studio test` and
//! regressions against a baseline work across restarts.

use crate::evaluation_evidence::{
    CompleteEvaluationRun, CreateEvaluationRun, StoredEvaluationBaseline, StoredEvaluationRun,
    StoredEvaluationSuiteVersion,
};
use crate::store::{EvaluationEvidence, EvaluationEvidenceStore, MemoryStore, StoreError, WorkspaceScope};
use adk_studio_core::{EvaluationSuite, Sha256Digest};
use async_trait::async_trait;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

/// Runs kept per suite. Older ones go, except a run a baseline points at.
pub const KEPT_RUNS_PER_SUITE: usize = 30;

pub struct WorkspaceTestHistory {
    inner: Arc<MemoryStore>,
    file: PathBuf,
    workspace: WorkspaceScope,
    write: tokio::sync::Mutex<()>,
}

impl WorkspaceTestHistory {
    /// Open the history in `studio_dir` (`<workspace>/.studio`) and load what
    /// an earlier server left there into `inner`.
    pub fn open(inner: Arc<MemoryStore>, studio_dir: &Path, workspace: WorkspaceScope) -> Self {
        let file = studio_dir.join("tests.json");
        // A file that cannot be read is set aside, not fatal: losing old
        // results is better than refusing to open the workspace.
        if let Ok(bytes) = std::fs::read(&file) {
            match serde_json::from_slice::<EvaluationEvidence>(&bytes) {
                Ok(evidence) => inner.import_evaluation_evidence(workspace, evidence),
                Err(error) => {
                    eprintln!("adk-studio: could not read {}: {error}; starting with no test history", file.display());
                    let _ = std::fs::rename(&file, file.with_extension("json.unreadable"));
                }
            }
        }
        Self { inner, file, workspace, write: tokio::sync::Mutex::new(()) }
    }

    async fn save(&self) {
        let _guard = self.write.lock().await;
        let evidence = prune(self.inner.export_evaluation_evidence(self.workspace));
        let Ok(bytes) = serde_json::to_vec_pretty(&evidence) else {
            return;
        };
        let partial = self.file.with_extension("json.partial");
        // History is a record, not a gate: a full disk must not fail a test run.
        if let Some(parent) = self.file.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        if tokio::fs::write(&partial, bytes).await.is_ok() {
            let _ = tokio::fs::rename(&partial, &self.file).await;
        }
    }
}

/// Keep the newest runs of each suite and everything a baseline needs.
fn prune(mut evidence: EvaluationEvidence) -> EvaluationEvidence {
    let suite_of = evidence
        .suites
        .iter()
        .map(|version| (version.id, version.suite_id))
        .collect::<BTreeMap<_, _>>();
    let pinned = evidence.baselines.iter().map(|baseline| baseline.run_id).collect::<HashSet<_>>();
    let mut per_suite: BTreeMap<Uuid, Vec<&StoredEvaluationRun>> = BTreeMap::new();
    for run in &evidence.runs {
        let suite = suite_of.get(&run.suite_version_id).copied().unwrap_or(run.suite_version_id);
        per_suite.entry(suite).or_default().push(run);
    }
    let mut kept = HashSet::new();
    for runs in per_suite.values_mut() {
        // Run ids are UUIDv7: newest last.
        runs.sort_by_key(|run| run.id);
        kept.extend(runs.iter().rev().take(KEPT_RUNS_PER_SUITE).map(|run| run.id));
    }
    kept.extend(pinned);
    evidence.runs.retain(|run| kept.contains(&run.id));
    let used_versions = evidence
        .runs
        .iter()
        .map(|run| run.suite_version_id)
        .chain(evidence.baselines.iter().map(|baseline| baseline.suite_version_id))
        .collect::<HashSet<_>>();
    // Suite versions nothing refers to are kept only while they are the
    // newest of their suite: the next run reuses that one.
    let mut newest: BTreeMap<Uuid, u64> = BTreeMap::new();
    for version in &evidence.suites {
        let entry = newest.entry(version.suite_id).or_default();
        *entry = (*entry).max(version.version);
    }
    evidence.suites.retain(|version| {
        used_versions.contains(&version.id) || newest.get(&version.suite_id) == Some(&version.version)
    });
    evidence
}

#[async_trait]
impl EvaluationEvidenceStore for WorkspaceTestHistory {
    async fn legacy_evaluation_baseline(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
    ) -> Result<Option<crate::eval::Baseline>, StoreError> {
        self.inner.legacy_evaluation_baseline(ws, project_id).await
    }

    async fn append_legacy_evaluation_baseline(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
        baseline: &crate::eval::Baseline,
        actor_id: Uuid,
    ) -> Result<(), StoreError> {
        self.inner.append_legacy_evaluation_baseline(ws, project_id, baseline, actor_id).await
    }

    async fn persist_suite_version(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
        project_revision: u64,
        suite: &EvaluationSuite,
        checksum: Sha256Digest,
        actor_id: Uuid,
    ) -> Result<StoredEvaluationSuiteVersion, StoreError> {
        let version = self
            .inner
            .persist_suite_version(ws, project_id, project_revision, suite, checksum, actor_id)
            .await?;
        self.save().await;
        Ok(version)
    }

    async fn create_evaluation_run(
        &self,
        ws: WorkspaceScope,
        request: CreateEvaluationRun,
    ) -> Result<StoredEvaluationRun, StoreError> {
        // A run in progress is not saved: one cut off by a restart would read
        // back as forever running. Its completion is.
        self.inner.create_evaluation_run(ws, request).await
    }

    async fn complete_evaluation_run(
        &self,
        ws: WorkspaceScope,
        run_id: Uuid,
        completion: CompleteEvaluationRun,
    ) -> Result<StoredEvaluationRun, StoreError> {
        let run = self.inner.complete_evaluation_run(ws, run_id, completion).await?;
        self.save().await;
        Ok(run)
    }

    async fn list_evaluation_runs(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
        suite_id: Option<Uuid>,
    ) -> Result<Vec<StoredEvaluationRun>, StoreError> {
        self.inner.list_evaluation_runs(ws, project_id, suite_id).await
    }

    async fn latest_evaluation_baseline(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
        suite_id: Uuid,
    ) -> Result<Option<StoredEvaluationBaseline>, StoreError> {
        self.inner.latest_evaluation_baseline(ws, project_id, suite_id).await
    }

    async fn set_evaluation_baseline(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
        suite_id: Uuid,
        run_id: Uuid,
        actor_id: Uuid,
    ) -> Result<StoredEvaluationBaseline, StoreError> {
        let baseline = self
            .inner
            .set_evaluation_baseline(ws, project_id, suite_id, run_id, actor_id)
            .await?;
        self.save().await;
        Ok(baseline)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ZERO: &str = "0000000000000000000000000000000000000000000000000000000000000000";

    fn suite_version(workspace: Uuid, suite: Uuid, version: u64) -> StoredEvaluationSuiteVersion {
        serde_json::from_value(json!({
            "id": Uuid::now_v7(), "workspace_id": workspace, "project_id": Uuid::nil(),
            "project_revision": version, "suite_id": suite, "version": version, "checksum": ZERO,
            "suite": { "id": suite, "name": "Smoke", "entrypoint_id": Uuid::nil(), "cases": [] },
            "created_by": Uuid::nil(), "created_at": "2026-11-21T00:00:00Z"
        }))
        .unwrap()
    }

    fn run(workspace: Uuid, suite_version: Uuid) -> StoredEvaluationRun {
        serde_json::from_value(json!({
            "id": Uuid::now_v7(), "workspace_id": workspace, "project_id": Uuid::nil(),
            "project_revision": 1, "suite_version_id": suite_version, "snapshot_id": Uuid::nil(),
            "binding_fingerprint": ZERO, "runner_version": "test", "mode": "scripted",
            "status": "passed", "cases": [], "regressions": [], "created_by": Uuid::nil(),
            "created_at": "2026-11-21T00:00:00Z", "completed_at": "2026-11-21T00:00:01Z"
        }))
        .unwrap()
    }

    fn baseline(workspace: Uuid, run: &StoredEvaluationRun, suite: Uuid) -> StoredEvaluationBaseline {
        serde_json::from_value(json!({
            "id": Uuid::now_v7(), "workspace_id": workspace, "project_id": Uuid::nil(),
            "suite_id": suite, "suite_version_id": run.suite_version_id, "run_id": run.id,
            "created_by": Uuid::nil(), "created_at": "2026-11-21T00:00:02Z"
        }))
        .unwrap()
    }

    #[test]
    fn pruning_keeps_the_newest_runs_and_what_a_baseline_needs() {
        let workspace = Uuid::nil();
        let suite = Uuid::now_v7();
        let old = suite_version(workspace, suite, 1);
        let current = suite_version(workspace, suite, 2);
        let orphan = suite_version(workspace, Uuid::now_v7(), 1);
        let first = run(workspace, old.id);
        let mut runs = vec![first.clone()];
        for _ in 0..(KEPT_RUNS_PER_SUITE + 4) {
            runs.push(run(workspace, current.id));
        }
        let pinned = baseline(workspace, &first, suite);
        let kept = prune(EvaluationEvidence {
            suites: vec![old.clone(), current.clone(), orphan.clone()],
            runs: runs.clone(),
            baselines: vec![pinned],
        });
        assert_eq!(kept.runs.len(), KEPT_RUNS_PER_SUITE + 1, "the newest, plus the baseline's run");
        assert!(kept.runs.iter().any(|kept| kept.id == first.id), "the baseline's run stays");
        assert!(kept.runs.iter().any(|kept| kept.id == runs.last().unwrap().id));
        assert!(!kept.runs.iter().any(|kept| kept.id == runs[1].id), "an old unpinned run went");
        let versions = kept.suites.iter().map(|version| version.id).collect::<Vec<_>>();
        assert!(versions.contains(&old.id) && versions.contains(&current.id));
        assert!(versions.contains(&orphan.id), "the newest version of a suite stays even unused");
    }

    #[tokio::test]
    async fn results_saved_by_one_server_are_there_for_the_next() {
        let dir = std::env::temp_dir().join(format!("adk-studio-tests-{}", Uuid::now_v7().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let workspace = WorkspaceScope::local();
        let suite = Uuid::now_v7();
        let version = suite_version(workspace.id(), suite, 1);
        let passed = run(workspace.id(), version.id);
        let evidence = EvaluationEvidence {
            suites: vec![version],
            runs: vec![passed.clone()],
            baselines: vec![baseline(workspace.id(), &passed, suite)],
        };
        let first = WorkspaceTestHistory::open(Arc::new(MemoryStore::new()), &dir, workspace);
        first.inner.import_evaluation_evidence(workspace, evidence.clone());
        first.save().await;

        let next = WorkspaceTestHistory::open(Arc::new(MemoryStore::new()), &dir, workspace);
        let runs = next.list_evaluation_runs(workspace, Uuid::nil(), None).await.unwrap();
        assert_eq!(runs, vec![passed.clone()]);
        let kept = next.latest_evaluation_baseline(workspace, Uuid::nil(), suite).await.unwrap();
        assert_eq!(kept.map(|baseline| baseline.run_id), Some(passed.id));

        // A file that cannot be read is set aside and the workspace still opens.
        std::fs::write(dir.join("tests.json"), b"{ not json").unwrap();
        let fresh = WorkspaceTestHistory::open(Arc::new(MemoryStore::new()), &dir, workspace);
        assert!(fresh.list_evaluation_runs(workspace, Uuid::nil(), None).await.unwrap().is_empty());
        assert!(dir.join("tests.json.unreadable").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
