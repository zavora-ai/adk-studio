//! Code generation for v3 projects.
//!
//! Emits one `GraphAgent` per workflow, wires the team on top, and includes the
//! project services v2 documented but never emitted.
//!
//! Design §5, §1. Tasks C2–C4.

pub mod action;
pub mod escape;
pub mod managed;
pub mod services;
mod team;
mod workflow;

use crate::schema::*;
use escape::{escape_rust_string, is_valid_identifier};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CodegenError {
    /// A value that must become a Rust identifier is not a valid one. Rejected
    /// rather than sanitised, so project data can never silently become a
    /// different symbol than the author wrote.
    #[error("`{value}` cannot be a Rust identifier ({context})")]
    NotAnIdentifier {
        value: String,
        context: &'static str,
    },
    #[error("workflow `{0}` is referenced but not defined")]
    MissingWorkflow(String),
    #[error("the project has design-time findings that must be resolved first: {0}")]
    Unresolved(String),
}

/// A generated project: the files to write, relative to the project root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generated {
    pub files: Vec<(String, String)>,
}

impl Generated {
    pub fn get(&self, path: &str) -> Option<&str> {
        self.files
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, c)| c.as_str())
    }
}

/// Turn a workflow key into a Rust identifier, rejecting anything that is not
/// already valid.
pub(crate) fn ident(key: &str, context: &'static str) -> Result<String, CodegenError> {
    let candidate = key.replace('-', "_");
    if !is_valid_identifier(&candidate) {
        return Err(CodegenError::NotAnIdentifier {
            value: key.to_string(),
            context,
        });
    }
    Ok(candidate)
}

/// Generate the whole project.
///
/// Refuses when a design-time error is outstanding: a project that will fail on
/// its first tool call should not reach a compiler at all.
pub fn generate(p: &ProjectSchema) -> Result<Generated, CodegenError> {
    let blocking: Vec<String> = crate::check::check(p)
        .into_iter()
        .filter(|f| f.severity == crate::check::Severity::Error)
        .map(|f| f.message)
        .collect();
    if !blocking.is_empty() {
        return Err(CodegenError::Unresolved(blocking.join("; ")));
    }

    // The managed target produces a document, not a Cargo project. Emitting
    // Rust for it would recreate the toolchain dependency it exists to avoid.
    if p.runtime == RuntimeTarget::Managed {
        let doc = managed::emit(p).map_err(|obstacles| {
            CodegenError::Unresolved(
                obstacles
                    .into_iter()
                    .map(|o| format!("{}: {}", o.construct, o.reason))
                    .collect::<Vec<_>>()
                    .join("; "),
            )
        })?;
        return Ok(Generated {
            files: vec![("agent.json".to_string(), doc)],
        });
    }

    let files = vec![
        ("Cargo.toml".to_string(), cargo_toml(p)),
        ("src/main.rs".to_string(), main_rs(p)?),
    ];
    Ok(Generated { files })
}

/// The serving loop.
///
/// The generated binary used to build the whole hierarchy and then drop the
/// `Runner`, so a deploy spawned it, it exited 0, and the supervisor recorded a
/// clean exit while nothing served. It now reads a turn from stdin and streams
/// the reply.
///
/// The four output prefixes are not invented: `adk-studio/src/server/sse.rs`
/// and `handlers.rs` already parse `SESSION:`, `TRACE:`, `CHUNK:`, `THINKING:`
/// and `RESPONSE:` from a child process's stdout, so a project generated here
/// is readable by the plumbing that exists.
fn turn_loop(p: &ProjectSchema) -> String {
    let app = escape::escape_rust_string(&p.name);
    format!(
        r#"    // A session id may be supplied so a conversation can be resumed;
    // otherwise this turn starts a new one.
    let session_id = std::env::args()
        .nth(1)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    println!("SESSION:{{session_id}}");
    session_service
        .create(CreateRequest {{
            app_name: "{app}".into(),
            user_id: "user".into(),
            session_id: Some(session_id.clone()),
            state: HashMap::new(),
        }})
        .await?;

    // One turn per line. An empty line or `quit` ends the process, which is
    // what lets the supervisor treat exit 0 as deliberate rather than a crash.
    let stdin = std::io::stdin();
    let mut input = String::new();
    loop {{
        input.clear();
        if stdin.read_line(&mut input)? == 0 {{
            break;
        }}
        let message = input.trim();
        if message.is_empty() || message == "quit" {{
            break;
        }}

        let mut stream = runner
            .run(
                UserId::new("user")?,
                SessionId::new(session_id.clone())?,
                Content::new("user").with_text(message),
            )
            .await?;
        let mut reply = String::new();
        while let Some(event) = stream.next().await {{
            let event = event?;
            if let Some(content) = event.content() {{
                for part in &content.parts {{
                    match part {{
                        Part::Text {{ text }} => {{
                            reply.push_str(text);
                            println!("CHUNK:{{}}", serde_json::to_string(&reply)?);
                        }}
                        Part::Thinking {{ thinking, .. }} if !thinking.is_empty() => {{
                            println!("THINKING:{{}}", serde_json::to_string(thinking)?);
                        }}
                        _ => {{}}
                    }}
                }}
            }}
            // Every event, so a trace can be reconstructed rather than inferred.
            println!("TRACE:{{}}", serde_json::to_string(&event)?);
        }}
        if !reply.is_empty() {{
            println!("RESPONSE:{{}}", serde_json::to_string(&reply)?);
        }}
    }}
    Ok(())
}}
"#
    )
}

fn cargo_toml(p: &ProjectSchema) -> String {
    let mut deps = vec![
        ("adk-core", "3.0.0"),
        ("adk-agent", "3.0.0"),
        ("adk-model", "3.0.0"),
        ("adk-tool", "3.0.0"),
        ("adk-runner", "3.0.0"),
        ("adk-session", "3.0.0"),
        ("adk-graph", "3.0.0"),
    ];
    // The turn loop serialises every event and stamps a session id, so these
    // are needed by every project rather than only by action nodes.
    deps.push(("serde_json", "1"));
    deps.push(("tokio-stream", "0.1"));
    deps.push(("uuid", "1"));
    if has_action(p) {
        deps.push(("adk-action", "3.0.0"));
    }
    deps.extend(services::dependencies(&p.services));
    let dep_lines: String = deps
        .iter()
        .map(|(n, v)| {
            // adk-graph gates its action module behind a feature, so a project
            // with action nodes must ask for it or the import does not resolve.
            if *n == "adk-model" {
                format!(
                    "adk-model = {{ version = \"{v}\", features = [\"{}\"] }}\n",
                    p.provider.cargo_feature()
                )
            } else if *n == "uuid" {
                format!("uuid = {{ version = \"{v}\", features = [\"v4\"] }}\n")
            } else if *n == "adk-graph" && has_action(p) {
                format!("adk-graph = {{ version = \"{v}\", features = [\"action\"] }}\n")
            } else {
                format!("{n} = \"{v}\"\n")
            }
        })
        .collect();

    format!(
        "[package]\nname = \"{}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [dependencies]\n{dep_lines}tokio = {{ version = \"1\", features = [\"full\"] }}\n\
         anyhow = \"1\"\n",
        slug(&p.name)
    )
}

/// A Cargo package name: lowercase, hyphen-separated, never empty.
fn slug(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        "studio-project".to_string()
    } else {
        s
    }
}

/// Tool imports the project actually needs.
fn has_action(p: &ProjectSchema) -> bool {
    p.workflows
        .values()
        .flat_map(|w| w.nodes.iter())
        .any(|n| matches!(n.kind, NodeKind::Action { .. }))
}

fn has_subgraph(p: &ProjectSchema) -> bool {
    p.workflows
        .values()
        .flat_map(|w| w.nodes.iter())
        .any(|n| matches!(n.kind, NodeKind::Subgraph { .. }))
}

fn tool_imports(p: &ProjectSchema) -> Vec<&'static str> {
    let mut out = Vec::new();
    let keys: Vec<&str> = p
        .workflows
        .values()
        .flat_map(|w| w.nodes.iter())
        .filter_map(|n| match &n.kind {
            NodeKind::Agent { tools, .. } => Some(tools),
            _ => None,
        })
        .flatten()
        .map(|t| t.key.as_str())
        .collect();
    if keys.contains(&"art_load") {
        out.push("use adk_tool::LoadArtifactsTool;");
    }
    if keys.contains(&"t_gsearch") || keys.contains(&"google_search") {
        out.push("use adk_tool::GoogleSearchTool;");
    }
    if p.team.edges.iter().any(|e| e.mode == Reach::Delegate) {
        out.push("use adk_tool::AgentTool;");
    }
    if !p.team.swarms.is_empty() {
        out.push("use adk_agent::ParallelAgent;");
    }
    out
}

fn main_rs(p: &ProjectSchema) -> Result<String, CodegenError> {
    let mut out = String::new();
    out.push_str(&format!(
        "//! Generated by adk-studio-next from `{}`.\n//! Do not edit by hand.\n\n",
        escape::escape_rust_comment(&p.name)
    ));
    out.push_str("use std::sync::Arc;\n");
    out.push_str("use adk_agent::LlmAgentBuilder;\n");
    out.push_str("use adk_core::Agent;\n");
    out.push_str("use adk_session::service::SessionService;\n");
    out.push_str(
        "use adk_graph::{AgentNode, CompiledGraph, GraphAgent, StateGraph, END, START};\n",
    );
    if has_subgraph(p) {
        out.push_str("use adk_graph::subgraph::SubgraphNode;\n");
    }
    if has_action(p) {
        out.push_str("use adk_graph::action::ActionNodeExecutor;\n");
        out.push_str("use adk_action::ActionNodeConfig;\n");
    }
    out.push_str("use adk_graph::StateSchema;\n");
    for line in provider::imports(p.provider) {
        out.push_str(line);
    }
    out.push_str("use adk_runner::Runner;\n");
    // The turn loop needs these whatever the graph holds.
    out.push_str("use adk_core::{Content, Part, SessionId, UserId};\n");
    out.push_str("use adk_session::CreateRequest;\n");
    out.push_str("use std::collections::HashMap;\n");
    out.push_str("use tokio_stream::StreamExt;\n");
    out.push_str("use adk_session::InMemorySessionService;\n");
    // Only import tool types the project actually uses, or the generated
    // crate warns on every build.
    for line in tool_imports(p) {
        out.push_str(line);
        out.push('\n');
    }
    for line in services::imports(&p.services) {
        out.push_str(line);
        out.push('\n');
    }
    out.push('\n');

    // One builder function per reachable workflow, at module scope. Task C3.
    for key in p.reachable_workflows() {
        let wf = p
            .workflows
            .get(key)
            .ok_or_else(|| CodegenError::MissingWorkflow(key.to_string()))?;
        out.push_str(&workflow::emit(key, wf, p)?);
        out.push('\n');
    }

    out.push_str("#[tokio::main]\nasync fn main() -> anyhow::Result<()> {\n");
    out.push_str(&services::construct(&p.services));
    out.push('\n');
    out.push_str(&team::emit(p)?);

    out.push_str(
        "    let session_service: Arc<dyn SessionService> = \
                  Arc::new(InMemorySessionService::new());\n",
    );
    out.push_str("    let runner = Runner::builder()\n");
    out.push_str(&format!(
        "        .app_name(\"{}\")\n",
        escape_rust_string(&p.name)
    ));
    out.push_str("        .agent(root)\n");
    out.push_str("        .session_service(session_service.clone())\n");
    out.push_str(&services::builder_calls(&p.services));
    out.push_str("        .build()?;\n\n");
    out.push_str(&turn_loop(p));
    Ok(out)
}

/// How the generated code reads the provider key and builds a model.
///
/// One place, because the workflow builders and the coordinator both need it
/// and a mismatch between them would compile and then call the wrong service.
pub(crate) mod provider {
    use crate::schema::Provider;

    /// `let api_key = std::env::var("…")?;` — read once per function so each is
    /// self-contained, and named so a missing key says which one.
    pub fn read_key(p: Provider) -> String {
        let vars = p.key_env();
        let mut out = format!("    let api_key = std::env::var(\"{}\")\n", vars[0]);
        for v in &vars[1..] {
            out.push_str(&format!("        .or_else(|_| std::env::var(\"{v}\"))\n"));
        }
        out.push_str(&format!(
            "        .map_err(|_| anyhow::anyhow!(\"set {} to run this agent\"))?;\n",
            vars.join(" or ")
        ));
        out
    }

    /// The `Arc<dyn Llm>` expression for a model on this provider.
    pub fn model_expr(p: Provider, model: &str) -> String {
        match p {
            // Gemini takes the key and model directly.
            Provider::Gemini => format!("Arc::new(GeminiModel::new(&api_key, \"{model}\")?)"),
            // OPENAI_BASE_URL / ANTHROPIC_BASE_URL point the program at an
            // endpoint of the person's own, as the providers' SDKs do; through
            // one, OpenAI is spoken to over Chat Completions only.
            Provider::OpenAi => format!(
                "Arc::new(match std::env::var(\"OPENAI_BASE_URL\").ok().filter(|url| !url.trim().is_empty()) {{ \
                 Some(url) => OpenAIClient::compatible(&api_key, url, \"{model}\")?, \
                 None => OpenAIClient::new(OpenAIConfig::new(&api_key, \"{model}\"))? }})"
            ),
            Provider::Anthropic => format!(
                "Arc::new(AnthropicClient::new(match std::env::var(\"ANTHROPIC_BASE_URL\").ok().filter(|url| !url.trim().is_empty()) {{ \
                 Some(url) => AnthropicConfig::new(&api_key, \"{model}\").with_base_url(url), \
                 None => AnthropicConfig::new(&api_key, \"{model}\") }})?)"
            ),
        }
    }

    /// The `use` lines this provider needs.
    pub fn imports(p: Provider) -> &'static [&'static str] {
        match p {
            Provider::Gemini => &["use adk_model::GeminiModel;\n"],
            Provider::OpenAi => &["use adk_model::{OpenAIClient, OpenAIConfig};\n"],
            // Only the client is re-exported at the crate root; the config is
            // not, and adk-model's own docs import both from the module.
            Provider::Anthropic => {
                &["use adk_model::anthropic::{AnthropicClient, AnthropicConfig};\n"]
            }
        }
    }
}
