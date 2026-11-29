//! Versioned control protocol shared by Studio hosts and generated targets.
//!
//! Messages are newline-delimited JSON on a local worker transport. The
//! envelope is transport-neutral so the same contract can later travel over a
//! WebSocket to an independently hosted target.

use crate::{JsonValue, Sha256Digest};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Current generated-target protocol version.
///
/// 1.1 added the `steer` command and event. Compatibility is exact, so a
/// target built for 1.0 is refused at the handshake instead of being sent a
/// command it does not know.
pub const GENERATED_TARGET_PROTOCOL_VERSION: &str = "1.1";

/// Host command sent to a generated target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetCommand {
    pub protocol_version: String,
    pub request_id: Uuid,
    #[serde(flatten)]
    pub command: TargetCommandKind,
}

impl TargetCommand {
    /// Construct a command using the current protocol version.
    pub fn new(command: TargetCommandKind) -> Self {
        Self {
            protocol_version: GENERATED_TARGET_PROTOCOL_VERSION.into(),
            request_id: Uuid::now_v7(),
            command,
        }
    }

    /// Reject a different major or minor contract before interpreting it.
    pub fn validate_version(&self) -> Result<(), ProtocolError> {
        validate_protocol_version(&self.protocol_version)
    }
}

/// Complete command surface required of a generated target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", content = "payload", rename_all = "snake_case")]
pub enum TargetCommandKind {
    Handshake {
        host: String,
    },
    DescribeEntrypoints,
    StartSession(StartTargetSession),
    Input(TargetInput),
    Cancel {
        session_id: Uuid,
        reason: Option<String>,
    },
    InterruptResponse {
        session_id: Uuid,
        interrupt_id: Uuid,
        response: JsonValue,
    },
    Resume {
        session_id: Uuid,
        checkpoint_id: Option<Uuid>,
    },
    /// A message for the turn that is running now. The target queues it for
    /// the next safe point of that turn and answers with a `steer` event; it
    /// never starts a turn.
    Steer {
        session_id: Uuid,
        text: String,
    },
    /// A person's answer to a tool call the target is holding. The target
    /// answers with a `tool_approval` event carrying this command's request id.
    ToolDecision {
        session_id: Uuid,
        call_id: String,
        allow: bool,
        /// Why not, in the person's words. The model is told.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Earlier turns of a conversation, for a session that continues one
    /// (after a restart, or picked up later). The target adds them to the
    /// session before its first turn, so the agent answers knowing them, and
    /// answers with a `trace` event (`phase: remembered`) carrying this
    /// command's request id.
    Remember {
        session_id: Uuid,
        turns: Vec<RememberedTurn>,
    },
    Health,
    Shutdown,
}

/// One earlier exchange: what the person said and what the agent replied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RememberedTurn {
    pub said: String,
    pub replied: String,
}

/// Immutable execution identity supplied before a target accepts input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartTargetSession {
    pub session_id: Uuid,
    pub app_name: String,
    pub user_id: String,
    pub entrypoint_id: Uuid,
    pub snapshot_id: Uuid,
    pub snapshot_checksum: Sha256Digest,
    pub build_id: String,
    pub entrypoint_manifest_checksum: Sha256Digest,
    pub binding_fingerprint: Sha256Digest,
    pub effective_policy_fingerprint: Sha256Digest,
}

/// One input turn. Secrets and infrastructure configuration are deliberately
/// absent; they are resolved into the worker environment by the host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetInput {
    pub session_id: Uuid,
    pub turn_id: Uuid,
    pub content: JsonValue,
    /// A form the agent drew, sent by the person: `{tool, args, surface_id,
    /// version, action_id, person}`. The turn carries the call the form's
    /// button names (adk-core's `RequestedCall`), as adk-surface delivers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_call: Option<JsonValue>,
}

/// Target response or runtime event emitted on stdout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetEvent {
    pub protocol_version: String,
    pub request_id: Option<Uuid>,
    pub session_id: Option<Uuid>,
    /// Monotonic per-session sequence. Process-level responses use zero.
    pub sequence: u64,
    #[serde(flatten)]
    pub event: TargetEventKind,
}

impl TargetEvent {
    /// Construct a process-level response to one host request.
    pub fn response(request_id: Uuid, event: TargetEventKind) -> Self {
        Self {
            protocol_version: GENERATED_TARGET_PROTOCOL_VERSION.into(),
            request_id: Some(request_id),
            session_id: None,
            sequence: 0,
            event,
        }
    }

    /// Construct an ordered session event.
    pub fn session(session_id: Uuid, sequence: u64, event: TargetEventKind) -> Self {
        Self {
            protocol_version: GENERATED_TARGET_PROTOCOL_VERSION.into(),
            request_id: None,
            session_id: Some(session_id),
            sequence,
            event,
        }
    }

    /// Validate the version and sequence rules that are independent of state.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        validate_protocol_version(&self.protocol_version)?;
        if self.session_id.is_some() && self.sequence == 0 {
            return Err(ProtocolError::InvalidSequence);
        }
        if self.session_id.is_none() && self.sequence != 0 {
            return Err(ProtocolError::InvalidSequence);
        }
        Ok(())
    }
}

/// Observable generated-target event surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", content = "payload", rename_all = "snake_case")]
pub enum TargetEventKind {
    Handshake(TargetHandshake),
    Entrypoints {
        entrypoints: Vec<TargetEntrypoint>,
    },
    SessionStarted {
        identity: StartTargetSession,
    },
    Trace {
        value: JsonValue,
    },
    Thinking {
        text: String,
    },
    OutputChunk {
        text: String,
    },
    ToolCall {
        name: String,
        arguments: JsonValue,
    },
    ToolResult {
        name: String,
        result: JsonValue,
    },
    StateChange {
        delta: BTreeMap<String, JsonValue>,
    },
    Interrupt {
        interrupt_id: Uuid,
        request: JsonValue,
    },
    Response {
        content: JsonValue,
    },
    Failure {
        code: String,
        message: String,
        retryable: bool,
    },
    Completed,
    Cancelled {
        reason: Option<String>,
    },
    Resumed {
        checkpoint_id: Option<Uuid>,
    },
    /// What became of a steering message. The answer to a `steer` command
    /// carries that command's request id; `delivered` and `returned` follow
    /// later with the same `steer_id`.
    Steer(TargetSteer),
    /// A tool call held for a person, and what became of it.
    ToolApproval(TargetToolApproval),
    Health {
        healthy: bool,
    },
    Shutdown,
}

/// One step in the life of a held tool call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetToolApproval {
    pub status: TargetToolApprovalStatus,
    /// Names the held call in the decision that answers it.
    pub call_id: String,
    /// The tool, on `requested`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What the tool would be called with, on `requested`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arguments: Option<JsonValue>,
    /// The agent that made the call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// Why the call was denied, or why the decision was not used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// What a held tool call is waiting for or what was decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetToolApprovalStatus {
    /// The call is held; the turn waits for a decision.
    Requested,
    Allowed,
    Denied,
    /// Nobody decided in time, so the call was denied.
    Expired,
    /// A decision named a call the target is not holding.
    Unknown,
}

/// One step in the life of a steering message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetSteer {
    pub status: TargetSteerStatus,
    /// The id the runtime gave the message once it was queued.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steer_id: Option<String>,
    /// Why the message was not queued, or what to do with one that came back.
    /// Never the message itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Outcome of a steering message, in the order a message can pass through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetSteerStatus {
    /// Queued on the running turn. Not yet seen by the model.
    Accepted,
    /// Saved to the session; the turn's next model call carries it.
    Delivered,
    /// The turn ended before a safe point took the message. It was not used.
    Returned,
    /// No turn is running for the session, so there is nothing to steer.
    NoActiveTurn,
    /// The runtime refused the message (empty, or screened out).
    Rejected,
}

/// Target identity returned during negotiation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetHandshake {
    pub target_name: String,
    pub target_version: String,
    pub protocol_version: String,
    pub capabilities: Vec<String>,
}

/// Public entrypoint advertised by the immutable generated target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetEntrypoint {
    pub id: Uuid,
    pub key: String,
    pub name: String,
    pub manifest_checksum: Sha256Digest,
}

/// Stable protocol validation failures.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProtocolError {
    #[error(
        "target_protocol_version_unsupported: expected {GENERATED_TARGET_PROTOCOL_VERSION}, received {0}"
    )]
    UnsupportedVersion(String),
    #[error(
        "target_protocol_sequence_invalid: session events start at one and process responses use zero"
    )]
    InvalidSequence,
}

/// Enforce exact protocol compatibility until a negotiated compatibility table
/// is introduced by a later protocol revision.
pub fn validate_protocol_version(version: &str) -> Result<(), ProtocolError> {
    if version == GENERATED_TARGET_PROTOCOL_VERSION {
        Ok(())
    } else {
        Err(ProtocolError::UnsupportedVersion(version.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_required_command_round_trips() {
        let session_id = Uuid::now_v7();
        let commands = vec![
            TargetCommandKind::Handshake {
                host: "studio-next".into(),
            },
            TargetCommandKind::DescribeEntrypoints,
            TargetCommandKind::Input(TargetInput {
                session_id,
                turn_id: Uuid::now_v7(),
                content: serde_json::json!({"text": "hello"}),
                requested_call: None,
            }),
            TargetCommandKind::Cancel {
                session_id,
                reason: Some("test".into()),
            },
            TargetCommandKind::InterruptResponse {
                session_id,
                interrupt_id: Uuid::now_v7(),
                response: serde_json::json!({"approved": true}),
            },
            TargetCommandKind::Resume {
                session_id,
                checkpoint_id: None,
            },
            TargetCommandKind::Steer {
                session_id,
                text: "use metric units".into(),
            },
            TargetCommandKind::ToolDecision {
                session_id,
                call_id: "call-1".into(),
                allow: false,
                reason: Some("not this folder".into()),
            },
            TargetCommandKind::Remember {
                session_id,
                turns: vec![RememberedTurn { said: "Hello".into(), replied: "Hi there.".into() }],
            },
            TargetCommandKind::Health,
            TargetCommandKind::Shutdown,
        ];
        for kind in commands {
            let command = TargetCommand::new(kind);
            let encoded = serde_json::to_string(&command).unwrap();
            let decoded: TargetCommand = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, command);
            decoded.validate_version().unwrap();
        }
    }

    #[test]
    fn a_steer_event_names_its_outcome_and_omits_what_it_does_not_know() {
        let event = TargetEvent::session(
            Uuid::now_v7(),
            4,
            TargetEventKind::Steer(TargetSteer {
                status: TargetSteerStatus::NoActiveTurn,
                steer_id: None,
                message: None,
            }),
        );
        let encoded = serde_json::to_value(&event).unwrap();
        assert_eq!(encoded["event"], "steer");
        assert_eq!(
            encoded["payload"],
            serde_json::json!({"status": "no_active_turn"})
        );
        let decoded: TargetEvent = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, event);
    }

    #[test]
    fn a_target_built_for_the_previous_protocol_is_refused() {
        assert!(matches!(
            validate_protocol_version("1.0"),
            Err(ProtocolError::UnsupportedVersion(_))
        ));
    }

    #[test]
    fn sequence_and_version_rules_fail_closed() {
        let mut event = TargetEvent::session(Uuid::now_v7(), 1, TargetEventKind::Completed);
        event.validate().unwrap();
        event.sequence = 0;
        assert_eq!(event.validate(), Err(ProtocolError::InvalidSequence));
        event.sequence = 1;
        event.protocol_version = "2.0".into();
        assert!(matches!(
            event.validate(),
            Err(ProtocolError::UnsupportedVersion(_))
        ));
    }
}
