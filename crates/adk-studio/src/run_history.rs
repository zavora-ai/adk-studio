//! Run history kept in the workspace, so it outlives the server.
//!
//! The Enterprise host keeps run evidence in PostgreSQL. The standalone host
//! keeps it next to the projects, in `.studio/runs/` (local state, already
//! ignored by git): one folder per run with the run's record, its events in
//! order, and the messages the person sent. After a restart the run list,
//! every transcript and the token count of each run are still there.
//!
//! What is written is the person's own conversation on their own machine, so
//! by default it is kept whole; `ADK_STUDIO_RUN_HISTORY=redacted` keeps the
//! shape of every run with the content removed, and `off` keeps nothing.

use crate::local_run::{
    LocalRunError, LocalRunRecord, RunEvidenceStore, RunInput, StoredRun, event_for_persistence,
};
use crate::store::WorkspaceScope;
use adk_studio_core::TargetEvent;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

/// Runs kept per workspace. The oldest go when a new run starts beyond this.
pub const KEPT_RUNS: usize = 100;
/// Chooses what the history keeps: `full` (the default), `redacted` or `off`.
pub const RUN_HISTORY_ENV: &str = "ADK_STUDIO_RUN_HISTORY";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capture {
    /// Everything, as it happened.
    Full,
    /// Every run and event, with message text, tool arguments and results removed.
    Redacted,
    /// Nothing is written.
    Off,
}

impl Capture {
    pub fn from_setting(value: Option<&str>) -> Self {
        match value.map(|value| value.trim().to_ascii_lowercase()).as_deref() {
            Some("off" | "none" | "0" | "false") => Self::Off,
            Some("redacted" | "redact" | "shape") => Self::Redacted,
            _ => Self::Full,
        }
    }

    pub fn from_environment() -> Self {
        Self::from_setting(std::env::var(RUN_HISTORY_ENV).ok().as_deref())
    }
}

pub struct WorkspaceRunHistory {
    root: PathBuf,
    capture: Capture,
    /// One writer at a time: appends from several runs interleave otherwise.
    write: tokio::sync::Mutex<()>,
}

fn io(error: std::io::Error) -> LocalRunError {
    LocalRunError::Protocol(format!("run history: {error}"))
}

fn json(error: serde_json::Error) -> LocalRunError {
    LocalRunError::Protocol(format!("run history: {error}"))
}

/// Whether a file is empty, missing, or ends with a newline.
async fn ends_with_newline(file: &Path) -> bool {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let Ok(mut handle) = tokio::fs::File::open(file).await else {
        return true;
    };
    if handle.seek(std::io::SeekFrom::End(-1)).await.is_err() {
        return true;
    }
    let mut last = [0_u8; 1];
    handle.read_exact(&mut last).await.map_or(true, |_| last[0] == b'\n')
}

impl WorkspaceRunHistory {
    /// History for the workspace whose local state folder is `studio_dir`
    /// (`<workspace>/.studio`).
    pub fn new(studio_dir: &Path, capture: Capture) -> Self {
        Self {
            root: studio_dir.join("runs"),
            capture,
            write: tokio::sync::Mutex::new(()),
        }
    }

    fn run_dir(&self, run_id: Uuid) -> PathBuf {
        self.root.join(run_id.to_string())
    }

    async fn write_record(&self, record: &LocalRunRecord) -> Result<(), LocalRunError> {
        let dir = self.run_dir(record.id);
        tokio::fs::create_dir_all(&dir).await.map_err(io)?;
        let bytes = serde_json::to_vec_pretty(record).map_err(json)?;
        // Write then rename, so a crash mid-write never leaves half a record.
        let partial = dir.join("run.json.partial");
        tokio::fs::write(&partial, bytes).await.map_err(io)?;
        tokio::fs::rename(&partial, dir.join("run.json")).await.map_err(io)
    }

    async fn append_line(&self, run_id: Uuid, file: &str, line: &[u8]) -> Result<(), LocalRunError> {
        let dir = self.run_dir(run_id);
        // A run whose record was never written (history turned on mid-run) is
        // not started here: events without a record would be an orphan.
        if !tokio::fs::try_exists(dir.join("run.json")).await.unwrap_or(false) {
            return Ok(());
        }
        let mut handle = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(file))
            .await
            .map_err(io)?;
        // One write per line, then flush: a tokio file hands writes to a
        // background task, and one dropped unflushed can land after the next
        // append (two events glued into one unreadable line) or not at all.
        let mut whole = Vec::with_capacity(line.len() + 2);
        // A server that stopped mid-write can leave a torn last line; start on
        // a fresh one, or this line would be glued to it and lost on reading.
        if !ends_with_newline(&dir.join(file)).await {
            whole.push(b'\n');
        }
        whole.extend_from_slice(line);
        whole.push(b'\n');
        handle.write_all(&whole).await.map_err(io)?;
        handle.flush().await.map_err(io)
    }

    async fn read_lines<T: serde::de::DeserializeOwned>(&self, run_id: Uuid, file: &str) -> Vec<T> {
        let Ok(text) = tokio::fs::read_to_string(self.run_dir(run_id).join(file)).await else {
            return Vec::new();
        };
        // A line cut short by a crash is skipped; everything before it stands.
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// Remove the oldest runs beyond [`KEPT_RUNS`]. Run ids are UUIDv7, so
    /// their order is the order they started in.
    async fn prune(&self) {
        let Ok(mut entries) = tokio::fs::read_dir(&self.root).await else {
            return;
        };
        let mut ids = Vec::new();
        while let Ok(Some(entry)) = entries.next_entry().await {
            if let Some(id) = entry.file_name().to_str().and_then(|name| Uuid::parse_str(name).ok()) {
                ids.push(id);
            }
        }
        if ids.len() <= KEPT_RUNS {
            return;
        }
        ids.sort();
        let excess = ids.len() - KEPT_RUNS;
        for id in ids.into_iter().take(excess) {
            let _ = tokio::fs::remove_dir_all(self.run_dir(id)).await;
        }
    }
}

#[async_trait::async_trait]
impl RunEvidenceStore for WorkspaceRunHistory {
    async fn create_run(&self, record: &LocalRunRecord) -> Result<(), LocalRunError> {
        if self.capture == Capture::Off {
            return Ok(());
        }
        let _guard = self.write.lock().await;
        self.write_record(record).await?;
        self.prune().await;
        Ok(())
    }

    async fn update_run(&self, record: &LocalRunRecord) -> Result<(), LocalRunError> {
        if self.capture == Capture::Off {
            return Ok(());
        }
        let _guard = self.write.lock().await;
        // Only a run this history started is updated; a pruned one stays gone.
        if !tokio::fs::try_exists(self.run_dir(record.id).join("run.json")).await.unwrap_or(false) {
            return Ok(());
        }
        self.write_record(record).await
    }

    async fn append_event(
        &self,
        _workspace: WorkspaceScope,
        run_id: Uuid,
        event: &TargetEvent,
    ) -> Result<(), LocalRunError> {
        let kept = match self.capture {
            Capture::Off => return Ok(()),
            Capture::Full => event.clone(),
            Capture::Redacted => event_for_persistence(event, false),
        };
        let line = serde_json::to_vec(&kept).map_err(json)?;
        let _guard = self.write.lock().await;
        self.append_line(run_id, "events.jsonl", &line).await
    }

    async fn load_run(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
    ) -> Result<Option<LocalRunRecord>, LocalRunError> {
        let Ok(bytes) = tokio::fs::read(self.run_dir(run_id).join("run.json")).await else {
            return Ok(None);
        };
        let record: LocalRunRecord = serde_json::from_slice(&bytes).map_err(json)?;
        Ok((record.workspace_id == workspace.id()).then_some(record))
    }

    async fn load_events(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
        after: u64,
    ) -> Result<Vec<TargetEvent>, LocalRunError> {
        if self.load_run(workspace, run_id).await?.is_none() {
            return Ok(Vec::new());
        }
        Ok(self
            .read_lines::<TargetEvent>(run_id, "events.jsonl")
            .await
            .into_iter()
            .filter(|event| event.sequence > after)
            .collect())
    }

    async fn append_input(
        &self,
        _workspace: WorkspaceScope,
        run_id: Uuid,
        input: &RunInput,
    ) -> Result<(), LocalRunError> {
        let kept = match self.capture {
            Capture::Off => return Ok(()),
            Capture::Full => input.clone(),
            Capture::Redacted => RunInput { text: "[redacted]".into(), ..input.clone() },
        };
        let line = serde_json::to_vec(&kept).map_err(json)?;
        let _guard = self.write.lock().await;
        self.append_line(run_id, "inputs.jsonl", &line).await
    }

    async fn load_inputs(
        &self,
        workspace: WorkspaceScope,
        run_id: Uuid,
    ) -> Result<Vec<RunInput>, LocalRunError> {
        if self.load_run(workspace, run_id).await?.is_none() {
            return Ok(Vec::new());
        }
        Ok(self.read_lines(run_id, "inputs.jsonl").await)
    }

    async fn list_runs(&self, workspace: WorkspaceScope) -> Result<Vec<StoredRun>, LocalRunError> {
        let Ok(mut entries) = tokio::fs::read_dir(&self.root).await else {
            return Ok(Vec::new());
        };
        let mut runs = Vec::new();
        while let Ok(Some(entry)) = entries.next_entry().await {
            let Some(run_id) = entry.file_name().to_str().and_then(|name| Uuid::parse_str(name).ok()) else {
                continue;
            };
            let Ok(Some(record)) = self.load_run(workspace, run_id).await else {
                continue;
            };
            // The newest sequence, for a client that resumes the event stream.
            let last_sequence = self
                .read_lines::<TargetEvent>(run_id, "events.jsonl")
                .await
                .iter()
                .map(|event| event.sequence)
                .max()
                .unwrap_or(0);
            runs.push(StoredRun { record, last_sequence });
        }
        Ok(runs)
    }

    async fn delete_run(&self, _workspace: WorkspaceScope, run_id: Uuid) -> Result<(), LocalRunError> {
        let _guard = self.write.lock().await;
        match tokio::fs::remove_dir_all(self.run_dir(run_id)).await {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_run::LocalRunStatus;
    use adk_studio_core::{GENERATED_TARGET_PROTOCOL_VERSION, Sha256Digest, TargetEventKind};

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("adk-studio-history-{}", Uuid::now_v7().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn record(workspace: WorkspaceScope) -> LocalRunRecord {
        LocalRunRecord {
            id: Uuid::now_v7(),
            workspace_id: workspace.id(),
            project_id: Uuid::now_v7(),
            project_revision: 3,
            snapshot_id: Uuid::now_v7(),
            snapshot_checksum: Sha256Digest::new("0".repeat(64)).unwrap(),
            target: adk_studio_core::SnapshotTarget::Native,
            build_id: "build".into(),
            build_artifact_checksum: None,
            entrypoint_id: Uuid::now_v7(),
            entrypoint_manifest_checksum: Sha256Digest::new("0".repeat(64)).unwrap(),
            binding_fingerprint: Sha256Digest::new("0".repeat(64)).unwrap(),
            effective_policy_fingerprint: Sha256Digest::new("0".repeat(64)).unwrap(),
            isolation: "test".into(),
            app_name: "Desk".into(),
            user_id: "local".into(),
            status: LocalRunStatus::Ready,
            created_at: chrono::Utc::now().to_rfc3339(),
            tokens_used: 0,
            max_tokens: Some(200_000),
            stop_reason: None,
        }
    }

    fn chunk(run_id: Uuid, sequence: u64, text: &str) -> TargetEvent {
        TargetEvent {
            protocol_version: GENERATED_TARGET_PROTOCOL_VERSION.into(),
            request_id: None,
            session_id: Some(run_id),
            sequence,
            event: TargetEventKind::OutputChunk { text: text.into() },
        }
    }

    fn input(after_sequence: u64, text: &str) -> RunInput {
        RunInput {
            id: Uuid::now_v7(),
            text: text.into(),
            after_sequence,
            sent_at: chrono::Utc::now().to_rfc3339(),
        }
    }

    #[tokio::test]
    async fn a_run_reads_back_whole_after_the_server_is_gone() {
        let dir = scratch();
        let workspace = WorkspaceScope::local();
        let mut run = record(workspace);
        {
            let history = WorkspaceRunHistory::new(&dir, Capture::Full);
            history.create_run(&run).await.unwrap();
            history.append_input(workspace, run.id, &input(0, "Hello")).await.unwrap();
            history.append_event(workspace, run.id, &chunk(run.id, 1, "Hi ")).await.unwrap();
            history.append_event(workspace, run.id, &chunk(run.id, 2, "there")).await.unwrap();
            run.tokens_used = 42;
            run.status = LocalRunStatus::Completed;
            history.update_run(&run).await.unwrap();
        }
        // A new history over the same folder: what a restarted server opens.
        let history = WorkspaceRunHistory::new(&dir, Capture::Full);
        assert_eq!(history.load_run(workspace, run.id).await.unwrap(), Some(run.clone()));
        let events = history.load_events(workspace, run.id, 1).await.unwrap();
        assert_eq!(events, vec![chunk(run.id, 2, "there")]);
        let inputs = history.load_inputs(workspace, run.id).await.unwrap();
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs[0].text, "Hello");
        let listed = history.list_runs(workspace).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].last_sequence, 2);
        // Another workspace sees none of it.
        let other = WorkspaceScope::new(Uuid::now_v7());
        assert!(history.load_run(other, run.id).await.unwrap().is_none());
        assert!(history.list_runs(other).await.unwrap().is_empty());

        history.delete_run(workspace, run.id).await.unwrap();
        assert!(history.list_runs(workspace).await.unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn redacted_history_keeps_the_shape_without_the_words() {
        let dir = scratch();
        let workspace = WorkspaceScope::local();
        let history = WorkspaceRunHistory::new(&dir, Capture::Redacted);
        let run = record(workspace);
        history.create_run(&run).await.unwrap();
        history.append_input(workspace, run.id, &input(0, "my secret plan")).await.unwrap();
        history.append_event(workspace, run.id, &chunk(run.id, 1, "the secret reply")).await.unwrap();
        let on_disk = std::fs::read_to_string(dir.join("runs").join(run.id.to_string()).join("events.jsonl")).unwrap()
            + &std::fs::read_to_string(dir.join("runs").join(run.id.to_string()).join("inputs.jsonl")).unwrap();
        assert!(!on_disk.contains("secret"), "{on_disk}");
        assert_eq!(history.load_events(workspace, run.id, 0).await.unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn off_writes_nothing() {
        let dir = scratch();
        let workspace = WorkspaceScope::local();
        let history = WorkspaceRunHistory::new(&dir, Capture::Off);
        let run = record(workspace);
        history.create_run(&run).await.unwrap();
        history.append_event(workspace, run.id, &chunk(run.id, 1, "x")).await.unwrap();
        assert!(!dir.join("runs").exists());
        assert!(history.list_runs(workspace).await.unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn only_the_newest_runs_are_kept_and_a_torn_line_is_skipped() {
        let dir = scratch();
        let workspace = WorkspaceScope::local();
        let history = WorkspaceRunHistory::new(&dir, Capture::Full);
        let mut ids = Vec::new();
        for _ in 0..(KEPT_RUNS + 2) {
            let run = record(workspace);
            ids.push(run.id);
            history.create_run(&run).await.unwrap();
        }
        let listed = history.list_runs(workspace).await.unwrap();
        assert_eq!(listed.len(), KEPT_RUNS);
        assert!(history.load_run(workspace, ids[0]).await.unwrap().is_none(), "the oldest went");
        assert!(history.load_run(workspace, ids[KEPT_RUNS + 1]).await.unwrap().is_some());

        let newest = ids[KEPT_RUNS + 1];
        history.append_event(workspace, newest, &chunk(newest, 1, "kept")).await.unwrap();
        let events = dir.join("runs").join(newest.to_string()).join("events.jsonl");
        let mut text = std::fs::read_to_string(&events).unwrap();
        text.push_str("{\"protocol_version\":\"1.1\",\"sequ");
        std::fs::write(&events, &text).unwrap();
        assert_eq!(history.load_events(workspace, newest, 0).await.unwrap().len(), 1);
        // The next event after a torn line starts on its own line and is kept.
        history.append_event(workspace, newest, &chunk(newest, 2, "after")).await.unwrap();
        assert_eq!(history.load_events(workspace, newest, 0).await.unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_setting_reads_plainly() {
        assert_eq!(Capture::from_setting(None), Capture::Full);
        assert_eq!(Capture::from_setting(Some("")), Capture::Full);
        assert_eq!(Capture::from_setting(Some("OFF")), Capture::Off);
        assert_eq!(Capture::from_setting(Some("redacted")), Capture::Redacted);
        assert_eq!(Capture::from_setting(Some("full")), Capture::Full);
    }
}
