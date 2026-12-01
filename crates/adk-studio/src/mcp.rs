//! Studio as MCP tools for a coding agent, over stdio.
//!
//! `adk-studio mcp` speaks the Model Context Protocol's JSON-RPC over stdin
//! and stdout, one message per line. The tools are the CLI's commands with the
//! same results, so an agent that edits `studio.project.json` directly can ask
//! Studio whether what it wrote is valid, and an agent that prefers a typed
//! call can go through `studio_write_project` and get the findings back.
//!
//! The transport is implemented here rather than through an SDK: the surface
//! is five methods, and owning it keeps stdout free of anything but protocol.

use crate::cli::{self, ProjectRef, check_report};
use crate::local_host::{LocalHost, describe_workspace};
use crate::store::{RevisionedProjectStore, SaveProjectRevision, WorkspaceScope};
use serde_json::{Value, json};
use std::path::PathBuf;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use uuid::Uuid;

/// Protocol revision answered when the client does not name one we know.
const PROTOCOL_VERSION: &str = "2025-06-18";
const KNOWN_PROTOCOLS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// Author recorded on a revision written through an MCP tool.
pub const AGENT_AUTHOR: Uuid = Uuid::from_u128(0x6167_656e_7400_0000_0000_0000_0000_0001);

const INSTRUCTIONS: &str = "ADK Studio keeps each agent project as plain files in the workspace: \
`<folder>/studio.project.json` (what the project does) and `<folder>/studio.layout.json` (canvas \
positions). To change a project, prefer studio_edit_project: it changes the fields you name and \
leaves the rest alone. Use studio_write_project to replace the whole document, or edit the file \
directly. Whichever you use, call \
studio_check afterwards and fix every finding with severity `error` before you say you are done. \
Then try what you built: studio_run_tests replays the project's tests for free, and studio_talk sends \
a message to the running agent and returns its reply and tool calls. \
Never change a project's `project_id`. A person may have the canvas open on the same files; they \
see your edits as they land. \
An agent gets tools from MCP tool servers: add an entry to the document's `toolsets` map (`{id, key, \
name, spec: {kind: \"mcp\", config: {command, arguments, credentials}}, annotations: {}}`), then list \
`{toolset_id}` in the agent's `spec.config.core.toolsets`. `command` is one program name; everything \
else goes in `arguments`. Never write a secret into the document: name a slot in `credentials` (and \
declare it in `credential_requirements`); at run time it reaches the server as the environment \
variable spelled like the slot in upper case. A remote server reached over HTTP is \
`spec: {kind: \"mcp_remote\", config: {url, headers: [{name, credential: {key}, prefix}]}}`: a header's \
value is the credential's, after `prefix` (`\"Bearer \"`); never put a token in the URL or the prefix. \
To hold some tools for a person's decision, set `confirmation` on the agent's toolset reference: \
`{\"mode\": \"all\"}` for every tool from that server, or `{\"mode\": \"tools\", \"tools\": [names]}`; \
`tool_reliability.confirmation` `{\"mode\": \"always\"}` covers every tool of the agent. Call \
studio_test_tool_server to see the server's real tools before you rely on them. \
An agent can also answer with forms and cards it draws (A2UI, ADK-Rust's adk-surface): add a toolset \
`{id, key, name, spec: {kind: \"builtin\", config: {adapter: \"adk_surface_genui_forms\"}}, annotations: {}}` \
and list it in a model agent's toolsets. The agent then has render_form, render_card, render_table, \
render_screen, patch_surface and delete_surface. A form's buttons name a tool of the agent's own \
(`actions: [{id, label, tool, args}]`, each argument a constant or `{\"path\": \"/field\"}`); \
when the person sends the form, that tool call comes back to the agent in the next turn, so the \
entrypoint must be a conversation. The button's tool must do something (from one of the agent's tool \
servers), never a drawing tool, or the drawing is refused. \
A workflow is a graph in `workflows` (spec kind `declarative`): `nodes` are steps with a \
`runtime_name` (an agent step runs one of the project's agents; a passthrough step is where a router \
sits; action steps are set, transform, switch, loop, merge, wait and trigger) and `edges` are \
`entry`, `direct` and `conditional` (a `router` picks one of `routes`, each to a step or the end). \
An agent step writes its last reply to the state field named like its runtime name, so a \
`state_field` router on that name routes on what the agent said; declare the field in \
`state.channels` and add a route labelled `default` for any other reply (in a loop, make the way \
out the default and label the way back, since the build's scripted check gives a reply no route \
names). A step two or more connections lead to needs `graph_policy.fan_in`. An entrypoint runs the \
workflow when its `runnable` names the workflow. studio_describe_project lists each workflow's \
steps and routes; the canvas draws them on the same plane as the agents. \
An agent that should draw charts, metrics, sparklines and progress as well as forms and cards gets \
the toolset with adapter `adk_ui_insight` instead of `adk_surface_genui_forms` (never both); it then \
draws Chart, VegaLite, Sparkline, Metric, KeyValue, Progress and Badge components with render_screen, \
the numbers bound from dataModel. An agent can search the web with its model provider's own search (Anthropic, Gemini, OpenAI): a \
toolset `{id, key, name, spec: {kind: \"builtin\", config: {adapter: \"adk_web_search\"}}, annotations: {}}` \
listed in the agent's toolsets; tell it in its instruction to cite links. \
Before writing agents from nothing, look in the agent library: studio_library lists ready-made \
templates (marketing, sales, support, creative, writing, research, operations, people, \
engineering, finance, education, personal) and returns one with its full instructions. \
studio_create_project with `template` starts a project from one; studio_add_template adds one's \
agents to an existing project, with an entrypoint and tests of their own. \
To have an agent work on its own at set times (a morning brief, a weekly competitor check), add a \
schedule with studio_schedules: the Studio server runs it, and anything that needs approval waits \
for a person. \
Before setting an agent's model, call studio_models: it lists the exact model ids the provider \
offers at the endpoint Studio reaches it at. A person can point OpenAI at any OpenAI-compatible \
server (OPENAI_BASE_URL) and Anthropic at a gateway (ANTHROPIC_BASE_URL); there the usual model \
names may not exist, and provider web search may not be offered. \
A team is in `teams`: members that each run one of the project's agents, a `supervisor` \
topology naming the coordinator member, and `relationships` from the coordinator to members, \
`delegate` (called like a tool, the coordinator carries on) or `handoff` (the member takes the \
conversation). The coordinator must be an LLM agent. ADK-Rust builds supervisor teams only; \
sequential, parallel, router and graph teams are refused with a finding (use Sequential or \
Parallel agents, or a workflow). An entrypoint runs the team when its `runnable` names it.";

/// Serve until stdin closes.
pub async fn serve_stdio(dir: PathBuf) -> anyhow::Result<()> {
    let host = cli::open(dir).await?;
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = tokio::io::stdout();
    while let Some(line) = lines.next_line().await? {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(line) {
            Ok(message) => handle(&host, message).await,
            Err(error) => Some(rpc_error(
                Value::Null,
                -32700,
                &format!("parse error: {error}"),
            )),
        };
        if let Some(reply) = reply {
            stdout.write_all(reply.to_string().as_bytes()).await?;
            stdout.write_all(b"\n").await?;
            stdout.flush().await?;
        }
    }
    // The client is gone: end the conversations it left open, so their
    // agents and tool servers do not outlive it.
    crate::chat::close_all().await;
    Ok(())
}

/// The bearer token `serve_http` requires, when one is set.
pub const MCP_TOKEN_ENV: &str = "ADK_STUDIO_MCP_TOKEN";

/// Serve the same tools over streamable HTTP at `http://127.0.0.1:<port>/mcp`.
///
/// Each POST carries one JSON-RPC message and a request gets its answer as
/// JSON. The server sends nothing unprompted, so there is no event stream:
/// GET is refused, which the transport allows. With `ADK_STUDIO_MCP_TOKEN`
/// set, every request must carry `Authorization: Bearer <token>`.
pub async fn serve_http(dir: PathBuf, port: u16) -> anyhow::Result<()> {
    use axum::http::{HeaderMap, StatusCode, header};
    use axum::response::IntoResponse;

    let host = cli::open(dir).await?;
    let token = std::env::var(MCP_TOKEN_ENV).ok().filter(|token| !token.is_empty());
    let authorized = move |headers: &HeaderMap| match &token {
        None => true,
        Some(token) => headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value == format!("Bearer {token}")),
    };
    let post = {
        let authorized = authorized.clone();
        move |headers: HeaderMap, body: axum::body::Bytes| {
            let host = host.clone();
            let authorized = authorized(&headers);
            async move {
                if !authorized {
                    return (StatusCode::UNAUTHORIZED, "a bearer token is required").into_response();
                }
                // JSON only: a browser cannot send that to another site without
                // a CORS preflight, which this server never answers.
                let json = headers
                    .get(header::CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok())
                    .is_some_and(|value| value.trim().to_ascii_lowercase().starts_with("application/json"));
                if !json {
                    return (StatusCode::UNSUPPORTED_MEDIA_TYPE, "send JSON-RPC as application/json").into_response();
                }
                let message = match serde_json::from_slice::<Value>(&body) {
                    Ok(message) => message,
                    Err(error) => {
                        let reply = rpc_error(Value::Null, -32700, &format!("parse error: {error}"));
                        return (StatusCode::BAD_REQUEST, axum::Json(reply)).into_response();
                    }
                };
                match handle(&host, message).await {
                    Some(reply) => axum::Json(reply).into_response(),
                    // A notification or a response: accepted, nothing to say.
                    None => StatusCode::ACCEPTED.into_response(),
                }
            }
        }
    };
    // The same guard as the Studio server: loopback host names only (no DNS
    // rebinding), and no changes from another website or another local port.
    let app = axum::Router::new()
        .route(
            "/mcp",
            axum::routing::post(post)
                .get(|| async { StatusCode::METHOD_NOT_ALLOWED })
                .delete(|| async { StatusCode::METHOD_NOT_ALLOWED }),
        )
        .layer(axum::middleware::from_fn(crate::local_host::loopback_host_only));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    eprintln!(
        "ADK Studio MCP server at http://{}/mcp",
        listener.local_addr()?
    );
    axum::serve(listener, app).await?;
    crate::chat::close_all().await;
    Ok(())
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// Answer one JSON-RPC message. Notifications get no reply.
pub async fn handle(host: &LocalHost, message: Value) -> Option<Value> {
    let method = message.get("method").and_then(Value::as_str)?.to_string();
    let id = message.get("id").cloned();
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    // No id means a notification: act on it if we understand it, say nothing.
    let id = id?;
    Some(match method.as_str() {
        "initialize" => {
            let requested = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL_VERSION);
            let version = if KNOWN_PROTOCOLS.contains(&requested) {
                requested
            } else {
                PROTOCOL_VERSION
            };
            rpc_result(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {
                        "name": "adk-studio",
                        "title": "ADK Studio",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "instructions": INSTRUCTIONS,
                }),
            )
        }
        "ping" => rpc_result(id, json!({})),
        "tools/list" => rpc_result(id, json!({"tools": tools()})),
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match call(host, name, &arguments).await {
                Ok(value) => rpc_result(id, tool_result(&value, false)),
                Err(ToolError::Unknown) => rpc_error(id, -32602, &format!("unknown tool `{name}`")),
                // A tool that ran and failed is a result the model can read and
                // act on, not a protocol error.
                Err(ToolError::Failed(message)) => {
                    rpc_result(id, tool_result(&json!({"error": message}), true))
                }
            }
        }
        _ => rpc_error(id, -32601, &format!("method `{method}` is not supported")),
    })
}

fn tool_result(value: &Value, is_error: bool) -> Value {
    json!({
        "content": [{
            "type": "text",
            "text": serde_json::to_string_pretty(value).unwrap_or_default(),
        }],
        "structuredContent": value,
        "isError": is_error,
    })
}

enum ToolError {
    Unknown,
    Failed(String),
}

impl<E: std::fmt::Display> From<E> for ToolError {
    fn from(error: E) -> Self {
        Self::Failed(format!("{error:#}"))
    }
}

fn project_argument() -> Value {
    json!({
        "type": "string",
        "description": "Project name, id or folder. Optional when the workspace has exactly one project.",
    })
}

/// The tool catalogue. Names are stable; descriptions say when to use each.
pub fn tools() -> Value {
    json!([
        {
            "name": "studio_workspace",
            "title": "Describe the workspace",
            "description": "List the ADK Studio projects in the workspace with their folders and revisions, and any project file Studio currently refuses with the reason. Call this first.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "studio_read_project",
            "title": "Read a project",
            "description": "Return a project's executable document (the content of studio.project.json), its revision and the path of its file. Use the revision as `expected_revision` when writing.",
            "inputSchema": {
                "type": "object",
                "properties": {"project": project_argument()},
                "additionalProperties": false,
            },
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "studio_describe_project",
            "title": "Describe a project",
            "description": "Return a short readable summary of a project: its agents, models, instructions and entrypoints. Cheaper than reading the whole document.",
            "inputSchema": {
                "type": "object",
                "properties": {"project": project_argument()},
                "additionalProperties": false,
            },
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "studio_compare",
            "title": "Compare a project with a commit",
            "description": "List what changed in a project since a git revision (default HEAD, the last commit), component by component: agents, entrypoints, tool servers and test suites added, removed or changed, with which fields changed in words and one summary sentence each. Use it to review your own edits before handing them over, or to see what someone else changed. Fails with a clear message when the workspace is not in git or the revision names nothing.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": project_argument(),
                    "base": {"type": "string", "description": "HEAD (default), HEAD~N, a branch or tag name, or a commit id."},
                },
                "additionalProperties": false,
            },
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "studio_check",
            "title": "Check a project",
            "description": "Validate a project as it is on disk and return its findings, each with a stable code, a severity, a path into the document and a message. Call this after every change. A project with any `error` finding cannot be built or run.",
            "inputSchema": {
                "type": "object",
                "properties": {"project": project_argument()},
                "additionalProperties": false,
            },
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "studio_run_tests",
            "title": "Run a project's tests",
            "description": "Run every test suite in the project's `evaluation_suites` with their scripted replies (no provider key, no cost) and return, per case, whether it passed and why not in one sentence. The first run builds the project, which can take a minute. Run this after changing an agent or its tests.",
            "inputSchema": {
                "type": "object",
                "properties": {"project": project_argument()},
                "additionalProperties": false,
            },
        },
        {
            "name": "studio_replay",
            "title": "Replay a conversation on the project as it is now",
            "description": "Send an earlier run's messages, in order, to a new run of the same entrypoint on the project's current revision, and return each old answer beside the new one. Use it after changing an agent to check the change against the conversation that showed the problem. Tool calls that need approval are declined during a replay. A live replay calls the model provider and costs tokens; `scripted: true` costs nothing but only shows the wiring. Run ids come from the run list or from studio_talk.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "run_id": {"type": "string", "description": "The run to replay."},
                    "scripted": {"type": "boolean", "description": "Use the scripted model: no provider key, no cost."},
                },
                "required": ["run_id"],
                "additionalProperties": false,
            },
        },
        {
            "name": "studio_talk",
            "title": "Talk to a project's agent",
            "description": "Send one message to the project's agent and return its reply, the tool calls it made and the tokens spent. This runs the real project, exactly as the Console in the UI does: the first call builds it (up to a minute), and a live run calls the model provider, so it needs that provider's key in the environment and costs tokens. Pass `scripted: true` to try the wiring with a canned reply, no key and no cost. The answer's `run_id` continues the same conversation on the next call; pass `end: true` on the last message. An agent set to ask before using tools pauses instead of calling one: the answer then has `held: {call_id, name, arguments}` and the turn is not over. Decide it with `decision: {call_id, allow, reason?}` on the same `run_id`; allow only what the person you work for would. An agent that draws answers with `drawn` steps (forms and cards in plain text); send a form back with `form`. Use this to check that an agent you built behaves as intended.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": project_argument(),
                    "message": {"type": "string", "description": "What to say to the agent."},
                    "entrypoint": {"type": "string", "description": "Entrypoint key or name. Optional when the project has one."},
                    "run_id": {"type": "string", "description": "Continue this conversation instead of starting one."},
                    "scripted": {"type": "boolean", "description": "Use the scripted model: no provider key, no cost."},
                    "max_tokens": {"type": "integer", "minimum": 1, "description": "Token ceiling for a new run."},
                    "scripted_tool_call": {"type": "object", "description": "With `scripted`: one real tool call the scripted model makes before its reply, `{name, arguments}`. Tries a tool server or an approval without a provider."},
                    "end": {"type": "boolean", "description": "Stop the run after this reply."},
                    "form": {
                        "type": "object",
                        "description": "Send a form the agent drew (a `drawn` step in a previous answer) instead of a message: {surface_id, values: {field: value}, action_id?, version?}. Needs the `run_id`. The values are checked against the form; the agent's next turn carries the call the form's button names.",
                    },
                    "decision": {
                        "type": "object",
                        "description": "Answer the tool call the conversation is holding (see `held` in the previous answer). Send it with `run_id` and no `message`.",
                        "properties": {
                            "call_id": {"type": "string"},
                            "allow": {"type": "boolean"},
                            "reason": {"type": "string", "description": "Why not; the agent's model is told."},
                        },
                        "required": ["call_id", "allow"],
                    },
                },
                "additionalProperties": false,
            },
        },
        {
            "name": "studio_test_tool_server",
            "title": "Test a tool server",
            "description": "Start one of a project's MCP tool servers on this machine, list the tools it really offers (name and description) and stop it. Use it after adding a server and before writing instructions that name its tools. Returns `ok: false` with the reason when the server cannot start.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": project_argument(),
                    "toolset": {"type": "string", "description": "The tool server's key, name or id."},
                },
                "required": ["toolset"],
                "additionalProperties": false,
            },
        },
        {
            "name": "studio_create_project",
            "title": "Create a project",
            "description": "Create a new project in its own folder from a starting point or a library template, and return where it is. `agent` is one agent with tools, `workflow` is a multi-step sequence, `team` is a coordinator with specialists, `blank` is empty. With `template` (an id from studio_library) the project starts as that template instead.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": {"type": "string", "description": "Project name. The folder is the name as a slug."},
                    "start": {"type": "string", "enum": ["agent", "workflow", "team", "blank"], "default": "agent"},
                    "template": {"type": "string", "description": "A library template's id, from studio_library. Instead of `start`."},
                },
                "required": ["name"],
                "additionalProperties": false,
            },
        },
        {
            "name": "studio_library",
            "title": "Browse the agent library",
            "description": "List the agent library's ready-made templates, find them by words or category, or get one in full (its agents' instructions, how they run, first messages and tests) by `id`. Start a project from one with studio_create_project and `template`, or add one to a project with studio_add_template.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {"type": "string", "description": "A template's id: returns that template in full."},
                    "query": {"type": "string", "description": "Words that must all appear in a template's id, name, summary or tags."},
                    "category": {"type": "string", "description": "marketing, sales, support, creative, writing, research, operations, people, engineering, finance, education or personal."},
                },
                "additionalProperties": false,
            },
        },
        {
            "name": "studio_schedules",
            "title": "Schedule a project's agent",
            "description": "List, add, pause, resume or remove schedules: a project's agent asked a fixed message at set times (five cron fields in a time zone), run by the Studio server while it runs over the workspace. A tool call that needs approval waits for a person. `list` returns each schedule with when it runs next and its last run.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["list", "add", "pause", "resume", "remove"], "default": "list"},
                    "project": project_argument(),
                    "message": {"type": "string", "description": "add: what the agent is asked each time."},
                    "cron": {"type": "string", "description": "add: five fields, minute hour day-of-month month day-of-week. `0 9 * * 1-5` is weekdays at 09:00."},
                    "timezone": {"type": "string", "description": "add: an IANA time zone such as Africa/Nairobi. Default UTC."},
                    "entrypoint": {"type": "string", "description": "add: the entrypoint's key or name; optional when the project has one."},
                    "id": {"type": "string", "description": "pause, resume, remove: the schedule's id."},
                },
                "additionalProperties": false,
            },
        },
        {
            "name": "studio_models",
            "title": "List the models a provider offers",
            "description": "List the model ids a provider (anthropic, gemini, openai) offers for conversation at the endpoint Studio reaches it at: the provider's own, or one set with OPENAI_BASE_URL or ANTHROPIC_BASE_URL. Without `provider`, every provider that has a key. Set an agent's model to one of these ids exactly.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "provider": {"type": "string", "enum": ["anthropic", "gemini", "openai"]},
                    "refresh": {"type": "boolean", "description": "Ask the endpoint again instead of using the list kept from the last ten minutes."},
                },
                "additionalProperties": false,
            },
        },
        {
            "name": "studio_add_template",
            "title": "Add a library template to a project",
            "description": "Add a library template's agents to an existing project, placed beside what is there, with an entrypoint of their own (to talk to them) and the template's tests. Names that clash get a number. Returns the new revision's findings and what was added.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": project_argument(),
                    "template": {"type": "string", "description": "The template's id, from studio_library."},
                    "expected_revision": {"type": "integer", "minimum": 1, "description": "The revision you read. Optional."},
                },
                "required": ["template"],
                "additionalProperties": false,
            },
        },
        {
            "name": "studio_edit_project",
            "title": "Edit part of a project",
            "description": "Change the fields you name in a project's document and return the new revision with its findings. Each edit has a JSON Pointer `path` into the document studio_read_project returns: `set` puts `value` there (creating or replacing it), `append` adds `value` to the list there, `remove` deletes it. All edits apply or none do. Refused, with nothing written, if a path does not exist (the error says what does), if the result is not a valid project (the error names the field), or if `expected_revision` is given and no longer current.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": project_argument(),
                    "expected_revision": {"type": "integer", "minimum": 1, "description": "The revision you read. Optional: without it the edits apply to the current revision."},
                    "edits": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
                            "type": "object",
                            "properties": {
                                "op": {"type": "string", "enum": ["set", "append", "remove"]},
                                "path": {"type": "string", "description": "JSON Pointer, e.g. /agents/<id>/name or /evaluation_suites"},
                                "value": {"description": "The new value, as JSON (not as a string of JSON). Not used by remove."},
                            },
                            "required": ["op", "path"],
                        },
                    },
                },
                "required": ["edits"],
                "additionalProperties": false,
            },
        },
        {
            "name": "studio_write_project",
            "title": "Write a project",
            "description": "Replace a project's executable document and return the new revision with its findings. Refused, with nothing written, if the document is structurally invalid or if `expected_revision` is no longer current (someone else changed the project: read it again). Canvas layout is kept.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": project_argument(),
                    "expected_revision": {"type": "integer", "minimum": 1, "description": "The revision you read."},
                    "document": {"type": "object", "description": "The full executable document, in the shape studio_read_project returns."},
                },
                "required": ["expected_revision", "document"],
                "additionalProperties": false,
            },
        },
    ])
}

/// Read a project document an agent sent, saying where it is wrong.
///
/// "missing field `name`" is no help in a document with forty names; the path
/// to the field is what lets an agent correct it in one step.
fn parse_document(document: Value) -> Result<adk_studio_core::StudioProjectDocument, ToolError> {
    // A model sometimes sends the document as a string of JSON.
    let document = match document {
        Value::String(text) => serde_json::from_str::<Value>(&text).map_err(|error| {
            ToolError::Failed(format!("`document` is a string that is not JSON: {error}"))
        })?,
        other => other,
    };
    serde_path_to_error::deserialize(document).map_err(|error| {
        let path = error.path().to_string();
        let place = if path == "." { "the top level".to_string() } else { format!("`{path}`") };
        ToolError::Failed(format!("not a valid project document: at {place}: {}", error.inner()))
    })
}

/// Run one Studio tool in-process. The builder inside Studio calls this, so
/// it and an external coding agent go through exactly the same code.
pub async fn call_tool(host: &LocalHost, name: &str, arguments: &Value) -> Result<Value, String> {
    match call(host, name, arguments).await {
        Ok(value) => Ok(value),
        Err(ToolError::Unknown) => Err(format!("unknown tool `{name}`")),
        Err(ToolError::Failed(message)) => Err(message),
    }
}

async fn call(host: &LocalHost, name: &str, arguments: &Value) -> Result<Value, ToolError> {
    let project = arguments.get("project").and_then(Value::as_str);
    match name {
        "studio_workspace" => Ok(serde_json::to_value(describe_workspace(&host.files).await)?),
        "studio_read_project" => {
            let loaded = cli::resolve(host, project).await?;
            let reference = ProjectRef::of(host, &loaded);
            let file = reference
                .path
                .as_deref()
                .map(|path| format!("{path}/{}", crate::workspace_store::PROJECT_FILE));
            Ok(json!({
                "project": reference,
                "file": file,
                "document": loaded.revision.bundle.project,
            }))
        }
        "studio_compare" => {
            let loaded = cli::resolve(host, project).await?;
            let base = arguments
                .get("base")
                .and_then(Value::as_str)
                .unwrap_or(crate::compare::DEFAULT_BASE);
            let comparison = crate::compare::compare_project(host, &loaded, base)
                .await
                .map_err(|error| ToolError::Failed(error.to_string()))?;
            let mut answer = serde_json::to_value(&comparison)?;
            if let Some(object) = answer.as_object_mut() {
                object.remove("base_document");
            }
            Ok(answer)
        }
        "studio_describe_project" => {
            let loaded = cli::resolve(host, project).await?;
            Ok(json!({
                "project": ProjectRef::of(host, &loaded),
                "description": crate::describe::render(&loaded),
            }))
        }
        "studio_check" => {
            let loaded = cli::resolve(host, project).await?;
            Ok(serde_json::to_value(check_report(host, &loaded))?)
        }
        "studio_test_tool_server" => {
            let loaded = cli::resolve(host, project).await?;
            let wanted = arguments
                .get("toolset")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|wanted| !wanted.is_empty())
                .ok_or_else(|| ToolError::Failed("`toolset` is required".into()))?;
            let toolsets = &loaded.revision.bundle.project.toolsets;
            let toolset = toolsets
                .values()
                .find(|toolset| {
                    toolset.key.as_str() == wanted
                        || toolset.name.eq_ignore_ascii_case(wanted)
                        || toolset.id.to_string() == wanted
                })
                .ok_or_else(|| {
                    let known: Vec<&str> = toolsets
                        .values()
                        .map(|toolset| toolset.key.as_str())
                        .collect();
                    ToolError::Failed(if known.is_empty() {
                        "this project has no tool servers".to_string()
                    } else {
                        format!(
                            "no tool server `{wanted}`; the project has: {}",
                            known.join(", ")
                        )
                    })
                })?;
            let Some(request) = crate::mcp_probe::ProbeRequest::for_toolset(&toolset.spec) else {
                return Err(ToolError::Failed(format!(
                    "`{}` is not an MCP tool server",
                    toolset.name
                )));
            };
            let mut answer = crate::local_host::probe_answer(&request).await;
            answer["toolset"] = json!({"key": toolset.key, "name": toolset.name});
            Ok(answer)
        }
        "studio_create_project" => {
            let name = arguments
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .ok_or_else(|| ToolError::Failed("`name` is required".into()))?;
            let start = arguments
                .get("start")
                .and_then(Value::as_str)
                .unwrap_or("agent");
            let bundle = match arguments.get("template").and_then(Value::as_str).map(str::trim).filter(|id| !id.is_empty()) {
                Some(id) => crate::library::build(cli::library_template(id)?, Uuid::now_v7(), name)?,
                None => cli::starter_bundle(name, start)?,
            };
            let loaded = host
                .files
                .create_revisioned(WorkspaceScope::local(), AGENT_AUTHOR, &bundle)
                .await?;
            Ok(serde_json::to_value(check_report(host, &loaded))?)
        }
        "studio_replay" => {
            let run_id = arguments
                .get("run_id")
                .and_then(Value::as_str)
                .and_then(|id| Uuid::parse_str(id).ok())
                .ok_or_else(|| ToolError::Failed("`run_id` must be a run's id".into()))?;
            let scripted = arguments.get("scripted").and_then(Value::as_bool).unwrap_or(false);
            let report = crate::replay::replay(host, run_id, scripted)
                .await
                .map_err(ToolError::Failed)?;
            let mut answer = serde_json::to_value(&report)?;
            answer["summary"] = json!(report.summary());
            Ok(answer)
        }
        "studio_talk" => {
            let loaded = cli::resolve(host, project).await?;
            let text = |key: &str| arguments.get(key).and_then(Value::as_str);
            let flag = |key: &str| arguments.get(key).and_then(Value::as_bool).unwrap_or(false);
            let run_id = match text("run_id") {
                Some(id) => Some(Uuid::parse_str(id).map_err(|_| {
                    ToolError::Failed("`run_id` is not a run id: pass the one a previous reply returned".into())
                })?),
                None => None,
            };
            let options = crate::chat::ChatOptions {
                entrypoint: text("entrypoint").map(str::to_owned),
                scripted: flag("scripted"),
                max_tokens: arguments.get("max_tokens").and_then(Value::as_u64),
                scripted_tool_call: arguments.get("scripted_tool_call").cloned(),
            };
            let decision = match arguments.get("decision") {
                None | Some(Value::Null) => None,
                Some(decision) => Some(crate::chat::Decision {
                    call_id: decision
                        .get("call_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| {
                            ToolError::Failed("`decision.call_id` is required: use the one in `held`".into())
                        })?
                        .to_owned(),
                    allow: decision.get("allow").and_then(Value::as_bool).ok_or_else(|| {
                        ToolError::Failed("`decision.allow` is required: true or false".into())
                    })?,
                    reason: decision.get("reason").and_then(Value::as_str).map(str::to_owned),
                }),
            };
            let form = match arguments.get("form") {
                None | Some(Value::Null) => None,
                Some(form) => Some(serde_json::from_value::<crate::drawn::FormSend>(form.clone()).map_err(|error| {
                    ToolError::Failed(format!(
                        "`form` is {{surface_id, values: {{field: value}}, action_id?, version?}}: {error}"
                    ))
                })?),
            };
            // A decision answers a held call, so it goes first; then a form.
            let say = match (decision, form) {
                (Some(decision), _) => crate::chat::Say::Decision(decision),
                (None, Some(form)) => crate::chat::Say::Form(form),
                (None, None) => crate::chat::Say::Message(text("message").unwrap_or_default()),
            };
            let report = crate::chat::talk(host, &loaded, run_id, say, &options, flag("end"))
            .await
            .map_err(ToolError::Failed)?;
            let mut answer = serde_json::to_value(&report)?;
            answer["open"] = json!(report.held.is_some() || (report.open() && !flag("end")));
            Ok(answer)
        }
        "studio_run_tests" => {
            let loaded = cli::resolve(host, project).await?;
            let report = crate::test_run::run_tests(host, &loaded).await;
            let mut answer = serde_json::to_value(&report)?;
            answer["summary"] = json!(crate::test_run::summary_line(report.totals));
            Ok(answer)
        }
        "studio_library" => {
            let library = crate::library::templates()?;
            if let Some(id) = arguments.get("id").and_then(Value::as_str) {
                return Ok(serde_json::to_value(cli::library_template(id)?)?);
            }
            let words: Vec<String> = arguments
                .get("query")
                .and_then(Value::as_str)
                .map(|query| query.split_whitespace().map(str::to_lowercase).collect())
                .unwrap_or_default();
            let category = arguments.get("category").and_then(Value::as_str);
            let found: Vec<Value> = library
                .iter()
                .filter(|template| category.is_none_or(|category| template.category == category))
                .filter(|template| {
                    let haystack = format!("{} {} {} {}", template.id, template.name, template.summary, template.tags.join(" ")).to_lowercase();
                    words.iter().all(|word| haystack.contains(word.as_str()))
                })
                .map(|template| {
                    json!({
                        "id": template.id,
                        "name": template.name,
                        "category": template.category,
                        "level": template.level,
                        "shape": template.shape(),
                        "summary": template.summary,
                        "agents": template.agents.iter().map(|agent| json!({"name": agent.name, "role": agent.description, "tools": agent.tools})).collect::<Vec<_>>(),
                    })
                })
                .collect();
            Ok(json!({ "templates": found, "count": found.len() }))
        }
        "studio_models" => {
            let refresh = arguments.get("refresh").and_then(Value::as_bool).unwrap_or(false);
            let asked: Vec<&str> = match arguments.get("provider").and_then(Value::as_str) {
                Some(provider) => vec![provider],
                None => crate::endpoints::PROVIDERS
                    .iter()
                    .copied()
                    .filter(|provider| crate::endpoints::key(provider).is_some())
                    .collect(),
            };
            let mut providers = Vec::new();
            for provider in asked {
                providers.push(match crate::endpoints::list_models(provider, refresh).await {
                    Ok(list) => json!({
                        "provider": provider,
                        "endpoint": list.endpoint.url,
                        "custom_endpoint": list.endpoint.custom,
                        "models": list.models.iter().map(|model| model.id.as_str()).collect::<Vec<_>>(),
                        "hidden": list.hidden,
                    }),
                    Err(error) => json!({
                        "provider": provider,
                        "endpoint": crate::endpoints::endpoint(provider).ok().map(|endpoint| endpoint.url),
                        "error": error.to_string(),
                    }),
                });
            }
            if providers.is_empty() {
                return Err(ToolError::Failed(
                    "no provider key is set: set ANTHROPIC_API_KEY, GEMINI_API_KEY or OPENAI_API_KEY in the environment Studio is started from".into(),
                ));
            }
            Ok(json!({ "providers": providers }))
        }
        "studio_schedules" => {
            let now = chrono::Utc::now();
            let text = |key: &str| arguments.get(key).and_then(Value::as_str).map(str::to_owned);
            let schedule_id = || -> Result<Uuid, ToolError> {
                text("id")
                    .and_then(|id| Uuid::parse_str(id.trim()).ok())
                    .ok_or_else(|| ToolError::Failed("`id` must be a schedule's id, from action list".into()))
            };
            let view = |schedule| serde_json::to_value(crate::schedules::WorkspaceSchedules::view(schedule, now));
            match text("action").as_deref().unwrap_or("list") {
                "list" => {
                    let views: Vec<_> = host
                        .schedules
                        .list()
                        .await
                        .map_err(ToolError::Failed)?
                        .into_iter()
                        .map(|schedule| crate::schedules::WorkspaceSchedules::view(schedule, now))
                        .collect();
                    Ok(json!({ "schedules": views }))
                }
                "add" => {
                    let loaded = cli::resolve(host, project).await?;
                    let (entrypoint_id, _) = crate::chat::pick_entrypoint(&loaded, text("entrypoint").as_deref())
                        .map_err(ToolError::Failed)?;
                    let key = loaded.revision.bundle.project.entrypoints[&entrypoint_id].key.to_string();
                    let created = host
                        .schedules
                        .create(
                            crate::schedules::ScheduleRequest {
                                project_id: Some(loaded.metadata.id),
                                entrypoint: Some(key),
                                message: text("message"),
                                cron: text("cron"),
                                timezone: text("timezone"),
                                enabled: Some(true),
                            },
                            now,
                        )
                        .await
                        .map_err(ToolError::Failed)?;
                    Ok(view(created)?)
                }
                action @ ("pause" | "resume") => {
                    let changed = host
                        .schedules
                        .change(
                            schedule_id()?,
                            crate::schedules::ScheduleRequest { enabled: Some(action == "resume"), ..Default::default() },
                        )
                        .await
                        .map_err(ToolError::Failed)?;
                    Ok(view(changed)?)
                }
                "remove" => {
                    host.schedules.remove(schedule_id()?).await.map_err(ToolError::Failed)?;
                    Ok(json!({ "removed": true }))
                }
                other => Err(ToolError::Failed(format!("unknown action `{other}`; use list, add, pause, resume or remove"))),
            }
        }
        "studio_add_template" => {
            let template = arguments
                .get("template")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::Failed("`template` is required: an id from studio_library".into()))?;
            let template = cli::library_template(template)?;
            let current = cli::resolve(host, project).await?;
            let mut authoring = adk_studio_core::CanonicalAuthoringProject::from_bundle(&current.revision.bundle)
                .map_err(|error| ToolError::Failed(error.to_string()))?;
            let added = crate::library::add_to(template, &mut authoring);
            let mut bundle = current.revision.bundle.clone();
            authoring
                .apply_to(&mut bundle)
                .map_err(|error| ToolError::Failed(error.to_string()))?;
            let saved = host
                .files
                .save_revisioned(
                    WorkspaceScope::local(),
                    current.metadata.id,
                    SaveProjectRevision {
                        expected_revision: arguments
                            .get("expected_revision")
                            .and_then(Value::as_u64)
                            .unwrap_or(current.revision.revision),
                        author_id: AGENT_AUTHOR,
                        bundle,
                    },
                )
                .await?;
            let mut answer = serde_json::to_value(check_report(host, &saved))?;
            answer["added"] = serde_json::to_value(&added)?;
            Ok(answer)
        }
        "studio_edit_project" => {
            let current = cli::resolve(host, project).await?;
            let edits = arguments
                .get("edits")
                .cloned()
                .ok_or_else(|| ToolError::Failed("`edits` is required".into()))?;
            // A model sometimes sends a nested argument as a string of JSON.
            let edits = match edits {
                Value::String(text) => serde_json::from_str(&text).map_err(|error| {
                    ToolError::Failed(format!("`edits` is not a list of edits: {error}"))
                })?,
                other => other,
            };
            let edits: Vec<crate::patch::Edit> = serde_path_to_error::deserialize(edits)
                .map_err(|error| {
                    ToolError::Failed(format!(
                        "`edits` is not a list of edits: at `{}`: {}. Each edit is {{\"op\": \"set\" | \"append\" | \"remove\", \"path\": \"/...\", \"value\": ...}}",
                        error.path(),
                        error.inner()
                    ))
                })?;
            if edits.is_empty() {
                return Err(ToolError::Failed("`edits` is empty: name at least one change".into()));
            }
            let mut document = serde_json::to_value(&current.revision.bundle.project)?;
            crate::patch::apply(&mut document, &edits)
                .map_err(|error| ToolError::Failed(error.to_string()))?;
            let document = parse_document(document).map_err(|error| match error {
                ToolError::Failed(message) => ToolError::Failed(format!(
                    "{message}. Nothing was written; correct the edit and send it again"
                )),
                other => other,
            })?;
            let mut bundle = current.revision.bundle.clone();
            bundle.project = document;
            let saved = host
                .files
                .save_revisioned(
                    WorkspaceScope::local(),
                    current.metadata.id,
                    SaveProjectRevision {
                        expected_revision: arguments
                            .get("expected_revision")
                            .and_then(Value::as_u64)
                            .unwrap_or(current.revision.revision),
                        author_id: AGENT_AUTHOR,
                        bundle,
                    },
                )
                .await?;
            Ok(serde_json::to_value(check_report(host, &saved))?)
        }
        "studio_write_project" => {
            let current = cli::resolve(host, project).await?;
            let expected_revision = arguments
                .get("expected_revision")
                .and_then(Value::as_u64)
                .ok_or_else(|| ToolError::Failed("`expected_revision` is required".into()))?;
            let document = arguments
                .get("document")
                .cloned()
                .ok_or_else(|| ToolError::Failed("`document` is required".into()))?;
            let document = parse_document(document)?;
            let mut bundle = current.revision.bundle.clone();
            bundle.project = document;
            let saved = host
                .files
                .save_revisioned(
                    WorkspaceScope::local(),
                    current.metadata.id,
                    SaveProjectRevision {
                        expected_revision,
                        author_id: AGENT_AUTHOR,
                        bundle,
                    },
                )
                .await?;
            Ok(serde_json::to_value(check_report(host, &saved))?)
        }
        _ => Err(ToolError::Unknown),
    }
}
