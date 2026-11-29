//! `adk-studio`: the local Studio host and its command line.
//!
//! One binary, three ways in, all over the same project files:
//!
//! * `adk-studio` / `adk-studio serve` — the UI and API for a workspace folder
//! * `adk-studio list | check | tools | show` — the same answers on the command line,
//!   as text for people or `--json` for agents and CI
//! * `adk-studio mcp` — the same operations as tools for a coding agent

use adk_studio::cli;
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "adk-studio",
    version,
    about = "Design, check and run ADK-Rust agents. Projects are files; the canvas, this CLI and \
             coding agents all edit the same ones."
)]
struct Cli {
    /// Workspace folder holding the project files. Defaults to the current directory.
    #[arg(long, global = true, value_name = "DIR", env = "ADK_STUDIO_DIR")]
    dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Serve the Studio UI and API for the workspace (the default).
    Serve {
        /// Port to listen on. 0 picks a free one.
        #[arg(long, default_value_t = 8788, env = "ADK_STUDIO_PORT")]
        port: u16,
        /// Address to bind. Loopback unless you say otherwise.
        #[arg(long, default_value = "127.0.0.1", env = "ADK_STUDIO_HOST")]
        host: String,
        /// Open the UI in the default browser once the server is ready.
        #[arg(long)]
        open: bool,
        /// Print one JSON line with the URL when ready, for tools that start Studio.
        #[arg(long)]
        json: bool,
    },
    /// List the projects in the workspace.
    List {
        /// Print JSON for tools and CI, with the same fields the API returns.
        #[arg(long)]
        json: bool,
    },
    /// Check a project and report its findings. Exits 1 if any is an error.
    Check {
        /// Project name, id or folder. Optional when the workspace has one project.
        project: Option<String>,
        /// Print JSON for tools and CI, with the same fields the API returns.
        #[arg(long)]
        json: bool,
    },
    /// Start each of a project's MCP tool servers and list the tools it offers.
    /// Exits 1 if any server cannot be reached.
    Tools {
        /// Project name, id or folder. Optional when the workspace has one project.
        project: Option<String>,
        /// Print JSON for tools and CI, with the same fields the API returns.
        #[arg(long)]
        json: bool,
    },
    /// Run a project's tests with scripted replies (no provider key). Exits 1 if any fails.
    Test {
        /// Project name, id or folder. Optional when the workspace has one project.
        project: Option<String>,
        /// Print JSON for tools and CI, with the same fields the API returns.
        #[arg(long)]
        json: bool,
    },
    /// Replay an earlier run's messages on the project as it is now, old and
    /// new answers side by side. Exits 1 if a replayed turn failed.
    Replay {
        /// The run's id, from the run list or a previous `run --json`.
        run: String,
        /// Use the scripted model: no provider key, no cost.
        #[arg(long)]
        scripted: bool,
        /// Print JSON for tools and CI.
        #[arg(long)]
        json: bool,
    },
    /// Talk to a project's agent: starts a run and holds a conversation with it.
    ///
    /// With no --message this is an interactive chat. The first run of a
    /// project builds it, which can take a minute.
    Run {
        /// Project name, id or folder. Optional when the workspace has one project.
        project: Option<String>,
        /// Entrypoint key or name. Optional when the project has one.
        #[arg(long, short)]
        entrypoint: Option<String>,
        /// Send this message and print the reply instead of opening a chat. Repeat for several turns.
        #[arg(long, short)]
        message: Vec<String>,
        /// Use the scripted model: no provider key, no cost, a canned reply.
        #[arg(long)]
        scripted: bool,
        /// Token ceiling for the run.
        #[arg(long, value_name = "TOKENS")]
        max_tokens: Option<u64>,
        /// With --scripted: a tool call the scripted model makes first, as JSON
        /// `{"name": "...", "arguments": {...}}`. Tries a tool server or an
        /// approval without a provider.
        #[arg(long, value_name = "JSON", requires = "scripted")]
        scripted_tool_call: Option<String>,
        /// When the agent asks to use a tool: `ask` (the default at a terminal),
        /// `all` to allow every call, `none` to deny every call (the default
        /// when nobody can be asked).
        #[arg(long, value_name = "ask|all|none")]
        approve: Option<cli::Approve>,
        /// Continue an earlier conversation, by its run id: a new run that is
        /// told what was said (after a restart, or picked up later).
        #[arg(long = "continue", value_name = "RUN")]
        continues: Option<String>,
        /// Print one JSON object per turn, for tools and CI.
        #[arg(long)]
        json: bool,
    },
    /// Print a project as a readable document.
    Show {
        /// Project name, id or folder. Optional when the workspace has one project.
        project: Option<String>,
    },
    /// Show what changed in a project since a git commit, agent by agent.
    Diff {
        /// Project name, id or folder. Optional when the workspace has one project.
        project: Option<String>,
        /// Revision to compare with: HEAD, HEAD~N, a branch or tag, or a commit id.
        #[arg(long, default_value = "HEAD")]
        base: String,
        /// Print JSON for tools and CI, with the same fields the API returns.
        #[arg(long)]
        json: bool,
    },
    /// Create a new project from a starting point or a library template.
    New {
        /// Name of the project. Its folder is the name as a slug.
        name: String,
        /// Starting point: agent, workflow, team or blank.
        #[arg(long, default_value = "agent", conflicts_with = "template")]
        start: String,
        /// Start from a template in the agent library instead (`adk-studio templates` lists them).
        #[arg(long, value_name = "ID")]
        template: Option<String>,
        /// Print JSON for tools and CI, with the same fields the API returns.
        #[arg(long)]
        json: bool,
    },
    /// Run a project's agent on its own at set times, while a Studio server
    /// (the UI, the VS Code extension or `serve`) runs over the workspace.
    Schedule {
        #[command(subcommand)]
        action: ScheduleAction,
    },
    /// List the models a provider offers at the endpoint Studio reaches it at:
    /// its own, or one set with OPENAI_BASE_URL or ANTHROPIC_BASE_URL.
    Models {
        /// anthropic, gemini or openai; every provider with a key when left out.
        #[arg(long)]
        provider: Option<String>,
        /// Print JSON for tools and CI.
        #[arg(long)]
        json: bool,
    },
    /// List the agent library's templates, find them by words, or show one.
    Templates {
        /// Words to find, or a template's id to show it in full.
        query: Option<String>,
        /// Only this category (for example marketing, support, engineering).
        #[arg(long)]
        category: Option<String>,
        /// Print JSON for tools and CI.
        #[arg(long)]
        json: bool,
    },
    /// Add a library template's agents to a project, with an entrypoint and tests of their own.
    Add {
        /// The template's id (`adk-studio templates` lists them).
        template: String,
        /// Project name, id or folder. Optional when the workspace has one project.
        #[arg(long)]
        project: Option<String>,
        /// Print JSON for tools and CI.
        #[arg(long)]
        json: bool,
    },
    /// Serve the workspace to a coding agent as MCP tools, over stdio by default.
    Mcp {
        /// Serve over streamable HTTP on this loopback port instead, at /mcp.
        /// With ADK_STUDIO_MCP_TOKEN set, requests must carry it as a bearer token.
        #[arg(long, value_name = "PORT")]
        http: Option<u16>,
    },
}

#[derive(Subcommand)]
enum ScheduleAction {
    /// List the workspace's schedules, with when each runs next.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Add a schedule: what to ask a project's agent, and when.
    Add {
        /// Project name, id or folder. Optional when the workspace has one project.
        project: Option<String>,
        /// What the agent is asked each time.
        #[arg(long, short)]
        message: String,
        /// When, as five cron fields: minute hour day-of-month month day-of-week.
        /// `0 9 * * 1-5` is weekdays at 09:00.
        #[arg(long)]
        cron: String,
        /// The time zone the times are in, such as Africa/Nairobi.
        #[arg(long, default_value = "UTC")]
        timezone: String,
        /// Entrypoint key or name. Optional when the project has one.
        #[arg(long, short)]
        entrypoint: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Stop a schedule from running until it is resumed.
    Pause { id: String },
    /// Let a paused schedule run again.
    Resume { id: String },
    /// Delete a schedule.
    Remove { id: String },
    /// Run a schedule now, in this terminal, and print the reply.
    Run { id: String },
}

#[tokio::main]
async fn main() -> ExitCode {
    // Worker modes are how Studio re-enters its own binary to host a target
    // or run a build in isolation; they are not part of the public CLI.
    let args = std::env::args().collect::<Vec<_>>();
    if let Some(result) = internal_worker(&args).await {
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("adk-studio: {error:#}");
                ExitCode::FAILURE
            }
        };
    }

    let cli = Cli::parse();
    let dir = cli.dir.unwrap_or_else(|| PathBuf::from("."));
    let outcome = match cli.command.unwrap_or(Command::Serve {
        port: 8788,
        host: "127.0.0.1".into(),
        open: false,
        json: false,
    }) {
        Command::Serve {
            port,
            host,
            open,
            json,
        } => cli::serve(dir, &host, port, open, json).await,
        Command::List { json } => cli::list(dir, json).await,
        Command::Check { project, json } => cli::check(dir, project.as_deref(), json).await,
        Command::Tools { project, json } => cli::tools(dir, project.as_deref(), json).await,
        Command::Replay { run, scripted, json } => cli::replay(dir, &run, scripted, json).await,
        Command::Run {
            project,
            entrypoint,
            message,
            scripted,
            max_tokens,
            approve,
            scripted_tool_call,
            continues,
            json,
        } => {
            let scripted_tool_call = match scripted_tool_call.as_deref().map(serde_json::from_str) {
                None => None,
                Some(Ok(call)) => Some(call),
                Some(Err(error)) => {
                    eprintln!("adk-studio: --scripted-tool-call is not JSON: {error}");
                    return ExitCode::FAILURE;
                }
            };
            let options = adk_studio::chat::ChatOptions {
                entrypoint,
                scripted,
                max_tokens,
                scripted_tool_call,
            };
            cli::run(dir, project.as_deref(), options, message, approve, continues.as_deref(), json).await
        }
        Command::Test { project, json } => cli::test(dir, project.as_deref(), json).await,
        Command::Show { project } => cli::show(dir, project.as_deref()).await,
        Command::Diff { project, base, json } => {
            cli::diff(dir, project.as_deref(), &base, json).await
        }
        Command::New { name, start, template, json } => {
            cli::new_project(dir, &name, &start, template.as_deref(), json).await
        }
        Command::Schedule { action } => match action {
            ScheduleAction::List { json } => cli::schedule_list(dir, json).await,
            ScheduleAction::Add { project, message, cron, timezone, entrypoint, json } => {
                cli::schedule_add(dir, project.as_deref(), &message, &cron, &timezone, entrypoint.as_deref(), json).await
            }
            ScheduleAction::Pause { id } => cli::schedule_enable(dir, &id, false).await,
            ScheduleAction::Resume { id } => cli::schedule_enable(dir, &id, true).await,
            ScheduleAction::Remove { id } => cli::schedule_remove(dir, &id).await,
            ScheduleAction::Run { id } => cli::schedule_run(dir, &id).await,
        },
        Command::Models { provider, json } => cli::models(provider.as_deref(), json).await,
        Command::Templates { query, category, json } => {
            cli::templates(query.as_deref(), category.as_deref(), json)
        }
        Command::Add { template, project, json } => {
            cli::add_template(dir, &template, project.as_deref(), json).await
        }
        Command::Mcp { http: None } => adk_studio::mcp::serve_stdio(dir)
            .await
            .map(|()| ExitCode::SUCCESS),
        Command::Mcp { http: Some(port) } => adk_studio::mcp::serve_http(dir, port)
            .await
            .map(|()| ExitCode::SUCCESS),
    };
    match outcome {
        Ok(code) => code,
        Err(error) => {
            eprintln!("adk-studio: {error:#}");
            ExitCode::FAILURE
        }
    }
}

async fn internal_worker(args: &[String]) -> Option<anyhow::Result<()>> {
    match args {
        [_, flag, snapshot] if flag == "--target-worker" => {
            Some(adk_studio::target_worker::serve_snapshot(std::path::Path::new(snapshot)).await)
        }
        [_, flag, request, snapshot, result] if flag == "--studio-pipeline-build-worker" => Some(
            adk_studio::pipeline::serve_build_worker(
                std::path::Path::new(request),
                std::path::Path::new(snapshot),
                std::path::Path::new(result),
            )
            .await
            .map_err(Into::into),
        ),
        [_, flag, job_root] if flag == "--studio-build-job" => Some(
            adk_studio::pipeline::serve_build_job(std::path::Path::new(job_root))
                .await
                .map_err(Into::into),
        ),
        _ => None,
    }
}
