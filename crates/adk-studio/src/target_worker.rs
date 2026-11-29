//! Provider-free generated-target protocol worker used by conformance tests.
//!
//! Real native bundles implement the same wire contract. This worker is kept
//! deliberately deterministic so protocol, cancellation, and host isolation
//! can be tested without a model credential.

use adk_managed::{
    DefaultManagedAgentRuntime, ManagedAgentRuntime, ManagedOwner, ModelResolver, ResolverError,
    ResolverResult, SessionHandle,
    types::{
        ContentBlock, ManagedAgentDef, ModelRef, Provider, SessionEvent, ToolConfig, UserEvent,
    },
};
use adk_studio_core::{
    AgentSpec, ExecutionSnapshotContent, GENERATED_TARGET_PROTOCOL_VERSION, InstructionBinding,
    SnapshotTarget, StartTargetSession, TargetCommand, TargetCommandKind, TargetEntrypoint,
    TargetEvent, TargetEventKind, TargetHandshake, TargetSteer, TargetSteerStatus, ToolSpec,
};
use async_trait::async_trait;
use futures::StreamExt;
use std::{collections::BTreeMap, sync::Arc};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use uuid::Uuid;

/// Run the newline-delimited protocol worker against one immutable snapshot.
pub async fn serve_snapshot(snapshot_path: &std::path::Path) -> anyhow::Result<()> {
    let bytes = tokio::fs::read(snapshot_path).await?;
    let snapshot: ExecutionSnapshotContent = serde_json::from_slice(&bytes)?;
    let stdin = BufReader::new(tokio::io::stdin());
    let mut lines = stdin.lines();
    let mut stdout = tokio::io::stdout();
    let mut sessions = BTreeMap::<Uuid, WorkerSession>::new();

    while let Some(line) = lines.next_line().await? {
        let command: TargetCommand = match serde_json::from_str(&line) {
            Ok(command) => command,
            Err(error) => {
                write_event(
                    &mut stdout,
                    &TargetEvent::response(
                        Uuid::nil(),
                        TargetEventKind::Failure {
                            code: "target_protocol_command_invalid".into(),
                            message: error.to_string(),
                            retryable: false,
                        },
                    ),
                )
                .await?;
                continue;
            }
        };
        if let Err(error) = command.validate_version() {
            write_event(
                &mut stdout,
                &TargetEvent::response(
                    command.request_id,
                    TargetEventKind::Failure {
                        code: "target_protocol_version_unsupported".into(),
                        message: error.to_string(),
                        retryable: false,
                    },
                ),
            )
            .await?;
            continue;
        }
        match command.command {
            TargetCommandKind::Handshake { .. } => {
                write_event(
                    &mut stdout,
                    &TargetEvent::response(
                        command.request_id,
                        TargetEventKind::Handshake(TargetHandshake {
                            target_name: snapshot.source.name.clone(),
                            target_version: snapshot.snapshot_checksum.as_str()[..12].into(),
                            protocol_version: GENERATED_TARGET_PROTOCOL_VERSION.into(),
                            capabilities: if snapshot.target == SnapshotTarget::Managed {
                                vec![
                                    "adk_managed".into(),
                                    "replay".into(),
                                    "cancellation".into(),
                                    "resume".into(),
                                ]
                            } else {
                                vec!["scripted_turn".into(), "cancellation".into()]
                            },
                        }),
                    ),
                )
                .await?;
            }
            TargetCommandKind::DescribeEntrypoints => {
                let entrypoints = snapshot
                    .entrypoints
                    .values()
                    .map(|entrypoint| TargetEntrypoint {
                        id: entrypoint.entrypoint_id,
                        key: entrypoint.key.to_string(),
                        name: snapshot.source.entrypoints[&entrypoint.entrypoint_id]
                            .name
                            .clone(),
                        manifest_checksum: entrypoint.manifest_checksum.clone(),
                    })
                    .collect();
                write_event(
                    &mut stdout,
                    &TargetEvent::response(
                        command.request_id,
                        TargetEventKind::Entrypoints { entrypoints },
                    ),
                )
                .await?;
            }
            TargetCommandKind::StartSession(identity) => {
                let event = if identity.snapshot_checksum != snapshot.snapshot_checksum
                    || !snapshot.entrypoints.contains_key(&identity.entrypoint_id)
                {
                    TargetEvent::response(
                        command.request_id,
                        TargetEventKind::Failure {
                            code: "target_session_identity_mismatch".into(),
                            message: "session identity does not match this generated target".into(),
                            retryable: false,
                        },
                    )
                } else {
                    let mut session = WorkerSession::new(identity.clone());
                    if snapshot.target == SnapshotTarget::Managed {
                        match start_managed(&snapshot, &identity).await {
                            Ok(managed) => session.managed = Some(managed),
                            Err(error) => {
                                write_event(
                                    &mut stdout,
                                    &TargetEvent::response(
                                        command.request_id,
                                        TargetEventKind::Failure {
                                            code: "managed_session_start_failed".into(),
                                            message: error.to_string(),
                                            retryable: false,
                                        },
                                    ),
                                )
                                .await?;
                                continue;
                            }
                        }
                    }
                    sessions.insert(identity.session_id, session);
                    TargetEvent {
                        request_id: Some(command.request_id),
                        ..TargetEvent::session(
                            identity.session_id,
                            1,
                            TargetEventKind::SessionStarted { identity },
                        )
                    }
                };
                write_event(&mut stdout, &event).await?;
            }
            TargetCommandKind::Input(input) => {
                let Some(session) = sessions.get_mut(&input.session_id) else {
                    write_missing_session(&mut stdout, command.request_id).await?;
                    continue;
                };
                session.emit(&mut stdout, TargetEventKind::Trace {
                    value: serde_json::json!({"turn_id": input.turn_id, "phase": "input_received"}),
                }).await?;
                let text = input
                    .content
                    .get("text")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                if session.managed.is_some() {
                    session.managed_turn(&mut stdout, text).await?;
                    continue;
                }
                let response = format!("Scripted response: {text}");
                session
                    .emit(
                        &mut stdout,
                        TargetEventKind::OutputChunk {
                            text: response.clone(),
                        },
                    )
                    .await?;
                // One scripted model call. It reports a word count as its
                // usage so a host can be held to a token ceiling without a
                // provider: deterministic, and never mistaken for a real bill.
                let tokens = text.split_whitespace().count() + response.split_whitespace().count();
                session
                    .emit(
                        &mut stdout,
                        TargetEventKind::Trace {
                            value: serde_json::json!({"phase": "usage", "total_tokens": tokens}),
                        },
                    )
                    .await?;
                session
                    .emit(
                        &mut stdout,
                        TargetEventKind::Response {
                            content: serde_json::json!({"text": response}),
                        },
                    )
                    .await?;
                session
                    .emit(&mut stdout, TargetEventKind::Completed)
                    .await?;
            }
            TargetCommandKind::Cancel { session_id, reason } => {
                let Some(session) = sessions.get_mut(&session_id) else {
                    write_missing_session(&mut stdout, command.request_id).await?;
                    continue;
                };
                if let Some(managed) = &session.managed {
                    managed.runtime.interrupt(&managed.handle).await?;
                }
                session
                    .emit(&mut stdout, TargetEventKind::Cancelled { reason })
                    .await?;
            }
            TargetCommandKind::InterruptResponse {
                session_id,
                interrupt_id,
                response,
            } => {
                let Some(session) = sessions.get_mut(&session_id) else {
                    write_missing_session(&mut stdout, command.request_id).await?;
                    continue;
                };
                if let Some(managed) = &session.managed {
                    let custom_tool_use_id = managed
                        .interrupts
                        .get(&interrupt_id)
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("managed interrupt is no longer pending"))?;
                    managed
                        .runtime
                        .send_event(
                            &managed.handle,
                            UserEvent::CustomToolResult {
                                custom_tool_use_id,
                                content: vec![ContentBlock::Text {
                                    text: response.to_string(),
                                }],
                            },
                        )
                        .await?;
                }
                session
                    .emit(
                        &mut stdout,
                        TargetEventKind::Trace {
                            value: serde_json::json!({
                                "phase": "interrupt_response",
                                "interrupt_id": interrupt_id,
                                "response": response,
                            }),
                        },
                    )
                    .await?;
            }
            TargetCommandKind::Resume {
                session_id,
                checkpoint_id,
            } => {
                let Some(session) = sessions.get_mut(&session_id) else {
                    write_missing_session(&mut stdout, command.request_id).await?;
                    continue;
                };
                if let Some(managed) = &session.managed {
                    managed.runtime.resume(&managed.handle).await?;
                }
                session
                    .emit(&mut stdout, TargetEventKind::Resumed { checkpoint_id })
                    .await?;
            }
            TargetCommandKind::ToolDecision {
                session_id,
                call_id,
                ..
            } => {
                let Some(session) = sessions.get_mut(&session_id) else {
                    write_missing_session(&mut stdout, command.request_id).await?;
                    continue;
                };
                // This worker never holds a tool call, so no decision has one to answer.
                session.sequence += 1;
                write_event(
                    &mut stdout,
                    &TargetEvent {
                        request_id: Some(command.request_id),
                        ..TargetEvent::session(
                            session_id,
                            session.sequence,
                            TargetEventKind::ToolApproval(adk_studio_core::TargetToolApproval {
                                status: adk_studio_core::TargetToolApprovalStatus::Unknown,
                                call_id,
                                name: None,
                                arguments: None,
                                node: None,
                                reason: Some("this target does not hold tool calls".into()),
                            }),
                        )
                    },
                )
                .await?;
            }
            TargetCommandKind::Remember { session_id, turns } => {
                let Some(session) = sessions.get_mut(&session_id) else {
                    write_missing_session(&mut stdout, command.request_id).await?;
                    continue;
                };
                // This worker answers from its snapshot alone and keeps no
                // conversation, so there is nothing to add the turns to.
                session.sequence += 1;
                write_event(
                    &mut stdout,
                    &TargetEvent {
                        request_id: Some(command.request_id),
                        ..TargetEvent::session(
                            session_id,
                            session.sequence,
                            TargetEventKind::Trace {
                                value: serde_json::json!({ "phase": "remembered", "count": 0, "offered": turns.len() }),
                            },
                        )
                    },
                )
                .await?;
            }
            TargetCommandKind::Steer { session_id, .. } => {
                let Some(session) = sessions.get_mut(&session_id) else {
                    write_missing_session(&mut stdout, command.request_id).await?;
                    continue;
                };
                // This worker runs a turn to its end before it reads the next
                // command, so by the time a steer is read no turn is running.
                session.sequence += 1;
                write_event(
                    &mut stdout,
                    &TargetEvent {
                        request_id: Some(command.request_id),
                        ..TargetEvent::session(
                            session_id,
                            session.sequence,
                            TargetEventKind::Steer(TargetSteer {
                                status: TargetSteerStatus::NoActiveTurn,
                                steer_id: None,
                                message: None,
                            }),
                        )
                    },
                )
                .await?;
            }
            TargetCommandKind::Health => {
                write_event(
                    &mut stdout,
                    &TargetEvent::response(
                        command.request_id,
                        TargetEventKind::Health { healthy: true },
                    ),
                )
                .await?;
            }
            TargetCommandKind::Shutdown => {
                for session in sessions.values() {
                    if let Some(managed) = &session.managed {
                        let _ = managed.runtime.archive(&managed.handle).await;
                    }
                }
                write_event(
                    &mut stdout,
                    &TargetEvent::response(command.request_id, TargetEventKind::Shutdown),
                )
                .await?;
                break;
            }
        }
    }
    Ok(())
}

struct WorkerSession {
    identity: StartTargetSession,
    sequence: u64,
    managed: Option<ManagedWorkerSession>,
}

impl WorkerSession {
    fn new(identity: StartTargetSession) -> Self {
        Self {
            identity,
            sequence: 1,
            managed: None,
        }
    }

    async fn managed_turn(
        &mut self,
        stdout: &mut tokio::io::Stdout,
        text: &str,
    ) -> anyhow::Result<()> {
        let (runtime, handle, last_sequence) = {
            let managed = self.managed.as_ref().expect("managed target checked");
            (
                managed.runtime.clone(),
                managed.handle.clone(),
                managed.last_sequence,
            )
        };
        let mut stream = runtime.stream_events(&handle, Some(last_sequence)).await?;
        runtime
            .send_event(
                &handle,
                UserEvent::Message {
                    content: vec![ContentBlock::Text { text: text.into() }],
                },
            )
            .await?;
        loop {
            let event = tokio::time::timeout(std::time::Duration::from_secs(120), stream.next())
                .await
                .map_err(|_| anyhow::anyhow!("managed turn timed out"))?
                .ok_or_else(|| anyhow::anyhow!("managed event stream closed"))?;
            let sequence = managed_sequence(&event);
            self.managed
                .as_mut()
                .expect("managed target checked")
                .last_sequence = sequence;
            match event {
                SessionEvent::StatusIdle { usage, .. } => {
                    self.emit(
                        stdout,
                        TargetEventKind::Trace {
                            value: serde_json::json!({"phase": "turn_completed", "usage": usage}),
                        },
                    )
                    .await?;
                    self.emit(stdout, TargetEventKind::Completed).await?;
                    break;
                }
                SessionEvent::Error { code, message, .. } => {
                    self.emit(
                        stdout,
                        TargetEventKind::Failure {
                            code,
                            message,
                            retryable: false,
                        },
                    )
                    .await?;
                    break;
                }
                other => {
                    let target = {
                        let managed = self.managed.as_mut().expect("managed target checked");
                        managed_event(other, &mut managed.interrupts)
                    };
                    self.emit(stdout, target).await?;
                }
            }
        }
        Ok(())
    }

    async fn emit(
        &mut self,
        stdout: &mut tokio::io::Stdout,
        event: TargetEventKind,
    ) -> anyhow::Result<()> {
        self.sequence += 1;
        write_event(
            stdout,
            &TargetEvent::session(self.identity.session_id, self.sequence, event),
        )
        .await
    }
}

struct ManagedWorkerSession {
    runtime: Arc<dyn ManagedAgentRuntime>,
    handle: SessionHandle,
    last_sequence: u64,
    interrupts: BTreeMap<Uuid, String>,
}

async fn start_managed(
    snapshot: &ExecutionSnapshotContent,
    identity: &StartTargetSession,
) -> anyhow::Result<ManagedWorkerSession> {
    let (definition, provider, model, credential_variable) =
        managed_definition(snapshot, identity)?;
    let api_key = credential_variable
        .as_ref()
        .map(|variable| {
            std::env::var(variable)
                .map_err(|_| anyhow::anyhow!("managed model credential `{variable}` is missing"))
        })
        .transpose()?;
    let resolver = Arc::new(BoundModelResolver {
        provider,
        model,
        api_key,
    });
    let runtime: Arc<dyn ManagedAgentRuntime> = Arc::new(DefaultManagedAgentRuntime::new(
        resolver,
        Arc::new(adk_session::InMemorySessionService::new()),
    ));
    let agent = runtime.create(definition).await?;
    let owner = ManagedOwner::new(&identity.app_name, &identity.user_id)?;
    let handle = runtime.start_session(&agent, &owner, None).await?;
    Ok(ManagedWorkerSession {
        runtime,
        handle,
        last_sequence: 0,
        interrupts: BTreeMap::new(),
    })
}

fn managed_definition(
    snapshot: &ExecutionSnapshotContent,
    identity: &StartTargetSession,
) -> anyhow::Result<(ManagedAgentDef, Provider, String, Option<String>)> {
    let manifest = snapshot
        .entrypoints
        .get(&identity.entrypoint_id)
        .ok_or_else(|| anyhow::anyhow!("managed entrypoint is absent"))?;
    let agent = snapshot
        .source
        .agents
        .get(&manifest.root.component_id)
        .ok_or_else(|| anyhow::anyhow!("managed entrypoint root must be a local agent"))?;
    let AgentSpec::Llm(spec) = &agent.spec else {
        anyhow::bail!("managed target currently requires an LLM agent root")
    };
    let provider = match spec.core.model.provider.as_str() {
        "openai" => Provider::Openai,
        "gemini" | "google" => Provider::Gemini,
        "anthropic" => Provider::Anthropic,
        "ollama" => Provider::Ollama,
        other => anyhow::bail!("managed provider `{other}` is not supported by adk-managed"),
    };
    let instruction = match &spec.core.prompt.instruction {
        InstructionBinding::Static(value) | InstructionBinding::Template(value) => value.clone(),
        InstructionBinding::Extension(_) => {
            anyhow::bail!("managed instruction extensions require the native target")
        }
    };
    let tools = spec
        .core
        .tools
        .iter()
        .map(|reference| {
            let tool = snapshot
                .source
                .tools
                .get(&reference.tool_id)
                .ok_or_else(|| anyhow::anyhow!("managed tool `{}` is absent", reference.tool_id))?;
            Ok(match &tool.spec {
                ToolSpec::Builtin { adapter, .. } if adapter.as_str() == "bash" => {
                    ToolConfig::Bash {}
                }
                ToolSpec::Builtin { adapter, .. } if adapter.as_str() == "filesystem" => {
                    ToolConfig::Filesystem {}
                }
                ToolSpec::Builtin { adapter, .. } if adapter.as_str() == "web_search" => {
                    ToolConfig::WebSearch {}
                }
                ToolSpec::Builtin { adapter, .. } if adapter.as_str() == "web_fetch" => {
                    ToolConfig::WebFetch {}
                }
                ToolSpec::Builtin { adapter, .. } if adapter.as_str() == "code_execution" => {
                    ToolConfig::CodeExecution {}
                }
                _ => ToolConfig::Custom {
                    name: tool.key.to_string(),
                    description: Some(tool.description.clone()),
                    input_schema: tool.input_schema.clone(),
                },
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let definition = ManagedAgentDef::new(
        &agent.name,
        ModelRef::Structured {
            provider,
            model: adk_managed::types::ModelConfig::Name(spec.core.model.model.clone()),
            speed: None,
        },
    )
    .with_system(instruction)
    .with_description(&agent.description)
    .with_tools(tools);
    let credential_variable = spec.core.model.credential.as_ref().map(|credential| {
        crate::local_run::environment_variable_for_credential(credential.key.as_str())
    });
    Ok((
        definition,
        provider,
        spec.core.model.model.clone(),
        credential_variable,
    ))
}

struct BoundModelResolver {
    provider: Provider,
    model: String,
    api_key: Option<String>,
}

#[async_trait]
impl ModelResolver for BoundModelResolver {
    async fn resolve(&self, _model_ref: &ModelRef) -> ResolverResult<Arc<dyn adk_core::Llm>> {
        let failure = |reason: String| ResolverError::ConstructionFailed {
            provider: self.provider,
            reason,
        };
        match self.provider {
            Provider::Openai => {
                let key = self
                    .api_key
                    .clone()
                    .ok_or_else(|| failure("OpenAI credential missing".into()))?;
                // The person's own OpenAI-compatible endpoint, when set.
                match crate::endpoints::base_url("openai").map_err(failure)? {
                    Some(url) => adk_model::OpenAIClient::compatible(key, url, &self.model),
                    None => adk_model::OpenAIClient::new(adk_model::OpenAIConfig::new(
                        key,
                        &self.model,
                    )),
                }
                .map(|model| Arc::new(model) as Arc<dyn adk_core::Llm>)
                .map_err(|error| failure(error.to_string()))
            }
            Provider::Gemini => {
                let key = self
                    .api_key
                    .clone()
                    .ok_or_else(|| failure("Gemini credential missing".into()))?;
                adk_model::GeminiModel::new(key, &self.model)
                    .map(|model| Arc::new(model) as Arc<dyn adk_core::Llm>)
                    .map_err(|error| failure(error.to_string()))
            }
            Provider::Anthropic => {
                let key = self
                    .api_key
                    .clone()
                    .ok_or_else(|| failure("Anthropic credential missing".into()))?;
                let mut config = adk_model::anthropic::AnthropicConfig::new(key, &self.model);
                if let Some(url) = crate::endpoints::base_url("anthropic").map_err(failure)? {
                    config = config.with_base_url(url);
                }
                adk_model::AnthropicClient::new(config)
                .map(|model| Arc::new(model) as Arc<dyn adk_core::Llm>)
                .map_err(|error| failure(error.to_string()))
            }
            Provider::Ollama => {
                adk_model::OllamaModel::new(adk_model::OllamaConfig::new(&self.model))
                    .map(|model| Arc::new(model) as Arc<dyn adk_core::Llm>)
                    .map_err(|error| failure(error.to_string()))
            }
            Provider::OpenaiCompatible => Err(failure(
                "OpenAI-compatible Preview requires an explicit endpoint adapter".into(),
            )),
        }
    }
}

fn managed_sequence(event: &SessionEvent) -> u64 {
    match event {
        SessionEvent::Message { seq, .. }
        | SessionEvent::ToolUse { seq, .. }
        | SessionEvent::CustomToolUse { seq, .. }
        | SessionEvent::McpToolUse { seq, .. }
        | SessionEvent::StatusRunning { seq }
        | SessionEvent::StatusIdle { seq, .. }
        | SessionEvent::Error { seq, .. } => *seq,
        _ => 0,
    }
}

fn managed_event(event: SessionEvent, interrupts: &mut BTreeMap<Uuid, String>) -> TargetEventKind {
    match event {
        SessionEvent::Message { content, .. } => TargetEventKind::Response {
            content: serde_json::json!({"content": content}),
        },
        SessionEvent::ToolUse { name, input, .. }
        | SessionEvent::McpToolUse { name, input, .. } => TargetEventKind::ToolCall {
            name,
            arguments: input,
        },
        SessionEvent::CustomToolUse {
            custom_tool_use_id,
            name,
            input,
            ..
        } => {
            let interrupt_id = Uuid::now_v7();
            interrupts.insert(interrupt_id, custom_tool_use_id);
            TargetEventKind::Interrupt {
                interrupt_id,
                request: serde_json::json!({"tool": name, "arguments": input}),
            }
        }
        SessionEvent::StatusRunning { .. } => TargetEventKind::Thinking {
            text: "managed runtime processing".into(),
        },
        SessionEvent::StatusIdle { .. } | SessionEvent::Error { .. } => {
            unreachable!("terminal managed events are handled by the session loop")
        }
        _ => TargetEventKind::Trace {
            value: serde_json::json!({"phase": "managed_event"}),
        },
    }
}

async fn write_missing_session(
    stdout: &mut tokio::io::Stdout,
    request_id: Uuid,
) -> anyhow::Result<()> {
    write_event(
        stdout,
        &TargetEvent::response(
            request_id,
            TargetEventKind::Failure {
                code: "target_session_missing".into(),
                message: "session is not active in this target".into(),
                retryable: false,
            },
        ),
    )
    .await
}

async fn write_event(stdout: &mut tokio::io::Stdout, event: &TargetEvent) -> anyhow::Result<()> {
    stdout.write_all(&serde_json::to_vec(event)?).await?;
    stdout.write_all(b"\n").await?;
    stdout.flush().await?;
    Ok(())
}
