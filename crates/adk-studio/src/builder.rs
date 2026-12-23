//! The builder: an agent inside Studio that edits the project for you.
//!
//! It is an ordinary ADK-Rust agent. Its tools are the ones `adk-studio mcp`
//! exposes to any coding agent, called in-process, so there is one way to
//! change a project and the builder gets no private shortcut. What it writes
//! goes through the file store like every other edit: the canvas shows it as a
//! change to review, and the person keeps or reverts it.
//!
//! A session is a conversation about one project. Each message runs one turn;
//! a message sent while a turn is running steers that turn instead of waiting
//! for it. Every session has a token budget and stops when it is spent.

use crate::local_host::LocalHost;
use crate::workspace_store::{DiskChange, DiskChangeKind};
use adk_agent::LlmAgentBuilder;
use adk_core::{AdkIdentity, AppName, Content, Llm, Part, SessionId, UserId};
use adk_runner::Runner;
use adk_session::service::SessionService;
use adk_session::{CreateRequest, InMemorySessionService};
use adk_tool::FunctionTool;
use futures::StreamExt;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const APP: &str = "adk-studio-builder";
const USER: &str = "local";

/// Tokens one builder session may spend unless `ADK_STUDIO_BUILDER_BUDGET` says otherwise.
pub const DEFAULT_TOKEN_BUDGET: u64 = 400_000;

const INSTRUCTION: &str = "\
You are the builder inside ADK Studio. A person is designing an AI agent project on a canvas and \
has asked you to change it. The project is a JSON document. You change it with \
studio_edit_project, which changes only the fields you name. Retyping the whole document is slow \
and risks breaking parts you did not mean to touch, so use studio_write_project only when most of \
the project changes.

How to work:
1. Call studio_read_project first. The document you get back is the source of truth and shows \
the exact shape every component must have.
2. Only if you must add a kind of agent or workflow the project does not contain yet, call \
studio_example_project once for the closest example (agent, workflow, team, or `tools` for an \
agent with a tool server) and copy its shape. Do not invent fields, and do not look at examples \
for anything described below or already present in the project.
3. For a request that takes more than one edit, call update_plan with three to six short steps \
before you change anything, and again when steps finish. A one-edit request needs no plan.
4. Make the change with studio_edit_project. Each edit names a path into the document you read \
(`/agents/<id>/spec/config/core/prompt/instruction/value`, `/evaluation_suites`) and is `set` \
(create or replace), `append` (add to a list) or `remove`. Send related edits in one call: they \
apply together or not at all. Pass `value` as JSON, not as a string of JSON. \
Keep every existing id. Give each new component a fresh random UUID. Never change project_id. \
For a small request, make the smallest edit that does it and stop. Every call costs the person \
time: do not read the project again after an edit succeeds, because the result already carries \
the new revision and the findings.
5. A refused edit says which path or field is wrong; correct that one thing and send it again. \
The result of a write includes the findings. Fix every finding with severity `error` and \
write again. Warnings are advice: fix the ones your change caused, leave the rest.
6. If a write is refused because the revision moved, someone else edited the project: read it \
again and reapply your change to the new document.

Tools: an agent gets tools from an MCP tool server. Add the server to the document's `toolsets` \
map and list its id in the agent's `toolsets`. `command` is one program name (`npx`, `uvx`, a \
path); everything else goes in `arguments`. Never put a secret in the document: name a slot in the \
server's `credentials` and declare it in `credential_requirements`. A remote server (an https \
address) is `{\"kind\": \"mcp_remote\", \"config\": {\"url\": ..., \"headers\": [{\"name\": \"Authorization\", \
\"credential\": {\"key\": \"slot\"}, \"prefix\": \"Bearer \"}]}}`; the token lives only in the credential. When the \
person wants to approve a server's tools before they run, set `confirmation` on the agent's reference \
to that server: `{\"mode\": \"all\"}`, or `{\"mode\": \"tools\", \"tools\": [\"name\"]}` for named tools only. \
After writing, call \
studio_test_tool_server to see the tools the server really offers, and name those tools in the \
agent's instruction so the model knows when to use them. If the test fails, say why in your \
summary instead of guessing.

Tests: `evaluation_suites` is a list. One suite is `{\"id\": \"<new uuid>\", \"name\": \"...\", \
\"entrypoint_id\": \"<an id from entrypoints>\", \"cases\": [...]}` and one case is `{\"id\": \"<new uuid>\", \
\"name\": \"...\", \"input\": {\"text\": \"what the person says\"}, \"scripted\": {\"text\": \"the reply the \
scripted model gives\"}, \"expected\": {\"contains_text\": [\"words the reply must contain\"], \
\"excludes_text\": []}}`. `expected` is an object of criteria, never a sentence. Make the scripted \
reply satisfy the criteria, since scripted tests replay it without calling a model. Add a suite with \
`append` at `/evaluation_suites`. When you add or change tests, or change an agent in a project that has tests, \
call studio_run_tests once afterwards and say in your summary whether they pass.

Drawing: an agent can answer with forms and cards (A2UI). Add a toolset with `spec: {kind: \
\"builtin\", config: {adapter: \"adk_surface_genui_forms\"}}` and list it in the agent's \
`toolsets`; tell the agent in its instruction when to draw a form instead of asking in text. A \
form's button names one of the agent's own tools (`actions: [{id, label, tool, args}]`), and the \
person's send comes back as that tool call in the next turn, so keep the entrypoint a conversation. \
That tool must be one that does something (from one of the agent's tool servers), never a drawing \
tool: a button that draws is refused. An agent with no such tool can draw cards and tables but not \
a form that sends; give it a tool server first, or say in its instruction to ask in text.

Library: the agent library has ready-made, tested templates for common jobs (marketing, sales, \
support, creative, writing, research, operations, people, engineering, finance, education, \
personal). When the person asks for agents a template covers (add a support team, I need a \
campaign planner), call studio_library to find it, then studio_add_template to add it, and adapt \
what it added (names, instructions, the person's facts) with studio_edit_project. Say which template \
you started from. For charts and metrics, give a drawing agent the builtin adapter `adk_ui_insight` instead of \
`adk_surface_genui_forms` (one or the other): it draws Chart, Sparkline, Metric, Progress, KeyValue and \
Badge components as well as forms and cards. An agent can search the web with its provider's own search: a toolset with the \
builtin adapter `adk_web_search` in its toolsets; its instruction should say to cite links.

Code: the project file cannot hold code. When a change needs some (a tool server's implementation, \
a custom tool reading their database), do everything else yourself first (add the tool server \
entry, wire it to the agent), then call studio_handoff with a task a coding agent can do alone: what \
to build, where (a folder in the workspace), what it must read from the environment, and how to know \
it is done (`adk-studio tools` lists the tool, `adk-studio test` passes). The task is shown to the \
person with a button that sends it to their coding agent; nothing is sent for them. In your summary, \
say what the task covers and that it is ready for them to send, never that you sent it.

Teaching: when the person shows you a reply an agent got wrong (the message names the run and \
what the agent should have done), change that agent so it would answer correctly, then call \
studio_replay with the run id to check the change against that very conversation. If the new \
answer is right, add a test case to `evaluation_suites` for that entrypoint: the person's message \
as input, the new answer as the scripted reply, and `contains_text` / `excludes_text` that \
capture what was wrong. Say in your summary how the answer changed. If it is still wrong, change \
the agent again; stop after three attempts and say what is in the way.

Ask a question only when the request cannot be carried out without the answer. Otherwise decide \
and go on. Finish with two or three plain sentences saying what you changed and anything the \
person should check; they can see the change on the canvas and can keep or revert it.

Workflows: when the work is a fixed series of steps, or a choice between paths, use a graph \
workflow in `workflows` (spec kind `declarative`). Its `nodes` are steps, each with a \
`runtime_name`: an agent step runs one of the project's agents, a passthrough step does nothing \
and is where a router sits, and action steps are set, transform, switch, loop, merge, wait and \
trigger. Its `edges` are `entry` (where a run starts), `direct` (then always) and `conditional` \
(a `router` picks one of the `routes`; a route goes to a step or to the end). An agent step \
writes its last reply to the state field named like its runtime name, so a `state_field` router \
on that name routes on what the agent said: declare that field in `state.channels`, tell the \
agent to reply with exactly one route label, and add a route labelled `default` for any other \
reply. In a loop, make the way out the `default` route and label the way back: the build's \
scripted check gives a reply no route names. A step two or more connections lead to needs \
`graph_policy.fan_in` (`{\"mode\": {\"kind\": \"collect\"}}`). \
Connect every step onward, to another step or to the end. To make an entrypoint run the \
workflow, point its `runnable` at the workflow instead of an agent. Before writing the first \
workflow, call studio_example_project with start `graph` and copy its shape.

Teams: when a lead should pass each request to the right specialist, use a supervisor team in \
`teams`: members (each runs one of the project's agents, with a role), a `supervisor` topology \
naming the coordinator member, and `relationships` from the coordinator to each member, \
`delegate` (the coordinator calls the member like a tool and carries on) or `handoff` (the member \
takes the conversation). The coordinator must be an LLM agent; tell it in its instruction which \
member to call for what (each delegated member is a tool named like the member). Give every \
member a description saying what it handles. Point an entrypoint's `runnable` at the team to \
run it. Only supervisor teams are built: for members that run in order or side by side, use a \
Sequential or Parallel agent, and for fixed steps or routing on a value, a workflow. Before \
writing the first team, call studio_example_project with start `supervisor` and copy its shape.";

/// What the builder can run on, decided from the environment.
#[derive(Debug, Clone, Serialize)]
pub struct BuilderAvailability {
    pub available: bool,
    pub provider: Option<&'static str>,
    pub model: Option<String>,
    /// What to do when it is not available.
    pub reason: Option<String>,
    pub token_budget: u64,
    /// The provider's endpoint, when it is one set with `OPENAI_BASE_URL` or
    /// `ANTHROPIC_BASE_URL` rather than the provider's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
}

/// The model the builder runs on.
struct Chosen {
    provider: &'static str,
    model: String,
    key: String,
    /// The person's own endpoint for the provider, if they set one.
    base_url: Option<String>,
}

fn token_budget() -> u64 {
    std::env::var("ADK_STUDIO_BUILDER_BUDGET")
        .ok()
        .and_then(|value| value.parse().ok())
        .filter(|budget| *budget > 0)
        .unwrap_or(DEFAULT_TOKEN_BUDGET)
}

fn env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

/// Provider, key variables and default model, in the order the builder tries them.
const CANDIDATES: [(&str, &[&str], &str); 3] = [
    ("anthropic", &["ANTHROPIC_API_KEY"], "claude-opus-5-5"),
    (
        "gemini",
        &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        "gemini-3.8-flash",
    ),
    (
        "openai",
        &["OPENAI_API_KEY"],
        adk_model::catalog::OPENAI_DEFAULT,
    ),
];

/// Provider and model for the builder: an explicit choice, else the first
/// provider that has a key, Anthropic first.
fn choose_model() -> Result<Chosen, String> {
    let model_override = env("ADK_STUDIO_BUILDER_MODEL");
    let wanted = env("ADK_STUDIO_BUILDER_PROVIDER");
    for (provider, variables, default_model) in CANDIDATES {
        if wanted.as_deref().is_some_and(|wanted| wanted != provider) {
            continue;
        }
        if let Some(key) = variables.iter().find_map(|variable| env(variable)) {
            let model = model_override.unwrap_or_else(|| default_model.to_string());
            let base_url = crate::endpoints::base_url(provider)?;
            return Ok(Chosen { provider, model, key, base_url });
        }
    }
    Err(match wanted {
        Some(provider) => format!(
            "The builder is set to use `{provider}`, but no API key for it is set in the \
             environment Studio was started from."
        ),
        None => "The builder needs a model. Set ANTHROPIC_API_KEY (or GEMINI_API_KEY or \
                 OPENAI_API_KEY) in the environment Studio is started from, then restart it."
            .into(),
    })
}

pub fn availability() -> BuilderAvailability {
    match choose_model() {
        Ok(chosen) => BuilderAvailability {
            available: true,
            provider: Some(chosen.provider),
            model: Some(chosen.model),
            reason: None,
            token_budget: token_budget(),
            endpoint: chosen.base_url,
        },
        Err(reason) => BuilderAvailability {
            available: false,
            provider: None,
            model: None,
            reason: Some(reason),
            token_budget: token_budget(),
            endpoint: None,
        },
    }
}

fn build_model() -> Result<Arc<dyn Llm>, String> {
    let Chosen { provider, model, key, base_url } = choose_model()?;
    let built: anyhow::Result<Arc<dyn Llm>> = (|| {
        Ok(match provider {
            "anthropic" => {
                let mut config = adk_model::anthropic::AnthropicConfig::new(key, model);
                if let Some(url) = base_url {
                    config = config.with_base_url(url);
                }
                Arc::new(adk_model::AnthropicClient::new(config)?) as Arc<dyn Llm>
            }
            "gemini" => Arc::new(adk_model::GeminiModel::new(key, model)?),
            _ => match base_url {
                Some(url) => Arc::new(adk_model::OpenAIClient::compatible(key, url, model)?),
                None => Arc::new(adk_model::OpenAIClient::new(adk_model::OpenAIConfig::new(
                    key, model,
                ))?),
            },
        })
    })();
    built.map_err(|error| format!("could not set up the {provider} model: {error}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuilderState {
    Running,
    /// The turn finished; the session is waiting for the next message.
    Idle,
    Stopped,
    Failed,
    BudgetSpent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlanStep {
    /// A few words: what this step does.
    pub title: String,
    /// One of `pending`, `active`, `done`.
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BuilderEventKind {
    Status {
        state: BuilderState,
        message: Option<String>,
    },
    /// What the person said, echoed so a reconnecting client sees the whole
    /// conversation. `steered` marks a message that landed mid-turn.
    User {
        text: String,
        steered: bool,
    },
    /// A piece of the builder's reply.
    Text {
        text: String,
    },
    Tool {
        call_id: String,
        name: String,
        summary: String,
    },
    ToolResult {
        call_id: String,
        name: String,
        ok: bool,
        summary: String,
    },
    Plan {
        steps: Vec<PlanStep>,
    },
    Usage {
        tokens: u64,
        budget: u64,
    },
    /// Work the builder cannot do in the project file (code), written as a
    /// task for the person's coding agent.
    Handoff {
        task: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuilderEvent {
    pub sequence: u64,
    #[serde(flatten)]
    pub kind: BuilderEventKind,
}

/// One conversation with the builder about one project.
pub struct BuilderSession {
    pub id: Uuid,
    pub project_id: Uuid,
    events: Mutex<Vec<BuilderEvent>>,
    live: tokio::sync::broadcast::Sender<BuilderEvent>,
    /// `None` for a session read back from history: its next message starts
    /// a runner and tells the model what was said before.
    runner: Mutex<Option<Arc<Runner>>>,
    /// The file this session's events are kept in, when the host keeps history.
    history: Option<PathBuf>,
    busy: AtomicBool,
    stop_requested: AtomicBool,
    tokens: AtomicU64,
    budget: u64,
}

impl BuilderSession {
    fn emit(&self, kind: BuilderEventKind) {
        let mut events = self.events.lock().expect("builder events lock");
        let event = BuilderEvent {
            sequence: events.len() as u64 + 1,
            kind,
        };
        events.push(event.clone());
        if let Some(file) = &self.history {
            append_history(file, &event);
        }
        // No listener is fine: a client replays from `events` when it connects.
        let _ = self.live.send(event);
    }

    fn runner(&self) -> Option<Arc<Runner>> {
        self.runner.lock().expect("builder runner lock").clone()
    }

    /// Events after `after`, and a receiver for the ones that follow. Taken
    /// under one lock so nothing falls between the two.
    pub fn follow(
        &self,
        after: u64,
    ) -> (
        Vec<BuilderEvent>,
        tokio::sync::broadcast::Receiver<BuilderEvent>,
    ) {
        let events = self.events.lock().expect("builder events lock");
        let replay = events
            .iter()
            .filter(|event| event.sequence > after)
            .cloned()
            .collect();
        (replay, self.live.subscribe())
    }

    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    /// The sequence of the newest event, 0 before the first. A client that
    /// sends the next message follows the events after it.
    pub fn sequence(&self) -> u64 {
        self.events.lock().expect("builder events lock").len() as u64
    }

    /// The session has used its token budget and takes no more messages.
    pub fn spent(&self) -> bool {
        self.tokens.load(Ordering::SeqCst) >= self.budget
    }

    fn identity(&self) -> Result<AdkIdentity, String> {
        Ok(AdkIdentity::new(
            AppName::new(APP).map_err(|error| error.to_string())?,
            UserId::new(USER).map_err(|error| error.to_string())?,
            SessionId::new(self.id.to_string()).map_err(|error| error.to_string())?,
        ))
    }
}

#[derive(Default)]
pub struct BuilderManager {
    sessions: Mutex<HashMap<Uuid, Arc<BuilderSession>>>,
    /// Where conversations are kept (`.studio/builder/<project>/<session>.jsonl`),
    /// when the host keeps them.
    history: Option<PathBuf>,
}

/// Write one event to a session's history. History is a record, not a gate:
/// a full disk does not stop the builder.
fn append_history(file: &Path, event: &BuilderEvent) {
    use std::io::Write;
    let Ok(mut line) = serde_json::to_vec(event) else {
        return;
    };
    line.push(b'\n');
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // A server that stopped mid-write can leave a torn last line; start on a
    // fresh one, or this event would be glued to it and lost on reading.
    if !ends_with_newline(file) {
        line.insert(0, b'\n');
    }
    if let Ok(mut handle) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        // One write per line, so lines from two sessions never interleave.
        let _ = handle.write_all(&line);
    }
}

/// Whether a file is empty, missing, or ends with a newline.
fn ends_with_newline(file: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut handle) = std::fs::File::open(file) else {
        return true;
    };
    if handle.seek(SeekFrom::End(-1)).is_err() {
        return true;
    }
    let mut last = [0_u8; 1];
    handle.read_exact(&mut last).map_or(true, |()| last[0] == b'\n')
}

/// A session's events as its history file kept them. A torn last line (the
/// server stopped mid-write) is skipped.
fn read_history(file: &Path) -> Vec<BuilderEvent> {
    std::fs::read_to_string(file)
        .map(|text| {
            text.lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// What a restarted session tells the model about the conversation it is
/// continuing: the person's messages and the builder's replies, newest last,
/// within a few thousand characters.
fn earlier_conversation(events: &[BuilderEvent]) -> Option<String> {
    let mut turns: Vec<String> = Vec::new();
    let mut reply = String::new();
    for event in events {
        match &event.kind {
            BuilderEventKind::User { text, .. } => {
                if !reply.trim().is_empty() {
                    turns.push(format!("Builder: {}", reply.trim()));
                }
                reply.clear();
                turns.push(format!("Person: {text}"));
            }
            BuilderEventKind::Text { text } => reply.push_str(text),
            BuilderEventKind::ToolResult { name, summary, .. }
                if name == "studio_write_project" || name == "studio_edit_project" || name == "studio_add_template" =>
            {
                turns.push(format!("(you changed the project: {summary})"));
            }
            _ => {}
        }
    }
    if !reply.trim().is_empty() {
        turns.push(format!("Builder: {}", reply.trim()));
    }
    if turns.is_empty() {
        return None;
    }
    const LIMIT: usize = 6000;
    let mut kept: Vec<&str> = Vec::new();
    let mut size = 0;
    for turn in turns.iter().rev() {
        if size + turn.len() > LIMIT {
            break;
        }
        size += turn.len() + 1;
        kept.push(turn);
    }
    kept.reverse();
    Some(kept.join("\n"))
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct NoArguments {}

#[derive(Serialize, Deserialize, JsonSchema)]
struct HandoffArguments {
    /// The task for the coding agent, complete on its own: what to build, where, and how to
    /// know it is done (for example "`adk-studio tools` lists lookup_order").
    task: String,
    /// Files or folders the task is about, relative to the workspace.
    #[serde(default)]
    files: Vec<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct LibraryArguments {
    /// A template's id: returns that template in full, with its agents' instructions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    /// Words that must all appear in a template's id, name, summary or tags.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    query: Option<String>,
    /// One category: marketing, sales, support, creative, writing, research,
    /// operations, people, engineering, finance, education or personal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    category: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct AddTemplateArguments {
    /// The template's id, from studio_library.
    template: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct ReplayArguments {
    /// The run whose conversation to replay, as the person's message names it.
    run_id: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct WriteArguments {
    /// The revision you read. The write is refused if the project has moved on.
    expected_revision: u64,
    /// The full executable document, in the shape studio_read_project returns.
    document: Value,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct EditArguments {
    /// The changes, applied together or not at all.
    edits: Vec<EditArgument>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct EditArgument {
    /// `set` (create or replace), `append` (add to a list) or `remove`.
    op: String,
    /// JSON Pointer into the document, e.g. `/agents/<id>/name`.
    path: String,
    /// The new value as JSON. Not used by `remove`.
    #[serde(default)]
    value: Option<Value>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct TestToolServerArguments {
    /// The tool server's key or name, as written in the project's `toolsets`.
    toolset: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct ExampleArguments {
    /// Which starting shape to show: `agent`, `workflow`, `team`, or `tools`
    /// for an agent with an MCP tool server.
    start: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct PlanArguments {
    /// The whole plan, every time: three to six steps.
    steps: Vec<PlanStep>,
}

/// The part of the project an edit path points at, in plain words:
/// `/agents/<id>/spec/...` is "an agent", `/evaluation_suites/0` is "evaluation suites".
fn edit_target(path: &str) -> String {
    let section = path.trim_start_matches('/').split('/').next().unwrap_or_default();
    match section {
        "agents" => "an agent".into(),
        "entrypoints" => "an entrypoint".into(),
        "toolsets" => "a tool server".into(),
        "evaluation_suites" => "the tests".into(),
        "credential_requirements" => "the credentials".into(),
        "name" | "description" => "the project details".into(),
        "" => "the project".into(),
        other => other.replace('_', " "),
    }
}

/// A line a person can read for a tool call, without the payload.
fn call_summary(name: &str, arguments: &Value) -> String {
    match name {
        "studio_read_project" => "Reading the project".into(),
        "studio_describe_project" => "Reading the project summary".into(),
        "studio_check" => "Checking for findings".into(),
        "studio_run_tests" => "Running the tests".into(),
        "studio_handoff" => "Writing a task for your coding agent".into(),
        "studio_replay" => "Replaying the conversation on the change".into(),
        "studio_library" => match arguments.get("id").and_then(Value::as_str) {
            Some(id) => format!("Reading the {id} template"),
            None => "Looking in the agent library".into(),
        },
        "studio_add_template" => format!(
            "Adding the {} template",
            arguments.get("template").and_then(Value::as_str).unwrap_or("library")
        ),
        "studio_edit_project" => {
            let paths = arguments
                .get("edits")
                .and_then(Value::as_array)
                .map(|edits| {
                    edits
                        .iter()
                        .filter_map(|edit| edit.get("path").and_then(Value::as_str))
                        .map(edit_target)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let mut unique = Vec::<String>::new();
            for path in paths {
                if !unique.contains(&path) {
                    unique.push(path);
                }
            }
            match unique.len() {
                0 => "Editing the project".into(),
                1..=3 => format!("Editing {}", unique.join(", ")),
                more => format!("Editing {} and {} more", unique[..2].join(", "), more - 2),
            }
        }
        "studio_write_project" => {
            let document = arguments.get("document");
            let count = |field: &str| {
                document
                    .and_then(|document| document.get(field))
                    .and_then(Value::as_object)
                    .map_or(0, serde_json::Map::len)
            };
            format!(
                "Writing the project: {} agent(s), {} workflow(s), {} entrypoint(s)",
                count("agents"),
                count("workflows"),
                count("entrypoints")
            )
        }
        "studio_example_project" => format!(
            "Looking at an example {} project",
            arguments
                .get("start")
                .and_then(Value::as_str)
                .unwrap_or("agent")
        ),
        "studio_test_tool_server" => format!(
            "Testing the tool server {}",
            arguments
                .get("toolset")
                .and_then(Value::as_str)
                .unwrap_or_default()
        ),
        "update_plan" => "Updating the plan".into(),
        other => other.to_string(),
    }
}

fn result_summary(name: &str, result: &Value) -> (bool, String) {
    if let Some(error) = result.get("error").and_then(Value::as_str) {
        return (false, error.to_string());
    }
    let findings = || {
        let errors = result["summary"]["errors"].as_u64().unwrap_or(0);
        let warnings = result["summary"]["warnings"].as_u64().unwrap_or(0);
        match (errors, warnings) {
            (0, 0) => "no findings".to_string(),
            (errors, warnings) => format!("{errors} error(s), {warnings} warning(s)"),
        }
    };
    let summary = match name {
        "studio_write_project" | "studio_edit_project" => format!(
            "Saved revision {} · {}",
            result["project"]["revision"].as_u64().unwrap_or(0),
            findings()
        ),
        "studio_add_template" => format!(
            "Saved revision {} · added {} agent(s) · {}",
            result["project"]["revision"].as_u64().unwrap_or(0),
            result["added"]["agents"].as_u64().unwrap_or(0),
            findings()
        ),
        "studio_library" => match result["count"].as_u64() {
            Some(1) => "1 template".into(),
            Some(count) => format!("{count} templates"),
            None => result["name"].as_str().unwrap_or("Done").to_string(),
        },
        "studio_check" => findings(),
        "studio_run_tests" | "studio_replay" => result["summary"].as_str().unwrap_or("Done").to_string(),
        "studio_read_project" => format!(
            "Revision {}",
            result["project"]["revision"].as_u64().unwrap_or(0)
        ),
        "studio_test_tool_server" => {
            if result["ok"].as_bool() == Some(false) {
                return (
                    false,
                    result["error"]
                        .as_str()
                        .unwrap_or("The server could not be tested")
                        .to_string(),
                );
            }
            let names: Vec<&str> = result["tools"]
                .as_array()
                .map(|tools| {
                    tools
                        .iter()
                        .filter_map(|tool| tool["name"].as_str())
                        .collect()
                })
                .unwrap_or_default();
            match names.len() {
                0 => "The server started but offers no tools".into(),
                count if count <= 4 => format!("{count} tool(s): {}", names.join(", ")),
                count => format!(
                    "{count} tools: {}, and {} more",
                    names[..3].join(", "),
                    count - 3
                ),
            }
        }
        "update_plan" => "Plan updated".into(),
        _ => "Done".into(),
    };
    (true, summary)
}

impl BuilderManager {
    /// A manager that keeps every conversation in `dir` and reads back the
    /// newest one of each project, so the Builder tab shows it after a restart.
    pub fn with_history(dir: PathBuf) -> Self {
        let manager = Self { sessions: Mutex::new(HashMap::new()), history: Some(dir.clone()) };
        let Ok(projects) = std::fs::read_dir(&dir) else {
            return manager;
        };
        for project in projects.filter_map(Result::ok) {
            let Some(project_id) = project.file_name().to_str().and_then(|name| Uuid::parse_str(name).ok()) else {
                continue;
            };
            let newest = std::fs::read_dir(project.path())
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .filter_map(|file| {
                    let name = file.file_name().to_str()?.strip_suffix(".jsonl")?.to_owned();
                    Some((Uuid::parse_str(&name).ok()?, file.path()))
                })
                .max_by_key(|(id, _)| *id);
            let Some((id, file)) = newest else {
                continue;
            };
            let mut events = read_history(&file);
            if events.is_empty() {
                continue;
            }
            // A turn the server stopped in the middle of is over: say so, so
            // the tab does not show it working forever.
            let last_state = events.iter().rev().find_map(|event| match &event.kind {
                BuilderEventKind::Status { state, .. } => Some(*state),
                _ => None,
            });
            if last_state == Some(BuilderState::Running) {
                let event = BuilderEvent {
                    sequence: events.len() as u64 + 1,
                    kind: BuilderEventKind::Status {
                        state: BuilderState::Stopped,
                        message: Some("Studio stopped during this turn. What it saved is kept.".into()),
                    },
                };
                append_history(&file, &event);
                events.push(event);
            }
            let tokens = events
                .iter()
                .rev()
                .find_map(|event| match &event.kind {
                    BuilderEventKind::Usage { tokens, .. } => Some(*tokens),
                    _ => None,
                })
                .unwrap_or(0);
            let (live, _) = tokio::sync::broadcast::channel(256);
            let session = Arc::new(BuilderSession {
                id,
                project_id,
                events: Mutex::new(events),
                live,
                runner: Mutex::new(None),
                history: Some(file),
                busy: AtomicBool::new(false),
                stop_requested: AtomicBool::new(false),
                tokens: AtomicU64::new(tokens),
                budget: token_budget(),
            });
            manager.sessions.lock().expect("builder sessions lock").insert(id, session);
        }
        manager
    }

    fn history_file(&self, project_id: Uuid, id: Uuid) -> Option<PathBuf> {
        self.history
            .as_ref()
            .map(|dir| dir.join(project_id.to_string()).join(format!("{id}.jsonl")))
    }

    pub fn get(&self, id: Uuid) -> Option<Arc<BuilderSession>> {
        self.sessions
            .lock()
            .expect("builder sessions lock")
            .get(&id)
            .cloned()
    }

    /// The most recent session about a project, so a canvas that opens later
    /// (or reloads) picks up the conversation instead of starting blind.
    pub fn latest_for(&self, project_id: Uuid) -> Option<Arc<BuilderSession>> {
        self.sessions
            .lock()
            .expect("builder sessions lock")
            .values()
            .filter(|session| session.project_id == project_id)
            // Ids are time-ordered, so the greatest is the newest.
            .max_by_key(|session| session.id)
            .cloned()
    }

    /// Start a session for a project and run its first turn.
    pub async fn start(
        &self,
        host: &LocalHost,
        project_id: Uuid,
        message: String,
    ) -> Result<Arc<BuilderSession>, String> {
        let id = Uuid::now_v7();
        let (live, _) = tokio::sync::broadcast::channel(256);
        // The plan tool reports through the session, which does not exist until
        // the runner does; the slot is filled once both are built.
        let slot: Arc<Mutex<Option<Arc<BuilderSession>>>> = Arc::new(Mutex::new(None));
        let runner = build_runner(host, project_id, id, slot.clone()).await?;
        let session = Arc::new(BuilderSession {
            id,
            project_id,
            events: Mutex::new(Vec::new()),
            live,
            runner: Mutex::new(Some(Arc::new(runner))),
            history: self.history_file(project_id, id),
            busy: AtomicBool::new(false),
            stop_requested: AtomicBool::new(false),
            tokens: AtomicU64::new(0),
            budget: token_budget(),
        });
        *slot.lock().expect("plan slot") = Some(session.clone());
        self.sessions
            .lock()
            .expect("builder sessions lock")
            .insert(id, session.clone());
        self.send(host, &session, message).await?;
        Ok(session)
    }
}

/// The builder agent for one session: its model, the Studio tools scoped to
/// the project, and a runner with a fresh session store.
async fn build_runner(
    host: &LocalHost,
    project_id: Uuid,
    id: Uuid,
    slot: Arc<Mutex<Option<Arc<BuilderSession>>>>,
) -> Result<Runner, String> {
    {
        let model = build_model()?;

        let studio_tool = |name: &'static str, description: &'static str| {
            let host = host.clone();
            FunctionTool::new(name, description, move |_context, mut arguments: Value| {
                let host = host.clone();
                async move {
                    // The builder works on the project it was opened for.
                    if let Some(object) = arguments.as_object_mut() {
                        object.insert("project".into(), json!(project_id.to_string()));
                    }
                    let result = crate::mcp::call_tool(&host, name, &arguments).await;
                    Ok(match result {
                        Ok(value) => {
                            if name == "studio_write_project" || name == "studio_edit_project" || name == "studio_add_template" {
                                announce(&host, project_id, &value);
                            }
                            value
                        }
                        // A failed tool is something the model reads and acts on.
                        Err(message) => json!({ "error": message }),
                    })
                }
            })
        };
        let plan_slot = slot.clone();
        let plan_tool = FunctionTool::new(
            "update_plan",
            "Show the person your plan as a short checklist. Pass the whole plan each time, \
             with each step's status: pending, active or done.",
            move |_context, arguments: Value| {
                let plan_slot = plan_slot.clone();
                async move {
                    let steps: Vec<PlanStep> =
                        serde_json::from_value(arguments.get("steps").cloned().unwrap_or_default())
                            .unwrap_or_default();
                    if let Some(session) = plan_slot.lock().expect("plan slot").as_ref() {
                        session.emit(BuilderEventKind::Plan { steps });
                    }
                    Ok(json!({ "shown": true }))
                }
            },
        )
        .with_parameters_schema::<PlanArguments>();
        let handoff_slot = slot.clone();
        let handoff_tool = FunctionTool::new(
            "studio_handoff",
            "Hand work that needs code (a tool server's implementation, a custom tool) to the \
             person's coding agent: the task is shown to the person, who sends it on. Studio \
             notices the change when it lands.",
            move |_context, arguments: Value| {
                let handoff_slot = handoff_slot.clone();
                async move {
                    let task = arguments.get("task").and_then(Value::as_str).unwrap_or_default().trim().to_owned();
                    if task.is_empty() {
                        return Ok(json!({ "error": "`task` is empty: say what to build and how to know it is done" }));
                    }
                    let files = arguments
                        .get("files")
                        .and_then(Value::as_array)
                        .map(|files| files.iter().filter_map(Value::as_str).map(str::to_owned).collect())
                        .unwrap_or_default();
                    if let Some(session) = handoff_slot.lock().expect("handoff slot").as_ref() {
                        session.emit(BuilderEventKind::Handoff { task, files });
                    }
                    Ok(json!({
                        "shown": true,
                        "next": "Shown to the person with a button to send it to their coding agent; nothing has been sent. Do not wait for it in this turn. Say the task is ready for them to send (not that you sent it). When the code lands it shows up as a change; then test it."
                    }))
                }
            },
        )
        .with_parameters_schema::<HandoffArguments>();
        let example_tool = FunctionTool::new(
            "studio_example_project",
            "Return the document of a valid example project so you can copy the shape of a \
             component kind this project does not have yet.",
            |_context, arguments: Value| async move {
                let start = arguments
                    .get("start")
                    .and_then(Value::as_str)
                    .unwrap_or("agent");
                Ok(match crate::cli::starter_bundle("Example", start) {
                    Ok(bundle) => json!({ "document": bundle.project }),
                    Err(error) => json!({ "error": error.to_string() }),
                })
            },
        )
        .with_parameters_schema::<ExampleArguments>();

        let agent = LlmAgentBuilder::new("builder")
            .description("Edits an ADK Studio project on request.")
            .instruction(INSTRUCTION)
            .model(model)
            .tool(Arc::new(
                studio_tool(
                    "studio_read_project",
                    "Return the project's executable document and its current revision.",
                )
                .with_parameters_schema::<NoArguments>()
                .with_read_only(true),
            ))
            .tool(Arc::new(
                studio_tool(
                    "studio_check",
                    "Validate the project as saved and return its findings.",
                )
                .with_parameters_schema::<NoArguments>()
                .with_read_only(true),
            ))
            .tool(Arc::new(
                studio_tool(
                    "studio_replay",
                    "Replay an earlier run's messages on the project as it is now and return \
                     each old answer beside the new one. Use it after changing an agent to \
                     check the fix against the conversation that showed the problem.",
                )
                .with_parameters_schema::<ReplayArguments>()
                .with_read_only(true),
            ))
            .tool(Arc::new(
                studio_tool(
                    "studio_run_tests",
                    "Replay the project's tests with their scripted replies. Free, no provider \
                     key. Returns pass or fail per case with the reason.",
                )
                .with_parameters_schema::<NoArguments>()
                .with_read_only(true),
            ))
            .tool(Arc::new(
                studio_tool(
                    "studio_edit_project",
                    "Change the fields you name in the project document. Returns the new \
                     revision and the findings. All edits apply or none do; a refusal says \
                     which path or field to correct.",
                )
                .with_parameters_schema::<EditArguments>(),
            ))
            .tool(Arc::new(
                studio_tool(
                    "studio_write_project",
                    "Replace the project's executable document. Returns the new revision and \
                     the findings. Refused if the document is invalid or the revision moved.",
                )
                .with_parameters_schema::<WriteArguments>(),
            ))
            .tool(Arc::new(
                studio_tool(
                    "studio_test_tool_server",
                    "Start one of the project's MCP tool servers, list the tools it really \
                     offers and stop it. Returns ok: false with the reason if it cannot start.",
                )
                .with_parameters_schema::<TestToolServerArguments>()
                .with_read_only(true),
            ))
            .tool(Arc::new(
                studio_tool(
                    "studio_library",
                    "Find ready-made agent templates by words or category, or get one in full \
                     (its agents' instructions, how they run, first messages and tests) by id.",
                )
                .with_parameters_schema::<LibraryArguments>()
                .with_read_only(true),
            ))
            .tool(Arc::new(
                studio_tool(
                    "studio_add_template",
                    "Add a library template's agents to the project, beside what is there, \
                     with an entrypoint and tests of their own. Returns the new revision and \
                     the findings, and what was added.",
                )
                .with_parameters_schema::<AddTemplateArguments>(),
            ))
            .tool(Arc::new(example_tool.with_read_only(true)))
            .tool(Arc::new(handoff_tool))
            .tool(Arc::new(plan_tool))
            .build()
            .map_err(|error| format!("could not build the builder agent: {error}"))?;

        let session_service: Arc<dyn SessionService> = Arc::new(InMemorySessionService::new());
        session_service
            .create(CreateRequest {
                app_name: APP.into(),
                user_id: USER.into(),
                session_id: Some(id.to_string()),
                state: HashMap::new(),
            })
            .await
            .map_err(|error| format!("could not start a builder session: {error}"))?;
        let runner = Runner::builder()
            .app_name(APP)
            .agent(Arc::new(agent))
            .session_service(session_service)
            .build()
            .map_err(|error| format!("could not start the builder: {error}"))?;
        Ok(runner)
    }
}

impl BuilderManager {
    /// Give the builder a message: a new turn when it is idle, a steer when it
    /// is in the middle of one.
    pub async fn send(
        &self,
        host: &LocalHost,
        session: &Arc<BuilderSession>,
        message: String,
    ) -> Result<(), String> {
        let message = message.trim().to_string();
        if message.is_empty() {
            return Err("say what you want the builder to do".into());
        }
        if session.tokens.load(Ordering::SeqCst) >= session.budget {
            return Err(format!(
                "this session has spent its budget of {} tokens. Start a new one to go on.",
                session.budget
            ));
        }
        if session.busy.swap(true, Ordering::SeqCst) {
            // Mid-turn: the message reaches the running turn between model calls.
            let identity = session.identity()?;
            let runner = session
                .runner()
                .ok_or("the builder is still starting; send that again in a moment")?;
            runner
                .steer(&identity, Content::new("user").with_text(&message))
                .await
                .map_err(|error| format!("the builder could not take that right now: {error}"))?;
            session.emit(BuilderEventKind::User {
                text: message,
                steered: true,
            });
            return Ok(());
        }
        session.stop_requested.store(false, Ordering::SeqCst);
        // A session read back from history has no runner yet. Start one, and
        // give the model the conversation it is continuing: the project file
        // holds what was built, this holds what was said.
        let mut prompt = message.clone();
        if session.runner().is_none() {
            let slot = Arc::new(Mutex::new(Some(session.clone())));
            let runner = match build_runner(host, session.project_id, session.id, slot).await {
                Ok(runner) => runner,
                Err(error) => {
                    session.busy.store(false, Ordering::SeqCst);
                    return Err(error);
                }
            };
            *session.runner.lock().expect("builder runner lock") = Some(Arc::new(runner));
            let earlier = session.events.lock().expect("builder events lock").clone();
            if let Some(earlier) = earlier_conversation(&earlier) {
                prompt = format!(
                    "Earlier in this conversation, before Studio restarted:\n{earlier}\n\n\
                     Revision numbers start again from 1 when Studio restarts, so a lower \
                     number than you saw before is expected; do not mention it. Read the \
                     project again before changing it. Now the person says:\n{message}"
                );
            }
        }
        session.emit(BuilderEventKind::User {
            text: message.clone(),
            steered: false,
        });
        session.emit(BuilderEventKind::Status {
            state: BuilderState::Running,
            message: None,
        });
        let session = session.clone();
        tokio::spawn(async move {
            let outcome = run_turn(&session, prompt).await;
            session.busy.store(false, Ordering::SeqCst);
            let (state, message) = match outcome {
                _ if session.tokens.load(Ordering::SeqCst) >= session.budget => (
                    BuilderState::BudgetSpent,
                    Some(format!(
                        "Stopped: this session spent its budget of {} tokens.",
                        session.budget
                    )),
                ),
                _ if session.stop_requested.load(Ordering::SeqCst) => {
                    (BuilderState::Stopped, Some("Stopped.".into()))
                }
                Ok(()) => (BuilderState::Idle, None),
                Err(error) => (BuilderState::Failed, Some(error)),
            };
            session.emit(BuilderEventKind::Status { state, message });
        });
        Ok(())
    }

    /// Stop the running turn. What it already wrote stays, and is reviewable.
    pub fn stop(&self, session: &BuilderSession) {
        session.stop_requested.store(true, Ordering::SeqCst);
        if let Some(runner) = session.runner() {
            runner.interrupt_identity(APP, USER, &session.id.to_string());
        }
    }
}

/// Tell the canvas that the builder saved a revision, the same way a change
/// on disk is announced, so it is shown for review.
fn announce(host: &LocalHost, project_id: Uuid, result: &Value) {
    let Some(revision) = result["project"]["revision"].as_u64() else {
        return;
    };
    host.files.announce(DiskChange {
        project_id: Some(project_id),
        revision: Some(revision),
        kind: DiskChangeKind::Edited,
        path: result["project"]["path"]
            .as_str()
            .unwrap_or(".")
            .to_string(),
        message: None,
        source: "builder",
    });
}

async fn run_turn(session: &Arc<BuilderSession>, message: String) -> Result<(), String> {
    let friendly = |error: &dyn std::fmt::Display| format!("The builder stopped: {error}");
    let runner = session
        .runner()
        .ok_or("The builder stopped: it was not started for this session")?;
    let mut stream = runner
        .run(
            UserId::new(USER).map_err(|error| friendly(&error))?,
            SessionId::new(session.id.to_string()).map_err(|error| friendly(&error))?,
            Content::new("user").with_text(message),
        )
        .await
        .map_err(|error| friendly(&error))?;
    // A streamed reply arrives as partial events and then once more complete;
    // show the pieces, and the complete text only when there were none.
    let mut streamed = false;
    while let Some(event) = stream.next().await {
        if session.stop_requested.load(Ordering::SeqCst) {
            return Ok(());
        }
        let event = event.map_err(|error| friendly(&error))?;
        if let Some(usage) = &event.llm_response.usage_metadata {
            let total = u64::try_from(usage.total_token_count.max(0)).unwrap_or(0);
            // Each model call reports its own total; the session spends the sum.
            if !event.llm_response.partial && total > 0 {
                let spent = session.tokens.fetch_add(total, Ordering::SeqCst) + total;
                session.emit(BuilderEventKind::Usage {
                    tokens: spent,
                    budget: session.budget,
                });
                if spent >= session.budget {
                    runner.interrupt_identity(APP, USER, &session.id.to_string());
                    return Ok(());
                }
            }
        }
        for call in event.tool_calls() {
            session.emit(BuilderEventKind::Tool {
                call_id: call.call_id.unwrap_or_default().to_string(),
                name: call.name.to_string(),
                summary: call_summary(call.name, call.args),
            });
        }
        for result in event.tool_results() {
            let (ok, summary) = result_summary(result.name, result.response);
            session.emit(BuilderEventKind::ToolResult {
                call_id: result.call_id.unwrap_or_default().to_string(),
                name: result.name.to_string(),
                ok,
                summary,
            });
        }
        if let Some(content) = event.content() {
            let text: String = content
                .parts
                .iter()
                .filter_map(|part| match part {
                    Part::Text { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            if event.llm_response.partial {
                if !text.is_empty() {
                    streamed = true;
                    session.emit(BuilderEventKind::Text { text });
                }
            } else {
                if !streamed && !text.is_empty() && event.author == "builder" {
                    session.emit(BuilderEventKind::Text { text });
                }
                streamed = false;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod default_model_tests {
    use super::CANDIDATES;
    use crate::schema::{NodeKind, Provider, WorkflowSchema};
    use adk_model::catalog::{ModelLifecycle, lookup_model};

    /// A provider retires models between Studio releases, and a new project or
    /// builder session that starts on one fails at its first call.
    #[test]
    fn every_default_model_is_one_the_provider_still_offers() {
        let mut defaults: Vec<(&str, String)> = CANDIDATES
            .iter()
            .map(|(provider, _, model)| (*provider, (*model).to_owned()))
            .collect();
        for provider in [Provider::Gemini, Provider::OpenAi, Provider::Anthropic] {
            defaults.push((
                provider.cargo_feature(),
                provider.default_model().to_owned(),
            ));
        }
        for node in WorkflowSchema::with_entry("starter").nodes {
            if let NodeKind::Agent { model, .. } = node.kind {
                defaults.push(("gemini", model));
            }
        }
        for (provider, model) in defaults {
            let entry = lookup_model(provider, &model)
                .unwrap_or_else(|| panic!("{provider} model {model} is not in the catalog"));
            assert_eq!(
                entry.lifecycle,
                ModelLifecycle::Active,
                "{provider} model {model}"
            );
        }
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    fn event(sequence: u64, kind: BuilderEventKind) -> BuilderEvent {
        BuilderEvent { sequence, kind }
    }

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("adk-studio-builder-{}", Uuid::now_v7().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_newest_conversation_of_each_project_comes_back_after_a_restart() {
        let dir = scratch();
        let project = Uuid::now_v7();
        let older = Uuid::now_v7();
        let newer = Uuid::now_v7();
        let file = |id: Uuid| dir.join(project.to_string()).join(format!("{id}.jsonl"));
        append_history(&file(older), &event(1, BuilderEventKind::User { text: "old".into(), steered: false }));
        for (sequence, kind) in [
            BuilderEventKind::User { text: "Add a refunds agent".into(), steered: false },
            BuilderEventKind::Status { state: BuilderState::Running, message: None },
            BuilderEventKind::Text { text: "Adding it now.".into() },
            BuilderEventKind::Usage { tokens: 1200, budget: 400_000 },
        ]
        .into_iter()
        .enumerate()
        {
            append_history(&file(newer), &event(sequence as u64 + 1, kind));
        }
        // The server died mid-write.
        let mut text = std::fs::read_to_string(file(newer)).unwrap();
        text.push_str("{\"sequence\":5,\"ty");
        std::fs::write(file(newer), text).unwrap();

        let manager = BuilderManager::with_history(dir.clone());
        let session = manager.latest_for(project).expect("the conversation is back");
        assert_eq!(session.id, newer);
        assert!(!session.is_busy());
        assert!(session.runner().is_none(), "no model is started until someone writes");
        assert_eq!(session.tokens.load(Ordering::SeqCst), 1200);
        let (events, _) = session.follow(0);
        assert_eq!(events.len(), 5, "four kept, the torn line skipped, one added");
        match &events[4].kind {
            BuilderEventKind::Status { state, message } => {
                assert_eq!(*state, BuilderState::Stopped);
                assert!(message.as_deref().unwrap_or_default().contains("Studio stopped"));
            }
            other => panic!("expected a stopped status, got {other:?}"),
        }
        // The added status is on disk too, so the next restart agrees.
        assert_eq!(read_history(&file(newer)).len(), 5);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_continued_conversation_tells_the_model_what_was_said() {
        let events = vec![
            event(1, BuilderEventKind::User { text: "Add a refunds agent".into(), steered: false }),
            event(2, BuilderEventKind::Text { text: "Added ".into() }),
            event(3, BuilderEventKind::Text { text: "Refunds.".into() }),
            event(4, BuilderEventKind::ToolResult {
                call_id: "c".into(),
                name: "studio_edit_project".into(),
                ok: true,
                summary: "Saved revision 2 · no findings".into(),
            }),
            event(5, BuilderEventKind::User { text: "Now test it".into(), steered: false }),
        ];
        assert_eq!(
            earlier_conversation(&events).unwrap(),
            "Person: Add a refunds agent\n(you changed the project: Saved revision 2 · no findings)\nBuilder: Added Refunds.\nPerson: Now test it"
        );
        assert_eq!(earlier_conversation(&[]), None);

        let long = (0..400)
            .map(|index| event(index, BuilderEventKind::User { text: format!("message {index} {}", "x".repeat(40)), steered: false }))
            .collect::<Vec<_>>();
        let kept = earlier_conversation(&long).unwrap();
        assert!(kept.len() <= 6000, "{}", kept.len());
        assert!(kept.ends_with(&format!("message 399 {}", "x".repeat(40))), "the newest is kept");
    }

    #[test]
    fn without_history_nothing_is_written_or_read() {
        let manager = BuilderManager::default();
        assert!(manager.history_file(Uuid::now_v7(), Uuid::now_v7()).is_none());
        assert!(BuilderManager::with_history(std::env::temp_dir().join("adk-studio-builder-missing")).latest_for(Uuid::now_v7()).is_none());
    }
}
