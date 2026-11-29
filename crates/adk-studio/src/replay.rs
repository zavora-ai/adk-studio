//! Replaying a conversation on the project as it is now.
//!
//! The question after changing an agent is "would it answer that differently
//! now?". A replay takes a run's messages from its history, sends them in
//! order to a new run of the same entrypoint on the current revision, and
//! puts each old answer beside the new one. It is how a person (or the
//! Builder) checks a fix against the very conversation that showed the
//! problem, before keeping it as a test.
//!
//! A replay never does what needs a person's approval: a tool call the agent
//! holds is declined with a reason the agent sees, so nothing moves money or
//! sends mail twice because someone asked "what if".

use crate::chat::{Chat, ChatOptions};
use crate::local_host::LocalHost;
use crate::store::{RevisionedProjectStore, WorkspaceScope};
use serde::Serialize;
use uuid::Uuid;

/// What a held call is told during a replay.
pub const DECLINED_IN_REPLAY: &str =
    "This is a replay of an earlier conversation: tools that need approval are not run.";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReplayTurn {
    /// What the person said.
    pub message: String,
    /// What the agent answered then.
    pub before: String,
    /// What it answers now.
    pub after: String,
    /// The new turn failed: the target's own words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
    /// Tools the agent asked to use in the replay, declined because they need approval.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub declined: Vec<String>,
}

impl ReplayTurn {
    pub fn changed(&self) -> bool {
        self.before.trim() != self.after.trim()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ReplayReport {
    /// The run that was replayed.
    pub run_id: Uuid,
    /// The run the replay made. It is the host's own and is not listed.
    pub replay_run_id: Uuid,
    pub project_id: Uuid,
    pub revision_before: u64,
    pub revision_after: u64,
    /// The project the replay ran differs from the one the run had. Compared
    /// by the build snapshot's checksum: revision numbers restart with each
    /// Studio process, a checksum does not.
    pub project_changed: bool,
    pub scripted: bool,
    pub turns: Vec<ReplayTurn>,
    pub tokens_used: u64,
}

impl ReplayReport {
    /// "2 of 3 answers changed", for a line in a transcript or a terminal.
    pub fn summary(&self) -> String {
        let changed = self.turns.iter().filter(|turn| turn.changed()).count();
        let failed = self.turns.iter().filter(|turn| turn.failure.is_some()).count();
        let mut line = match (self.turns.len(), changed) {
            (0, _) => "nothing to replay".to_string(),
            (1, 0) => "the answer is the same".to_string(),
            (1, _) => "the answer changed".to_string(),
            (total, 0) => format!("all {total} answers are the same"),
            (total, changed) => format!("{changed} of {total} answers changed"),
        };
        if failed > 0 {
            line.push_str(&format!(", {failed} failed"));
        }
        line
    }
}

/// Split a run's events into the agent's reply to each message, using where
/// each message landed in the event sequence.
pub(crate) fn replies_by_turn(events: &[adk_studio_core::TargetEvent], boundaries: &[u64]) -> Vec<String> {
    let mut replies = vec![String::new(); boundaries.len()];
    for event in events {
        let Ok(wire) = serde_json::to_value(event) else {
            continue;
        };
        if wire["event"].as_str() != Some("output_chunk") {
            continue;
        }
        let Some(text) = wire["payload"]["text"].as_str() else {
            continue;
        };
        // A router's choice is a step, as in the replayed turn, not reply text.
        if crate::chat::routed_to(text).is_some() {
            continue;
        }
        // The turn is the last message sent before this event.
        let Some(turn) = boundaries.iter().rposition(|after| event.sequence > *after) else {
            continue;
        };
        replies[turn].push_str(text);
    }
    replies
}

/// Replay run `run_id`'s messages on its project's current revision.
pub async fn replay(host: &LocalHost, run_id: Uuid, scripted: bool) -> Result<ReplayReport, String> {
    let workspace = WorkspaceScope::local();
    let runs = &host.studio.runs;
    let record = runs
        .record(workspace, run_id)
        .await
        .map_err(|_| format!("no run `{run_id}` in this workspace's history"))?;
    let inputs = runs
        .inputs(workspace, run_id)
        .await
        .map_err(|error| format!("the run's messages could not be read: {error}"))?;
    if inputs.is_empty() {
        return Err("that run has no messages to replay".into());
    }
    if inputs.iter().any(|input| input.text == "[redacted]") {
        return Err("that run's history was kept without its messages (ADK_STUDIO_RUN_HISTORY=redacted), so it cannot be replayed".into());
    }
    let events = runs.events(workspace, run_id, 0).await.unwrap_or_default();
    let boundaries = inputs.iter().map(|input| input.after_sequence).collect::<Vec<_>>();
    let before = replies_by_turn(&events, &boundaries);

    let loaded = host
        .files
        .load_revisioned(workspace, record.project_id)
        .await
        .map_err(|_| "the run's project is no longer in this workspace".to_string())?;
    let options = ChatOptions {
        entrypoint: Some(record.entrypoint_id.to_string()),
        scripted,
        ..ChatOptions::default()
    };
    let mut chat = Chat::start(host, &loaded, &options).await?;
    let replay_run_id = chat.run_id;
    // A replay is the host checking something, not a conversation anyone had.
    let _ = runs.hide(workspace, replay_run_id).await;

    let mut turns = Vec::with_capacity(inputs.len());
    let mut tokens_used = 0;
    for (input, before) in inputs.iter().zip(before) {
        let mut declined = Vec::new();
        let mut report = chat.send(&input.text, |_| {}).await;
        while let Ok(current) = &report {
            let Some(held) = current.held.clone() else {
                break;
            };
            declined.push(held.name);
            report = chat
                .decide(&held.call_id, false, Some(DECLINED_IN_REPLAY), |_| {})
                .await;
        }
        let (after, failure) = match report {
            Ok(report) => {
                tokens_used = report.tokens_used;
                let open = report.open();
                let turn = (report.reply, report.failure);
                if !open {
                    turns.push(ReplayTurn { message: input.text.clone(), before, after: turn.0, failure: turn.1, declined });
                    break;
                }
                turn
            }
            Err(error) => (String::new(), Some(error)),
        };
        let stop = failure.is_some();
        turns.push(ReplayTurn { message: input.text.clone(), before, after, failure, declined });
        if stop {
            break;
        }
    }
    let project_changed = runs
        .record(workspace, replay_run_id)
        .await
        .map(|replayed| replayed.snapshot_checksum != record.snapshot_checksum)
        .unwrap_or(true);
    chat.stop().await;
    Ok(ReplayReport {
        run_id,
        replay_run_id,
        project_id: record.project_id,
        revision_before: record.project_revision,
        revision_after: loaded.revision.revision,
        project_changed,
        scripted,
        turns,
        tokens_used,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use adk_studio_core::{GENERATED_TARGET_PROTOCOL_VERSION, TargetEvent, TargetEventKind};

    fn chunk(sequence: u64, text: &str) -> TargetEvent {
        TargetEvent {
            protocol_version: GENERATED_TARGET_PROTOCOL_VERSION.into(),
            request_id: None,
            session_id: Some(Uuid::nil()),
            sequence,
            event: TargetEventKind::OutputChunk { text: text.into() },
        }
    }

    #[test]
    fn each_reply_belongs_to_the_message_before_it() {
        let events = vec![chunk(1, "ready"), chunk(3, "Hello "), chunk(4, "there."), chunk(7, "It is Wanjiru.")];
        // Messages sent after sequence 2 and after sequence 5.
        assert_eq!(
            replies_by_turn(&events, &[2, 5]),
            vec!["Hello there.".to_string(), "It is Wanjiru.".to_string()]
        );
        assert_eq!(replies_by_turn(&events, &[]), Vec::<String>::new());
    }

    #[test]
    fn the_summary_says_what_moved() {
        let turn = |before: &str, after: &str| ReplayTurn {
            message: "m".into(),
            before: before.into(),
            after: after.into(),
            failure: None,
            declined: Vec::new(),
        };
        let report = |turns: Vec<ReplayTurn>| ReplayReport {
            run_id: Uuid::nil(),
            replay_run_id: Uuid::nil(),
            project_id: Uuid::nil(),
            revision_before: 1,
            revision_after: 2,
            project_changed: true,
            scripted: true,
            turns,
            tokens_used: 0,
        };
        assert_eq!(report(vec![turn("a", "a ")]).summary(), "the answer is the same");
        assert_eq!(report(vec![turn("a", "b")]).summary(), "the answer changed");
        assert_eq!(report(vec![turn("a", "b"), turn("c", "c"), turn("d", "e")]).summary(), "2 of 3 answers changed");
        let mut failed = turn("a", "");
        failed.failure = Some("boom".into());
        assert_eq!(report(vec![turn("a", "a"), failed]).summary(), "1 of 2 answers changed, 1 failed");
    }
}
