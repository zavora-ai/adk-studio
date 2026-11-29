//! Talking to a project's agent from outside the canvas.
//!
//! Designing an agent is half of the work; the other half is using it. The
//! Console in the UI starts a run and holds a conversation with it. This is
//! the same conversation for the command line and for coding agents: it goes
//! through the same routes the Console calls, so a build, a missing key, a
//! budget or a tool call behaves identically on every surface.

use crate::local_host::LocalHost;
use crate::store::{LoadedProject, WorkspaceScope};
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use serde::Serialize;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

/// One thing that happened during a turn, in the order it happened.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TurnEvent {
    /// A piece of the reply as the model produced it.
    Text { text: String },
    ToolCall { name: String, arguments: Value },
    ToolResult { name: String, result: Value },
    /// The agent wants to use a tool and is waiting to be allowed.
    Held { call_id: String, name: String, arguments: Value },
    /// A held call was allowed, denied, or left unanswered until it expired.
    Decided { call_id: String, allowed: bool, reason: Option<String> },
    /// The turn failed; the message is the target's own.
    Failure { code: String, message: String },
    /// The agent drew a form or card. `text` is the drawing in plain text;
    /// send a form with `Chat::send_form` (or `form` on `studio_talk`).
    Drawn { surface_id: String, version: u64, text: String },
    /// A router chose where the message goes (`to` is the route's label).
    Routed { to: String },
}

/// The line ADK-Rust's model router writes when it picks a route:
/// `[Routing to: billing]`. Shown as a step, not as part of the reply.
pub fn routed_to(text: &str) -> Option<&str> {
    text.trim()
        .strip_prefix("[Routing to:")
        .and_then(|rest| rest.strip_suffix(']'))
        .map(str::trim)
        .filter(|label| !label.is_empty())
}

/// A tool call the agent is waiting to be allowed to make.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HeldCall {
    pub call_id: String,
    pub name: String,
    pub arguments: Value,
}

/// What one message to the agent produced.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TurnReport {
    pub run_id: Uuid,
    /// The agent's whole reply.
    pub reply: String,
    /// Tool calls and results, in order.
    pub steps: Vec<TurnEvent>,
    pub failure: Option<String>,
    /// Set when the turn is not over: the agent is waiting for this tool call
    /// to be allowed or denied. `reply` and `steps` are what happened so far.
    pub held: Option<HeldCall>,
    /// Tokens the run has spent so far, and its ceiling when it has one.
    pub tokens_used: u64,
    pub max_tokens: Option<u64>,
    /// The run's status after the turn.
    pub status: String,
}

impl TurnReport {
    /// Whether the run will take another message. A finished turn leaves a
    /// conversation `completed` or `ready`; only a failed or stopped run is over.
    pub fn open(&self) -> bool {
        self.failure.is_none() && !matches!(self.status.as_str(), "failed" | "stopped" | "unknown")
    }
}

/// A live conversation with one entrypoint of a project.
pub struct Chat {
    host: LocalHost,
    pub run_id: Uuid,
    pub entrypoint: String,
    cursor: u64,
    /// The turn in flight: its request, and what it has produced so far.
    turn: Option<Turn>,
}

struct Turn {
    request: tokio::task::JoinHandle<Result<Value, String>>,
    seen: Vec<TurnEvent>,
    /// Held calls already reported to the caller, so each is asked about once.
    asked: Vec<String>,
}

/// How to start a conversation.
#[derive(Debug, Default, Clone)]
pub struct ChatOptions {
    /// Entrypoint key or name. Optional when the project has one.
    pub entrypoint: Option<String>,
    /// Use the scripted model: no provider key, no cost, a canned reply.
    pub scripted: bool,
    pub max_tokens: Option<u64>,
    /// With `scripted`: one real tool call the scripted model makes before
    /// its reply, as `{ "name": ..., "arguments": {...} }`. This is how a tool
    /// server or an approval is tried without a provider.
    pub scripted_tool_call: Option<Value>,
}

async fn call(host: &LocalHost, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    let request = Request::builder()
        .method(method)
        .uri(format!("{}{path}", crate::server::CANONICAL_MOUNT_PREFIX))
        .header("host", "127.0.0.1")
        .header("content-type", "application/json")
        .body(Body::from(body.map(|body| body.to_string()).unwrap_or_default()))
        .map_err(|error| error.to_string())?;
    let response = host.router().oneshot(request).await.map_err(|error| error.to_string())?;
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .map_err(|error| error.to_string())?
        .to_bytes();
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if status.is_success() {
        return Ok(value);
    }
    Err(explain(&value, status.as_u16()))
}

/// The server's refusal in words for someone at a terminal, who has no
/// "open the credentials vault" button to press.
fn explain(body: &Value, status: u16) -> String {
    let text = |key: &str| body[key].as_str().unwrap_or_default();
    match text("code") {
        "run_binding_missing" => {
            let name = match text("credential_name") {
                "" => text("binding_key"),
                name => name,
            };
            format!(
                "this project needs `{name}`, which is not set. Export it as an environment variable \
                 (for a model key: ANTHROPIC_API_KEY, OPENAI_API_KEY or GOOGLE_API_KEY) and try again, \
                 or use --scripted to run without a provider"
            )
        }
        "run_token_budget_exceeded" => format!(
            "the run reached its token ceiling ({} of {}); start a new run to go on",
            body["tokens_used"], body["max_tokens"]
        ),
        _ => match (text("message"), text("error")) {
            ("", "") => format!("the request was refused ({status})"),
            ("", error) => error.to_owned(),
            (message, _) => message.to_owned(),
        },
    }
}

pub(crate) fn pick_entrypoint(loaded: &LoadedProject, wanted: Option<&str>) -> Result<(Uuid, String), String> {
    let entrypoints = &loaded.revision.bundle.project.entrypoints;
    let names = || {
        entrypoints
            .values()
            .map(|entrypoint| entrypoint.key.as_str().to_owned())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match wanted {
        Some(wanted) => entrypoints
            .iter()
            .find(|(id, entrypoint)| {
                entrypoint.key.as_str() == wanted
                    || entrypoint.name.eq_ignore_ascii_case(wanted)
                    || id.to_string() == wanted
            })
            .map(|(id, entrypoint)| (*id, entrypoint.name.clone()))
            .ok_or_else(|| format!("no entrypoint `{wanted}` in this project (it has: {})", names())),
        None => match entrypoints.len() {
            0 => Err("this project has no entrypoint, so there is nothing to talk to. Add a trigger on the canvas".into()),
            1 => {
                let (id, entrypoint) = entrypoints.iter().next().expect("one entrypoint");
                Ok((*id, entrypoint.name.clone()))
            }
            _ => Err(format!("this project has several entrypoints; name one of: {}", names())),
        },
    }
}

fn turn_event(event: &adk_studio_core::TargetEvent) -> Option<TurnEvent> {
    // The wire form is the one every client reads: `{ event, payload }`.
    let wire = serde_json::to_value(event).ok()?;
    let payload = &wire["payload"];
    let text = |key: &str| payload[key].as_str().unwrap_or_default().to_owned();
    match wire["event"].as_str()? {
        "output_chunk" => Some(match routed_to(payload["text"].as_str().unwrap_or_default()) {
            Some(label) => TurnEvent::Routed { to: label.to_owned() },
            None => TurnEvent::Text { text: text("text") },
        }),
        "tool_call" => Some(TurnEvent::ToolCall { name: text("name"), arguments: payload["arguments"].clone() }),
        "tool_result" if payload["result"]["drawn"].is_object() => {
            let drawing = crate::drawn::drawings_in(std::slice::from_ref(event)).into_iter().next()?;
            Some(TurnEvent::Drawn {
                surface_id: drawing.surface_id.clone(),
                version: drawing.version,
                text: crate::drawn::describe(&drawing),
            })
        }
        "tool_result" => Some(TurnEvent::ToolResult { name: text("name"), result: payload["result"].clone() }),
        "tool_approval" => match payload["status"].as_str()? {
            "requested" => Some(TurnEvent::Held {
                call_id: text("call_id"),
                name: text("name"),
                arguments: payload["arguments"].clone(),
            }),
            status @ ("allowed" | "denied" | "expired") => Some(TurnEvent::Decided {
                call_id: text("call_id"),
                allowed: status == "allowed",
                reason: payload["reason"].as_str().map(str::to_owned),
            }),
            _ => None,
        },
        "failure" => Some(TurnEvent::Failure { code: text("code"), message: text("message") }),
        _ => None,
    }
}

impl Chat {
    /// Build the project if needed and start a run of one entrypoint. This is
    /// the slow step the first time: the project compiles to a native target.
    /// Continue an earlier conversation (run `run_id`, ended or not): a new
    /// run of the same entrypoint, on the project as it is now, told what was
    /// said. Returns the chat, its project and how many exchanges it took.
    pub async fn continue_from(
        host: &LocalHost,
        run_id: Uuid,
        scripted: bool,
    ) -> Result<(Self, LoadedProject, u64), String> {
        use crate::store::{RevisionedProjectStore, WorkspaceScope};
        let workspace = WorkspaceScope::local();
        let runs = &host.studio.runs;
        let record = runs
            .record(workspace, run_id)
            .await
            .map_err(|_| format!("no run `{run_id}` in this workspace's history"))?;
        let inputs = runs.inputs(workspace, run_id).await.unwrap_or_default();
        if inputs.iter().any(|input| input.text == "[redacted]") {
            return Err("that run's history was kept without its messages (ADK_STUDIO_RUN_HISTORY=redacted), so it cannot be continued".into());
        }
        let events = runs.events(workspace, run_id, 0).await.unwrap_or_default();
        let boundaries: Vec<u64> = inputs.iter().map(|input| input.after_sequence).collect();
        let replies = crate::replay::replies_by_turn(&events, &boundaries);
        let turns: Vec<adk_studio_core::RememberedTurn> = inputs
            .iter()
            .zip(replies)
            .map(|(input, replied)| adk_studio_core::RememberedTurn { said: input.text.clone(), replied })
            .collect();
        let loaded = host
            .files
            .load_revisioned(workspace, record.project_id)
            .await
            .map_err(|_| "the run's project is no longer in this workspace".to_string())?;
        let options = ChatOptions { entrypoint: Some(record.entrypoint_id.to_string()), scripted, ..ChatOptions::default() };
        let chat = Self::start(host, &loaded, &options).await?;
        let remembered = match runs.remember(workspace, chat.run_id, turns).await {
            Ok(count) => count,
            Err(error) => {
                chat.stop().await;
                return Err(format!("the new run could not take the earlier conversation: {error}"));
            }
        };
        Ok((chat, loaded, remembered))
    }

    pub async fn start(host: &LocalHost, loaded: &LoadedProject, options: &ChatOptions) -> Result<Self, String> {
        let (entrypoint_id, entrypoint) = pick_entrypoint(loaded, options.entrypoint.as_deref())?;
        let mut body = json!({
            "entrypoint_id": entrypoint_id,
            "mode": if options.scripted { "deterministic" } else { "live" },
        });
        if let Some(tool_call) = options.scripted_tool_call.as_ref().filter(|_| options.scripted) {
            body["scripted"] = json!({ "tool_call": tool_call });
        }
        if let Some(max_tokens) = options.max_tokens {
            body["max_tokens"] = json!(max_tokens);
        }
        let record = call(host, "POST", &format!("/projects/{}/runs", loaded.metadata.id), Some(body)).await?;
        let run_id = record["id"]
            .as_str()
            .and_then(|id| Uuid::parse_str(id).ok())
            .ok_or("the server did not name the run")?;
        let mut chat = Self { host: host.clone(), run_id, entrypoint, cursor: 0, turn: None };
        // Start-up events are not part of any turn.
        chat.drain().await;
        Ok(chat)
    }

    async fn drain(&mut self) -> Vec<TurnEvent> {
        let events = self
            .host
            .studio
            .runs
            .events(WorkspaceScope::local(), self.run_id, self.cursor)
            .await
            .unwrap_or_default();
        if let Some(last) = events.last() {
            self.cursor = last.sequence;
        }
        events.iter().filter_map(turn_event).collect()
    }

    /// Send one message and wait until the turn ends or the agent holds a tool
    /// call for a decision (`held` on the report). `on_event` is called as
    /// things happen, so a terminal can print the reply while it is written.
    pub async fn send(&mut self, text: &str, on_event: impl FnMut(&TurnEvent)) -> Result<TurnReport, String> {
        if self.turn.is_some() {
            return Err("the agent is waiting for a decision on a tool call; decide that first".into());
        }
        let host = self.host.clone();
        let path = format!("/runs/{}/input", self.run_id);
        let body = json!({ "text": text });
        self.turn = Some(Turn {
            request: tokio::spawn(async move { call(&host, "POST", &path, Some(body)).await }),
            seen: Vec::new(),
            asked: Vec::new(),
        });
        self.advance(on_event).await
    }

    /// Send a form the agent drew: the next turn carries the call its button
    /// asks for. Refused, with nothing sent, when the values do not fit the form.
    pub async fn send_form(
        &mut self,
        form: &crate::drawn::FormSend,
        on_event: impl FnMut(&TurnEvent),
    ) -> Result<TurnReport, String> {
        if self.turn.is_some() {
            return Err("the agent is waiting for a decision on a tool call; decide that first".into());
        }
        let host = self.host.clone();
        let path = format!("/runs/{}/forms", self.run_id);
        let body = json!({
            "surface_id": form.surface_id,
            "version": form.version,
            "action_id": form.action_id,
            "values": form.values,
        });
        // The host checks the values before the turn starts: a bad value comes
        // back as the request's error, with nothing sent.
        self.turn = Some(Turn {
            request: tokio::spawn(async move {
                call(&host, "POST", &path, Some(body)).await.map(|sent| sent["run"].clone())
            }),
            seen: Vec::new(),
            asked: Vec::new(),
        });
        self.advance(on_event).await
    }

    /// The newest drawing in this conversation that has a button to send.
    pub async fn latest_form(&self) -> Option<crate::drawn::Drawing> {
        let events = self
            .host
            .studio
            .runs
            .events(crate::store::WorkspaceScope::local(), self.run_id, 0)
            .await
            .ok()?;
        crate::drawn::drawings_in(&events)
            .into_iter()
            .rev()
            .find(|drawing| !drawing.actions.is_empty() && !drawing.deleted)
    }

    /// Allow or deny the tool call the agent is holding, then carry on with
    /// the turn until it ends or holds another call.
    pub async fn decide(
        &mut self,
        call_id: &str,
        allow: bool,
        reason: Option<&str>,
        on_event: impl FnMut(&TurnEvent),
    ) -> Result<TurnReport, String> {
        if self.turn.is_none() {
            return Err("the agent is not waiting for a decision".into());
        }
        call(
            &self.host,
            "POST",
            &format!("/runs/{}/tool-decisions", self.run_id),
            Some(json!({ "call_id": call_id, "allow": allow, "reason": reason })),
        )
        .await?;
        self.advance(on_event).await
    }

    /// The tool call the agent is waiting on, if the turn is paused on one.
    pub fn waiting_on(&self) -> Option<HeldCall> {
        let turn = self.turn.as_ref()?;
        let decided = |id: &str| {
            turn.seen
                .iter()
                .any(|event| matches!(event, TurnEvent::Decided { call_id, .. } if call_id == id))
        };
        turn.seen.iter().find_map(|event| match event {
            TurnEvent::Held { call_id, name, arguments } if !decided(call_id) => Some(HeldCall {
                call_id: call_id.clone(),
                name: name.clone(),
                arguments: arguments.clone(),
            }),
            _ => None,
        })
    }

    async fn advance(&mut self, mut on_event: impl FnMut(&TurnEvent)) -> Result<TurnReport, String> {
        let outcome = loop {
            let fresh = self.drain().await;
            let turn = self.turn.as_mut().expect("a turn is in flight");
            for event in fresh {
                on_event(&event);
                turn.seen.push(event);
            }
            if turn.request.is_finished() {
                break (&mut turn.request).await.unwrap_or_else(|error| Err(error.to_string()));
            }
            // A held call the caller has not been asked about yet: hand the
            // turn back, still in flight, so they can decide.
            let waiting = self.waiting_on();
            let turn = self.turn.as_mut().expect("a turn is in flight");
            if let Some(held) = waiting
                && !turn.asked.contains(&held.call_id)
            {
                turn.asked.push(held.call_id.clone());
                let record = call(&self.host, "GET", &format!("/runs/{}", self.run_id), None)
                    .await
                    .unwrap_or(Value::Null);
                return Ok(self.report(&record, Some(held)));
            }
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        };
        for event in self.drain().await {
            on_event(&event);
            self.turn.as_mut().expect("a turn is in flight").seen.push(event);
        }
        let nothing_happened = self.turn.as_ref().is_some_and(|turn| turn.seen.is_empty());
        let record = match outcome {
            Ok(record) => record,
            // A failed turn still happened: report what the target said.
            Err(error) if nothing_happened => {
                self.turn = None;
                return Err(error);
            }
            Err(_) => call(&self.host, "GET", &format!("/runs/{}", self.run_id), None).await.unwrap_or(Value::Null),
        };
        let report = self.report(&record, None);
        self.turn = None;
        Ok(report)
    }

    fn report(&self, record: &Value, held: Option<HeldCall>) -> TurnReport {
        let mut reply = String::new();
        let mut steps = Vec::new();
        let mut failure = None;
        for event in self.turn.iter().flat_map(|turn| turn.seen.iter().cloned()) {
            match event {
                TurnEvent::Text { text } => reply.push_str(&text),
                TurnEvent::Failure { message, .. } => failure = Some(message),
                step => steps.push(step),
            }
        }
        TurnReport {
            run_id: self.run_id,
            reply,
            steps,
            failure,
            held,
            tokens_used: record["tokens_used"].as_u64().unwrap_or(0),
            max_tokens: record["max_tokens"].as_u64(),
            status: record["status"].as_str().unwrap_or("unknown").to_owned(),
        }
    }

    /// End the run and free its worker.
    pub async fn stop(self) {
        if let Some(turn) = &self.turn {
            turn.request.abort();
        }
        let _ = call(&self.host, "POST", &format!("/runs/{}/stop", self.run_id), None).await;
    }
}

/// Conversations a long-lived caller (the MCP server) keeps open between
/// calls, so an agent can send a second message to the same run.
fn open_chats() -> &'static tokio::sync::Mutex<std::collections::HashMap<Uuid, Chat>> {
    static CHATS: std::sync::OnceLock<tokio::sync::Mutex<std::collections::HashMap<Uuid, Chat>>> =
        std::sync::OnceLock::new();
    CHATS.get_or_init(Default::default)
}

/// End every conversation left open. Called when the caller that opened them
/// goes away.
pub async fn close_all() {
    let chats = std::mem::take(&mut *open_chats().lock().await);
    for (_, chat) in chats {
        chat.stop().await;
    }
}

/// A decision on the tool call a conversation is waiting on.
#[derive(Debug, Clone)]
pub struct Decision {
    pub call_id: String,
    pub allow: bool,
    pub reason: Option<String>,
}

/// What one step of a conversation says.
#[derive(Debug, Clone)]
pub enum Say<'a> {
    /// A message: starts a run, or continues one.
    Message(&'a str),
    /// A decision on the tool call the run is holding.
    Decision(Decision),
    /// A form the agent drew, filled in and sent back.
    Form(crate::drawn::FormSend),
}

/// One step of a conversation with a project's agent: a message (starting a
/// run, or continuing `run_id`), a decision on the tool call that run is
/// holding, or a form it drew. With `end`, the run is stopped once the turn
/// is over.
pub async fn talk(
    host: &LocalHost,
    loaded: &LoadedProject,
    run_id: Option<Uuid>,
    say: Say<'_>,
    options: &ChatOptions,
    end: bool,
) -> Result<TurnReport, String> {
    let (message, decision, form) = match say {
        Say::Message(message) => (message, None, None),
        Say::Decision(decision) => ("", Some(decision), None),
        Say::Form(form) => ("", None, Some(form)),
    };
    if decision.is_none() && form.is_none() && message.trim().is_empty() {
        return Err("`message` is empty: say something to the agent".into());
    }
    if form.is_some() && run_id.is_none() {
        return Err("a `form` is sent back to the conversation that drew it, so it needs that `run_id`".into());
    }
    let mut chat = match run_id {
        Some(run_id) => open_chats().lock().await.remove(&run_id).ok_or_else(|| {
            format!("no open conversation `{run_id}`: it was ended or this server restarted. Leave run_id out to start a new one")
        })?,
        None if decision.is_some() => {
            return Err("a `decision` answers a held tool call, so it needs the `run_id` that is holding it".into());
        }
        None => Chat::start(host, loaded, options).await?,
    };
    let report = match (&decision, chat.waiting_on()) {
        (Some(decision), Some(held)) if held.call_id == decision.call_id => {
            chat.decide(&decision.call_id, decision.allow, decision.reason.as_deref(), |_| {}).await
        }
        (Some(decision), waiting) => {
            let hint = match waiting {
                Some(held) => format!("it is waiting on `{}` ({})", held.call_id, held.name),
                None => "it is not waiting on a tool call".into(),
            };
            let error = format!("this conversation is not holding tool call `{}`; {hint}", decision.call_id);
            open_chats().lock().await.insert(chat.run_id, chat);
            return Err(error);
        }
        (None, Some(held)) => {
            let error = format!(
                "the agent is waiting to use `{}`: answer with `decision: {{call_id: \"{}\", allow: true|false}}` before sending another message",
                held.name, held.call_id
            );
            open_chats().lock().await.insert(chat.run_id, chat);
            return Err(error);
        }
        (None, None) => match &form {
            Some(form) => chat.send_form(form, |_| {}).await,
            None => chat.send(message, |_| {}).await,
        },
    };
    // A turn paused on a tool call is never ended: the decision is still owed.
    let paused = report.as_ref().is_ok_and(|report| report.held.is_some());
    let finished = !paused && (end || report.as_ref().map_or(true, |report| !report.open()));
    if finished {
        chat.stop().await;
    } else {
        open_chats().lock().await.insert(chat.run_id, chat);
    }
    report
}

/// A short, single-line rendering of a tool's arguments or result for a terminal.
pub fn brief(value: &Value, limit: usize) -> String {
    let text = match value {
        Value::Null => return String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= limit {
        line
    } else {
        format!("{}…", line.chars().take(limit.saturating_sub(1)).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_read_for_a_terminal() {
        let missing = json!({ "code": "run_binding_missing", "binding_key": "anthropic_api_key", "credential_name": null, "error": "x" });
        let message = explain(&missing, 422);
        assert!(message.contains("`anthropic_api_key`"), "{message}");
        assert!(message.contains("--scripted"), "{message}");
        let spent = json!({ "code": "run_token_budget_exceeded", "tokens_used": 12, "max_tokens": 10 });
        assert_eq!(explain(&spent, 409), "the run reached its token ceiling (12 of 10); start a new run to go on");
        assert_eq!(explain(&json!({ "error": "plain" }), 400), "plain");
        assert_eq!(explain(&Value::Null, 502), "the request was refused (502)");
    }

    #[test]
    fn brief_fits_one_line() {
        assert_eq!(brief(&json!({ "q": "a\n b" }), 40), "{\"q\":\"a\\n b\"}");
        assert_eq!(brief(&json!("two\nlines  here"), 40), "two lines here");
        assert_eq!(brief(&json!("abcdefghij"), 5), "abcd…");
        assert_eq!(brief(&Value::Null, 5), "");
    }
}

#[cfg(test)]
mod routing_tests {
    #[test]
    fn a_routing_line_is_a_step() {
        assert_eq!(super::routed_to("[Routing to: billing]"), Some("billing"));
        assert_eq!(super::routed_to(" [Routing to: account_help] "), Some("account_help"));
        assert_eq!(super::routed_to("[Routing to: billing] and more"), None);
        assert_eq!(super::routed_to("Routing to billing"), None);
    }
}
