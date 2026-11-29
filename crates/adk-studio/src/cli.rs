//! The command line: the same operations the canvas performs, as commands.
//!
//! Every command that reports something takes `--json`, and the JSON carries
//! the same fields and codes the HTTP API and the MCP tools return. Text
//! output is for people; nothing should need to parse it.

use crate::findings::{self, Finding, Severity, Summary};
use crate::local_host::{LocalHost, describe_workspace};
use crate::store::{LoadedProject, RevisionedProjectStore, WorkspaceScope};
use anyhow::{Context, bail};
use serde::Serialize;
use std::path::PathBuf;
use std::process::ExitCode;
use uuid::Uuid;

/// Open the workspace and find the project a command is about.
pub async fn open(dir: PathBuf) -> anyhow::Result<LocalHost> {
    let host = LocalHost::open(&dir)
        .await
        .with_context(|| format!("could not open the workspace at {}", dir.display()))?;
    // Work from the workspace folder, whoever started Studio and from where.
    // Generated agents and their tool servers inherit this, so a relative path
    // in a tool server's command or arguments means the same thing from a
    // terminal, the editor and a coding agent: relative to the workspace.
    std::env::set_current_dir(host.files.root()).with_context(|| {
        format!("could not work from the workspace at {}", host.files.root().display())
    })?;
    Ok(host)
}

/// Resolve a project by id, name or folder; or the only one when unnamed.
pub async fn resolve(host: &LocalHost, selector: Option<&str>) -> anyhow::Result<LoadedProject> {
    let workspace = describe_workspace(&host.files).await;
    let chosen = match selector {
        None => match workspace.projects.as_slice() {
            [only] => only.id,
            [] => bail!(
                "no project in {}. Create one with `adk-studio new <name>`.",
                workspace.root
            ),
            many => bail!(
                "this workspace has {} projects; name one of: {}",
                many.len(),
                many.iter()
                    .map(|project| project.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        },
        Some(selector) => {
            let wanted = selector.trim().trim_end_matches('/');
            let by_id = Uuid::parse_str(wanted).ok();
            workspace
                .projects
                .iter()
                .find(|project| {
                    Some(project.id) == by_id
                        || project.name.eq_ignore_ascii_case(wanted)
                        || project.path.as_deref() == Some(wanted)
                })
                .map(|project| project.id)
                .with_context(|| {
                    format!(
                        "no project called `{selector}` here. Projects: {}",
                        workspace
                            .projects
                            .iter()
                            .map(|project| project.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                })?
        }
    };
    Ok(host
        .files
        .load_revisioned(WorkspaceScope::local(), chosen)
        .await?)
}

fn print_json<T: Serialize>(value: &T) -> anyhow::Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

pub async fn serve(
    dir: PathBuf,
    host_name: &str,
    port: u16,
    open_browser: bool,
    json: bool,
) -> anyhow::Result<ExitCode> {
    let host = open(dir).await?;
    let listener = tokio::net::TcpListener::bind((host_name, port))
        .await
        .with_context(|| format!("could not listen on {host_name}:{port}"))?;
    let address = listener.local_addr()?;
    let shown_host = if address.ip().is_loopback() {
        "localhost".to_string()
    } else {
        address.ip().to_string()
    };
    let url = format!("http://{shown_host}:{}/", address.port());
    let workspace = describe_workspace(&host.files).await;
    if json {
        // One line, so a tool that started this process can read it and go.
        println!(
            "{}",
            serde_json::json!({
                "ready": true,
                "url": url,
                "port": address.port(),
                "root": workspace.root,
                "version": workspace.version,
                "projects": workspace.projects.len(),
            })
        );
    } else {
        println!("ADK Studio {}", workspace.version);
        println!("  open       {url}");
        println!("  workspace  {}", workspace.root);
        println!(
            "  projects   {}",
            match workspace.projects.len() {
                0 => "none yet".to_string(),
                1 => format!("1 ({})", workspace.projects[0].name),
                count => format!("{count}"),
            }
        );
        for problem in &workspace.problems {
            println!("  refused    {}: {}", problem.path, problem.message);
        }
        println!("  stop       Ctrl+C");
    }
    if open_browser {
        open_in_browser(&url);
    }
    // A long-lived server runs the workspace's schedules; one-shot commands do not.
    let scheduler = crate::schedules::spawn(host.clone(), host.schedules.clone());
    let schedules = host.schedules.clone();
    let stopping = schedules.clone();
    axum::serve(listener, host.router())
        .with_graceful_shutdown(async move {
            // Ctrl+C at a terminal; SIGTERM from an editor extension or a
            // service manager.
            #[cfg(unix)]
            {
                let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .expect("listen for SIGTERM");
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = terminate.recv() => {}
                }
            }
            #[cfg(not(unix))]
            let _ = tokio::signal::ctrl_c().await;
            scheduler.abort();
            // An open page keeps an event stream open, which graceful
            // shutdown would wait on for ever: give requests a moment, then go.
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                crate::schedules::release(&stopping).await;
                std::process::exit(0);
            });
        })
        .await?;
    crate::schedules::release(&schedules).await;
    Ok(ExitCode::SUCCESS)
}

fn open_in_browser(url: &str) {
    let mut command = if cfg!(target_os = "macos") {
        let mut command = std::process::Command::new("open");
        command.arg(url);
        command
    } else if cfg!(target_os = "windows") {
        let mut command = std::process::Command::new("cmd");
        command.args(["/C", "start", "", url]);
        command
    } else {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(url);
        command
    };
    // Not being able to open a browser is not a reason to fail to serve.
    let _ = command.spawn();
}

pub async fn list(dir: PathBuf, json: bool) -> anyhow::Result<ExitCode> {
    let host = open(dir).await?;
    let workspace = describe_workspace(&host.files).await;
    if json {
        print_json(&workspace)?;
        return Ok(ExitCode::SUCCESS);
    }
    if workspace.projects.is_empty() {
        println!("No projects in {}.", workspace.root);
        println!("Create one with `adk-studio new <name>`.");
    }
    let width = workspace
        .projects
        .iter()
        .map(|project| project.name.len())
        .max()
        .unwrap_or(0);
    for project in &workspace.projects {
        println!(
            "{:width$}  r{:<3} {}",
            project.name,
            project.revision,
            project.path.as_deref().unwrap_or("-"),
        );
    }
    for problem in &workspace.problems {
        eprintln!("refused {}: {}", problem.path, problem.message);
    }
    Ok(ExitCode::SUCCESS)
}

/// What `check --json` prints, and what the MCP check tool returns.
#[derive(Debug, Serialize)]
pub struct CheckReport {
    pub project: ProjectRef,
    pub summary: Summary,
    pub findings: Vec<Finding>,
}

#[derive(Debug, Serialize)]
pub struct ProjectRef {
    pub id: Uuid,
    pub name: String,
    pub revision: u64,
    pub path: Option<String>,
}

impl ProjectRef {
    pub fn of(host: &LocalHost, loaded: &LoadedProject) -> Self {
        Self {
            id: loaded.metadata.id,
            name: loaded.metadata.name.clone(),
            revision: loaded.metadata.current_revision,
            path: host.files.project_path(loaded.metadata.id),
        }
    }
}

pub fn check_report(host: &LocalHost, loaded: &LoadedProject) -> CheckReport {
    let findings = findings::check_bundle(&loaded.revision.bundle);
    CheckReport {
        project: ProjectRef::of(host, loaded),
        summary: Summary::of(&findings),
        findings,
    }
}

pub async fn check(dir: PathBuf, project: Option<&str>, json: bool) -> anyhow::Result<ExitCode> {
    let host = open(dir).await?;
    let loaded = resolve(&host, project).await?;
    let report = check_report(&host, &loaded);
    let failed = report.summary.errors > 0;
    if json {
        print_json(&report)?;
    } else {
        let file = report
            .project
            .path
            .as_deref()
            .map(|path| format!("{path}/{}", crate::workspace_store::PROJECT_FILE))
            .unwrap_or_else(|| crate::workspace_store::PROJECT_FILE.to_string());
        for finding in &report.findings {
            let level = match finding.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            };
            println!("{level}[{}]: {}", finding.code, finding.message);
            println!("  --> {file} at {}", finding.path);
        }
        match (report.summary.errors, report.summary.warnings) {
            (0, 0) => println!("{}: no findings", report.project.name),
            (errors, warnings) => println!(
                "{}: {errors} error(s), {warnings} warning(s)",
                report.project.name
            ),
        }
    }
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// `adk-studio diff`: what changed in a project since a git revision.
pub async fn diff(
    dir: PathBuf,
    project: Option<&str>,
    base: &str,
    json: bool,
) -> anyhow::Result<ExitCode> {
    use crate::compare::{ChangeKind, compare_project};
    let host = open(dir).await?;
    let loaded = resolve(&host, project).await?;
    let comparison = compare_project(&host, &loaded, base)
        .await
        .map_err(|error| anyhow::anyhow!(error))?;
    if json {
        let mut value = serde_json::to_value(&comparison)?;
        // The base document is for the canvas; on a terminal it is noise.
        if let Some(object) = value.as_object_mut() {
            object.remove("base_document");
        }
        print_json(&value)?;
        return Ok(ExitCode::SUCCESS);
    }
    println!("{}: {}", comparison.project.name, comparison.summary);
    for change in &comparison.changes {
        let mark = match change.change {
            ChangeKind::Added => "+",
            ChangeKind::Removed => "-",
            ChangeKind::Changed => "~",
        };
        println!("  {mark} {}", change.summary);
        // Field lists longer than the summary line shows (test cases, many fields).
        if change.component == "test_suite" && change.change == ChangeKind::Changed {
            for field in &change.fields {
                println!("      {field}");
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

pub async fn show(dir: PathBuf, project: Option<&str>) -> anyhow::Result<ExitCode> {
    let host = open(dir).await?;
    let loaded = resolve(&host, project).await?;
    print!("{}", crate::describe::render(&loaded));
    Ok(ExitCode::SUCCESS)
}

/// Starting points `new` accepts, matching the New project screen.
/// `adk-studio test`: run the project's tests the way the canvas does.
/// What `adk-studio run` does when the agent asks to use a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approve {
    /// Ask the person at the terminal each time.
    Ask,
    /// Allow every call without asking.
    All,
    /// Deny every call.
    None,
}

impl std::str::FromStr for Approve {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "ask" => Ok(Self::Ask),
            "all" => Ok(Self::All),
            "none" => Ok(Self::None),
            other => Err(format!("unknown choice `{other}`; use ask, all or none")),
        }
    }
}

/// Read an answer to "may the agent use this tool?". Anything that is not a
/// yes is a no; other text is the reason the model is told.
pub fn parse_approval(answer: &str) -> (bool, Option<String>) {
    let answer = answer.trim();
    match answer.to_ascii_lowercase().as_str() {
        "y" | "yes" => (true, None),
        "" | "n" | "no" => (false, None),
        _ => {
            // "n, wrong folder" and "no because ..." are a no with a reason;
            // the "no" itself is not part of what the agent should be told.
            let reason = ["no", "n"]
                .iter()
                .find_map(|word| {
                    let rest = answer.get(word.len()..)?;
                    let starts = answer[..word.len()].eq_ignore_ascii_case(word);
                    let separated = rest.starts_with(|c: char| c.is_whitespace() || matches!(c, ',' | ':' | ';' | '-' | '.'));
                    (starts && separated).then_some(rest)
                })
                .unwrap_or(answer)
                .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ':' | ';' | '-' | '.'));
            (false, (!reason.is_empty()).then(|| reason.to_owned()))
        }
    }
}

fn ask_about(tool: &str, arguments: &str) -> (bool, Option<String>) {
    use std::io::{BufRead, Write};
    eprint!("  Allow {tool} {arguments}? [y/N, or say why not] ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    match std::io::stdin().lock().read_line(&mut line) {
        Ok(read) if read > 0 => parse_approval(&line),
        // No answer is not consent.
        _ => (false, None),
    }
}

/// `adk-studio replay`: an earlier conversation on the project as it is now.
pub async fn replay(dir: PathBuf, run: &str, scripted: bool, json: bool) -> anyhow::Result<ExitCode> {
    let host = open(dir).await?;
    let run_id = Uuid::parse_str(run.trim()).map_err(|_| anyhow::anyhow!("`{run}` is not a run id"))?;
    if !json {
        eprintln!("Replaying run {run_id} on the project as it is now. The first run builds it.");
    }
    let report = crate::replay::replay(&host, run_id, scripted)
        .await
        .map_err(|error| anyhow::anyhow!(error))?;
    if json {
        print_json(&report)?;
    } else {
        for (index, turn) in report.turns.iter().enumerate() {
            println!("{}. you: {}", index + 1, turn.message);
            println!("   then: {}", turn.before.trim());
            match &turn.failure {
                Some(failure) => println!("   now:  (failed) {failure}"),
                None => println!("   now:  {}{}", turn.after.trim(), if turn.changed() { "" } else { "   (same)" }),
            }
            for tool in &turn.declined {
                println!("   (declined {tool}: tools that need approval are not run in a replay)");
            }
        }
        println!(
            "{}: {}",
            if report.project_changed {
                "The project changed since that run"
            } else {
                "The project is the same as in that run"
            },
            report.summary()
        );
    }
    Ok(if report.turns.iter().any(|turn| turn.failure.is_some()) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// `adk-studio run`: a conversation with a project's agent.
#[allow(clippy::too_many_arguments)]
pub async fn run(
    dir: PathBuf,
    project: Option<&str>,
    options: crate::chat::ChatOptions,
    messages: Vec<String>,
    approve: Option<Approve>,
    continues: Option<&str>,
    json: bool,
) -> anyhow::Result<ExitCode> {
    use crate::chat::{Chat, TurnEvent, TurnReport, brief};
    use std::io::{BufRead, IsTerminal, Write};

    let host = open(dir).await?;
    // Picking up an earlier conversation: a new run that is told what was said.
    let continued = match continues {
        Some(run) => {
            let run_id = Uuid::parse_str(run.trim()).with_context(|| format!("`{run}` is not a run id"))?;
            if !json {
                eprintln!("Continuing conversation {run_id}. The first run builds the project, which can take a minute.");
            }
            let (chat, loaded, remembered) = Chat::continue_from(&host, run_id, options.scripted)
                .await
                .map_err(anyhow::Error::msg)?;
            if !json {
                eprintln!("The agent remembers {remembered} earlier exchange{}.", if remembered == 1 { "" } else { "s" });
            }
            Some((chat, loaded))
        }
        None => None,
    };
    let loaded = match &continued {
        Some((_, loaded)) => loaded.clone(),
        None => resolve(&host, project).await?,
    };
    let interactive = messages.is_empty() && std::io::stdin().is_terminal();
    // Who answers when the agent asks to use a tool. Only a person at a
    // terminal can be asked; anything else needs the answer up front, and
    // the answer nobody gave is no.
    let approve = match approve {
        Some(approve) => approve,
        None if std::io::stdin().is_terminal() && !json => Approve::Ask,
        None => Approve::None,
    };
    let mut chat = match continued {
        Some((chat, _)) => chat,
        None => {
            if !json {
                eprintln!(
                    "Starting {}{}. The first run builds the project, which can take a minute.",
                    loaded.metadata.name,
                    if options.scripted { " with the scripted model" } else { "" }
                );
            }
            Chat::start(&host, &loaded, &options)
                .await
                .map_err(|error| anyhow::anyhow!(error))?
        }
    };
    if interactive {
        eprintln!(
            "Talking to {} ({}). Enter sends; an empty line or Ctrl-D ends.",
            loaded.metadata.name, chat.entrypoint
        );
    }

    // Messages come from --message, else from stdin: typed, or piped one per line.
    let from_arguments = !messages.is_empty();
    let mut queued = messages.into_iter();
    let mut next_message = || -> Option<String> {
        if from_arguments {
            // Messages on the command line are the whole conversation: never
            // go on to wait for input nobody is going to type.
            return queued.next();
        }
        if interactive {
            eprint!("\nyou> ");
            let _ = std::io::stderr().flush();
        }
        let mut line = String::new();
        match std::io::stdin().lock().read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line.trim().to_owned()).filter(|line| !line.is_empty()),
        }
    };

    let mut failed = false;
    while let Some(message) = next_message() {
        let wrote_text = std::cell::Cell::new(false);
        let show = |event: &TurnEvent| {
            if json {
                return;
            }
            let end_line = || {
                if wrote_text.replace(false) {
                    println!();
                }
            };
            match event {
                TurnEvent::Text { text } => {
                    print!("{text}");
                    let _ = std::io::stdout().flush();
                    wrote_text.set(true);
                }
                TurnEvent::ToolCall { name, arguments } => {
                    end_line();
                    eprintln!("  -> {name} {}", brief(arguments, 100));
                }
                TurnEvent::ToolResult { name, result } => {
                    eprintln!("  <- {name} {}", brief(result, 100));
                }
                TurnEvent::Decided { allowed, reason, .. } => {
                    let why = reason.as_deref().map(|reason| format!(": {reason}")).unwrap_or_default();
                    eprintln!("  {}{why}", if *allowed { "allowed" } else { "denied" });
                }
                TurnEvent::Drawn { text, .. } => {
                    end_line();
                    for line in text.lines() {
                        eprintln!("  | {line}");
                    }
                    if text.contains("> asks to run") {
                        eprintln!("  (send it with: /form field=value ...)");
                    }
                }
                TurnEvent::Routed { to } => {
                    end_line();
                    eprintln!("  -> routed to {to}");
                }
                TurnEvent::Held { .. } | TurnEvent::Failure { .. } => {}
            }
        };
        // `/form amount=40 copy=yes` sends the newest form the agent drew.
        let mut turn: Result<TurnReport, String> = match message.strip_prefix("/form") {
            Some(values) => match (crate::drawn::parse_values(values), chat.latest_form().await) {
                (Err(error), _) => Err(error),
                (Ok(_), None) => Err("the agent has not drawn a form to send".into()),
                (Ok(values), Some(form)) => {
                    let send = crate::drawn::FormSend {
                        surface_id: form.surface_id,
                        version: Some(form.version),
                        action_id: None,
                        values,
                    };
                    chat.send_form(&send, show).await
                }
            },
            None => chat.send(&message, show).await,
        };
        // The agent may pause on a tool call, more than once in a turn.
        while let Ok(report) = &turn {
            let Some(held) = report.held.clone() else {
                break;
            };
            if wrote_text.replace(false) {
                println!();
            }
            let (allow, reason) = match approve {
                Approve::All => (true, None),
                Approve::None => (
                    false,
                    Some("Not allowed: this run was started without permission to use tools unattended.".to_owned()),
                ),
                Approve::Ask => ask_about(&held.name, &brief(&held.arguments, 160)),
            };
            if json {
                println!("{}", serde_json::to_string(&serde_json::json!({ "held": held, "allow": allow, "reason": reason }))?);
            } else if !matches!(approve, Approve::Ask) {
                eprintln!(
                    "  {} wants to use {} {}",
                    loaded.metadata.name,
                    held.name,
                    brief(&held.arguments, 100)
                );
                if matches!(approve, Approve::None) {
                    eprintln!("  (pass --approve all to allow tool calls in a run nobody is watching)");
                }
            }
            turn = chat.decide(&held.call_id, allow, reason.as_deref(), show).await;
        }
        match turn {
            Ok(report) => {
                if json {
                    println!("{}", serde_json::to_string(&report)?);
                } else {
                    if wrote_text.replace(false) {
                        println!();
                    }
                    if let Some(failure) = &report.failure {
                        eprintln!("The turn failed: {failure}");
                    }
                    let ceiling = report
                        .max_tokens
                        .map(|ceiling| format!(" of {ceiling}"))
                        .unwrap_or_default();
                    eprintln!("  [{} tokens{ceiling}]", report.tokens_used);
                }
                if report.failure.is_some() {
                    failed = true;
                }
                if !report.open() {
                    if interactive {
                        eprintln!("The run ended ({}).", report.status);
                    }
                    break;
                }
            }
            // A form that does not fit is the person's to correct, not the end
            // of the conversation: nothing was sent.
            Err(error) if interactive && message.starts_with("/form") => {
                eprintln!("  The form was not sent: {error}");
            }
            Err(error) => {
                eprintln!("adk-studio: {error}");
                failed = true;
                break;
            }
        }
    }
    chat.stop().await;
    Ok(if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

pub async fn test(dir: PathBuf, project: Option<&str>, json: bool) -> anyhow::Result<ExitCode> {
    use crate::test_run::{Outcome, run_tests, summary_line};
    let host = open(dir).await?;
    let loaded = resolve(&host, project).await?;
    let report = run_tests(&host, &loaded).await;
    if json {
        print_json(&report)?;
    } else {
        for suite in &report.suites {
            println!("{} ({})", suite.name, suite.entrypoint);
            if let Some(error) = &suite.error {
                println!("  could not run: {error}");
            }
            for case in &suite.cases {
                let mark = match case.outcome {
                    Outcome::Passed => "pass",
                    Outcome::Failed if case.regressed => "FAIL (regression)",
                    Outcome::Failed => "FAIL",
                    Outcome::NotRun => "not run",
                };
                println!("  {mark}  {}", case.name);
                for reason in &case.reasons {
                    println!("        {reason}");
                }
            }
        }
        if report.suites.is_empty() {
            println!(
                "{}: no tests. Add a suite under `evaluation_suites` in the project file, or ask the builder for one.",
                report.project.name
            );
        } else {
            println!("{}: {}", report.project.name, summary_line(report.totals));
        }
    }
    Ok(if report.failed() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

pub fn starter_bundle(
    name: &str,
    start: &str,
) -> anyhow::Result<adk_studio_core::StudioProjectBundle> {
    use crate::canonical_templates::{StarterKind, starter_bundle};
    let id = Uuid::now_v7();
    let kind = match start {
        "blank" => {
            return Ok(adk_studio_core::CanonicalAuthoringProject::blank(id, name));
        }
        "agent" => StarterKind::Agent,
        // Not offered as a start: an example of the shape, for the builder
        // and for coding agents that need to see an agent with a tool server.
        "tools" => return tools_example(id, name),
        // Also not offered as a start: a graph workflow with a router, for
        // the builder and coding agents adding the first workflow.
        "graph" => return graph_example(id, name),
        // And a supervisor team: a lead that delegates to two specialists.
        "supervisor" => return supervisor_example(id, name),
        "workflow" => StarterKind::Workflow,
        "team" => StarterKind::BlankTeam,
        other => bail!("unknown start `{other}`; use agent, workflow, team or blank"),
    };
    Ok(starter_bundle(id, name, kind, None)?)
}

/// Test every MCP tool server of a project and print what each offers.
pub async fn tools(dir: PathBuf, project: Option<&str>, json: bool) -> anyhow::Result<ExitCode> {
    let host = open(dir).await?;
    let loaded = resolve(&host, project).await?;
    let mut answers = Vec::new();
    for toolset in loaded.revision.bundle.project.toolsets.values() {
        if crate::mcp_probe::ProbeRequest::for_toolset(&toolset.spec).is_none() {
            continue;
        }
        let arguments = serde_json::json!({
            "project": loaded.metadata.id.to_string(),
            "toolset": toolset.id.to_string(),
        });
        let answer = crate::mcp::call_tool(&host, "studio_test_tool_server", &arguments)
            .await
            .map_err(|message| anyhow::anyhow!(message))?;
        answers.push(answer);
    }
    let failed = answers.iter().any(|answer| answer["ok"] == false);
    if json {
        print_json(&serde_json::json!({
            "project": ProjectRef::of(&host, &loaded),
            "tool_servers": answers,
        }))?;
    } else if answers.is_empty() {
        println!("{}: no tool servers", loaded.metadata.name);
    } else {
        for answer in &answers {
            let name = answer["toolset"]["name"].as_str().unwrap_or_default();
            if answer["ok"] == false {
                println!(
                    "error[{}]: {name}: {}",
                    answer["code"].as_str().unwrap_or_default(),
                    answer["error"].as_str().unwrap_or_default()
                );
                continue;
            }
            let tools = answer["tools"].as_array().cloned().unwrap_or_default();
            println!(
                "{name}: {} tool(s){}",
                tools.len(),
                answer["server"]
                    .as_str()
                    .map(|server| format!(" from {server}"))
                    .unwrap_or_default()
            );
            for tool in tools {
                let description = tool["description"].as_str().unwrap_or_default();
                // One line each: the first sentence is what tells tools apart.
                let first_line = description.lines().next().unwrap_or_default();
                let first_line = first_line
                    .split_once(". ")
                    .map_or(first_line, |(sentence, _)| sentence);
                println!(
                    "  {:<28} {}",
                    tool["name"].as_str().unwrap_or_default(),
                    first_line
                );
            }
            for slot in answer["missing_credentials"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let slot = slot.as_str().unwrap_or_default();
                println!(
                    "  note: the credential `{slot}` has no value here; set {}",
                    crate::mcp_probe::credential_variable(slot)
                );
            }
        }
    }
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// The one-agent starter with an MCP tool server attached.
fn tools_example(id: Uuid, name: &str) -> anyhow::Result<adk_studio_core::StudioProjectBundle> {
    use crate::canonical_templates::{StarterKind, starter_bundle};
    let mut bundle = starter_bundle(id, name, StarterKind::Agent, None)?;
    let mut authoring = adk_studio_core::CanonicalAuthoringProject::from_bundle(&bundle)?;
    let toolset_id = Uuid::now_v7();
    authoring.toolsets.push(adk_studio_core::AuthoringToolset {
        id: toolset_id,
        key: "files".into(),
        name: "Files".into(),
        command: "npx".into(),
        arguments: vec![
            "-y".into(),
            "@modelcontextprotocol/server-filesystem".into(),
            ".".into(),
        ],
        credentials: vec![],
        url: None,
        headers: vec![],
        builtin: None,
    });
    for agent in &mut authoring.agents {
        if agent.model.is_some() && agent.routes.is_empty() {
            agent.toolsets.push(toolset_id);
        }
    }
    authoring.apply_to(&mut bundle)?;
    Ok(bundle)
}

/// A supervisor team: a lead that delegates billing and support questions to
/// two specialists, behind the starter's entrypoint.
fn supervisor_example(
    id: Uuid,
    name: &str,
) -> anyhow::Result<adk_studio_core::StudioProjectBundle> {
    use crate::canonical_templates::{StarterKind, starter_bundle};
    use adk_studio_core::{
        AuthoringTeam, AuthoringTeamInteraction, AuthoringTeamMember, AuthoringTeamMode,
        AuthoringTeamRelationship,
    };
    let mut bundle = starter_bundle(id, name, StarterKind::Agent, None)?;
    let mut authoring = adk_studio_core::CanonicalAuthoringProject::from_bundle(&bundle)?;
    let template = authoring.agents[0].clone();
    let agent = |name: &str, description: &str, instruction: &str, (x, y): (f64, f64)| {
        let mut agent = template.clone();
        agent.id = Uuid::now_v7();
        agent.name = name.into();
        agent.description = description.into();
        agent.instruction = Some(instruction.into());
        agent.x = x;
        agent.y = y;
        agent
    };
    let lead = agent(
        "Lead",
        "Takes every request first.",
        "You run a support desk. For money, charges or invoices, call the billing tool with the \
         request; for anything else, call the support tool. Then tell the person, briefly, what \
         they said.",
        (420.0, 200.0),
    );
    let billing = agent(
        "Billing",
        "Answers questions about charges, refunds and invoices.",
        "Answer the billing question you are given. Be brief.",
        (760.0, 120.0),
    );
    let support = agent(
        "Support",
        "Answers questions about using the product.",
        "Answer the support question you are given. Be brief.",
        (760.0, 300.0),
    );
    let member = |agent: &adk_studio_core::AuthoringAgent, role: &str| AuthoringTeamMember {
        id: Uuid::now_v7(),
        name: agent.name.clone(),
        agent_id: agent.id,
        role: role.into(),
    };
    let members = vec![
        member(&lead, "coordinator"),
        member(&billing, "billing specialist"),
        member(&support, "support specialist"),
    ];
    let delegate = |to: &AuthoringTeamMember| AuthoringTeamRelationship {
        from: members[0].id,
        to: to.id,
        interaction: AuthoringTeamInteraction::Delegate,
    };
    let team = AuthoringTeam {
        id: Uuid::now_v7(),
        name: "Support desk".into(),
        description: "A lead that passes each question to the specialist for it.".into(),
        coordinator: members[0].id,
        mode: AuthoringTeamMode::Delegate,
        relationships: vec![delegate(&members[1]), delegate(&members[2])],
        members,
        x: 160.0,
        y: 200.0,
    };
    authoring.agents = vec![lead, billing, support];
    for entrypoint in &mut authoring.entrypoints {
        entrypoint.agent_id = None;
        entrypoint.workflow_id = None;
        entrypoint.team_id = Some(team.id);
    }
    authoring.teams = vec![team];
    authoring.apply_to(&mut bundle)?;
    Ok(bundle)
}

/// A routed graph workflow: triage, a router on what triage said, and a desk
/// for each answer, behind the starter's entrypoint.
fn graph_example(id: Uuid, name: &str) -> anyhow::Result<adk_studio_core::StudioProjectBundle> {
    use crate::canonical_templates::{StarterKind, starter_bundle};
    use adk_studio_core::{
        AuthoringWorkflow, AuthoringWorkflowEdge, AuthoringWorkflowNode, AuthoringWorkflowNodeKind,
        AuthoringWorkflowRoute, AuthoringWorkflowRouter,
    };
    let mut bundle = starter_bundle(id, name, StarterKind::Agent, None)?;
    let mut authoring = adk_studio_core::CanonicalAuthoringProject::from_bundle(&bundle)?;
    let template = authoring.agents[0].clone();
    let agent = |name: &str, instruction: &str, (x, y): (f64, f64)| {
        let mut agent = template.clone();
        agent.id = Uuid::now_v7();
        agent.name = name.into();
        agent.description = String::new();
        agent.instruction = Some(instruction.into());
        agent.x = x;
        agent.y = y;
        agent
    };
    let triage = agent(
        "Triage",
        "Classify the request. Reply with exactly one lowercase word and nothing else: \
         billing if it is about money, charges or invoices, otherwise support.",
        (380.0, 200.0),
    );
    let billing = agent(
        "Billing",
        "Help with the billing question in the conversation. Be brief.",
        (900.0, 120.0),
    );
    let support = agent(
        "Support",
        "Help with the support question in the conversation. Be brief.",
        (900.0, 300.0),
    );
    let step = |key: &str, kind, agent: Option<&adk_studio_core::AuthoringAgent>, (x, y)| {
        AuthoringWorkflowNode {
            id: Uuid::now_v7(),
            key: key.into(),
            name: agent.map_or_else(|| "Route".into(), |agent| agent.name.clone()),
            kind,
            agent_id: agent.map(|agent| agent.id),
            values: Default::default(),
            fan_in: None,
            x,
            y,
        }
    };
    let first = step("triage", AuthoringWorkflowNodeKind::Agent, Some(&triage), (triage.x, triage.y));
    let route = step("route", AuthoringWorkflowNodeKind::Passthrough, None, (660.0, 200.0));
    let to_billing = step("billing", AuthoringWorkflowNodeKind::Agent, Some(&billing), (billing.x, billing.y));
    let to_support = step("support", AuthoringWorkflowNodeKind::Agent, Some(&support), (support.x, support.y));
    let workflow = AuthoringWorkflow {
        id: Uuid::now_v7(),
        name: "Support triage".into(),
        description: "Send each request to the desk that handles it.".into(),
        edges: vec![
            AuthoringWorkflowEdge::Entry { targets: vec![first.id] },
            AuthoringWorkflowEdge::Direct { source: first.id, target: Some(route.id) },
            AuthoringWorkflowEdge::Conditional {
                source: route.id,
                router: AuthoringWorkflowRouter::StateField { field: "triage".into() },
                routes: vec![
                    AuthoringWorkflowRoute { label: "billing".into(), target: Some(to_billing.id) },
                    AuthoringWorkflowRoute { label: "default".into(), target: Some(to_support.id) },
                ],
            },
            AuthoringWorkflowEdge::Direct { source: to_billing.id, target: None },
            AuthoringWorkflowEdge::Direct { source: to_support.id, target: None },
        ],
        nodes: vec![first, route, to_billing, to_support],
        channels: vec!["triage".into()],
    };
    authoring.agents = vec![triage, billing, support];
    for entrypoint in &mut authoring.entrypoints {
        entrypoint.agent_id = None;
        entrypoint.workflow_id = Some(workflow.id);
    }
    authoring.workflows = vec![workflow];
    authoring.apply_to(&mut bundle)?;
    Ok(bundle)
}

pub async fn new_project(
    dir: PathBuf,
    name: &str,
    start: &str,
    template: Option<&str>,
    json: bool,
) -> anyhow::Result<ExitCode> {
    let name = name.trim();
    if name.is_empty() {
        bail!("a project needs a name");
    }
    let bundle = match template {
        Some(id) => crate::library::build(library_template(id)?, Uuid::now_v7(), name)?,
        None => starter_bundle(name, start)?,
    };
    let host = open(dir).await?;
    let loaded = host
        .files
        .create_revisioned(WorkspaceScope::local(), Uuid::nil(), &bundle)
        .await?;
    let reference = ProjectRef::of(&host, &loaded);
    if json {
        print_json(&reference)?;
    } else {
        println!(
            "Created {} in {}/",
            reference.name,
            reference.path.as_deref().unwrap_or(".")
        );
        println!("Open it with `adk-studio serve --open`.");
    }
    Ok(ExitCode::SUCCESS)
}

/// A library template by id, or an error that suggests the nearest ids.
pub(crate) fn library_template(id: &str) -> anyhow::Result<&'static crate::library::LibraryTemplate> {
    let library = crate::library::templates()?;
    if let Some(template) = library.iter().find(|template| template.id == id) {
        return Ok(template);
    }
    let words: Vec<String> = id.split(['-', '_', ' ']).filter(|word| word.len() > 2).map(str::to_lowercase).collect();
    let near: Vec<&str> = library
        .iter()
        .filter(|template| words.iter().any(|word| template.id.contains(word.as_str())))
        .map(|template| template.id.as_str())
        .take(5)
        .collect();
    if near.is_empty() {
        bail!("there is no library template `{id}`; `adk-studio templates` lists them");
    }
    bail!("there is no library template `{id}`. Did you mean: {}?", near.join(", "))
}

fn tool_words(tools: &std::collections::BTreeSet<crate::library::Tool>) -> String {
    tools
        .iter()
        .map(|tool| match tool {
            crate::library::Tool::WebSearch => "searches the web",
            crate::library::Tool::Draw => "draws cards",
            crate::library::Tool::Charts => "draws charts and metrics",
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// List the agent library, find templates by words, or show one template.
/// `adk-studio models`: the models each provider offers at its endpoint.
pub async fn models(provider: Option<&str>, json: bool) -> anyhow::Result<ExitCode> {
    let asked: Vec<&str> = match provider {
        Some(provider) => vec![provider],
        None => crate::endpoints::PROVIDERS
            .iter()
            .copied()
            .filter(|provider| crate::endpoints::key(provider).is_some())
            .collect(),
    };
    if asked.is_empty() {
        anyhow::bail!(
            "no provider key is set: set ANTHROPIC_API_KEY, GEMINI_API_KEY or OPENAI_API_KEY"
        );
    }
    let mut results = Vec::new();
    for provider in asked {
        results.push((provider, crate::endpoints::list_models(provider, true).await));
    }
    let failed = results.iter().any(|(_, result)| result.is_err());
    if json {
        let answer: Vec<serde_json::Value> = results
            .iter()
            .map(|(provider, result)| match result {
                Ok(list) => serde_json::to_value(list).expect("a model list serializes"),
                Err(error) => serde_json::json!({
                    "provider": provider,
                    "endpoint": crate::endpoints::endpoint(provider).ok(),
                    "error": error.to_string(),
                }),
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&answer)?);
    } else {
        for (index, (provider, result)) in results.iter().enumerate() {
            if index > 0 {
                println!();
            }
            match result {
                Ok(list) => {
                    let through = match &list.endpoint.variable {
                        Some(variable) => format!(" (from {variable})"),
                        None => String::new(),
                    };
                    println!("{provider} at {}{through}: {} models", list.endpoint.url, list.models.len());
                    for model in &list.models {
                        match &model.name {
                            Some(name) if name != &model.id => println!("  {}  {name}", model.id),
                            _ => println!("  {}", model.id),
                        }
                    }
                    if list.hidden > 0 {
                        println!(
                            "  ({} more that cannot hold a conversation: embeddings, speech, images)",
                            list.hidden
                        );
                    }
                }
                Err(error) => println!("{provider}: {error}"),
            }
        }
    }
    Ok(if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

pub fn templates(query: Option<&str>, category: Option<&str>, json: bool) -> anyhow::Result<ExitCode> {
    use crate::library::{CATEGORIES, FlowKind};
    let library = crate::library::templates()?;
    if let Some(id) = query
        && let Some(template) = library.iter().find(|template| template.id == id)
    {
        if json {
            print_json(template)?;
            return Ok(ExitCode::SUCCESS);
        }
        println!("{}  ({})", template.name, template.id);
        println!("{} · {} · {}", template.category_name(), template.level.as_str(), template.shape());
        println!();
        println!("{}", template.description);
        println!();
        println!("Agents");
        for agent in &template.agents {
            let model = agent.model.as_deref().unwrap_or(crate::canonical_templates::DEFAULT_TEMPLATE_MODEL);
            let tools = tool_words(&agent.tools.iter().copied().collect());
            println!("  {}  {model}{}", agent.name, if tools.is_empty() { String::new() } else { format!(" · {tools}") });
            println!("      {}", agent.description);
        }
        if !template.flows.is_empty() {
            println!();
            println!("How they run");
            let name_of = |key: &str| {
                template
                    .agents
                    .iter()
                    .find(|agent| agent.key == key)
                    .map(|agent| agent.name.clone())
                    .or_else(|| template.flows.iter().find(|flow| flow.key == key).map(|flow| flow.name.clone()))
                    .unwrap_or_else(|| key.to_string())
            };
            for flow in &template.flows {
                let how = match flow.kind {
                    FlowKind::Sequential => format!("in order: {}", flow.steps.iter().map(|step| name_of(step)).collect::<Vec<_>>().join(", ")),
                    FlowKind::Parallel => format!("at once: {}", flow.steps.iter().map(|step| name_of(step)).collect::<Vec<_>>().join(", ")),
                    FlowKind::Loop => format!(
                        "in turns, up to {} rounds: {}",
                        flow.max_iterations.unwrap_or(1),
                        flow.steps.iter().map(|step| name_of(step)).collect::<Vec<_>>().join(", ")
                    ),
                    FlowKind::Route => {
                        let mut routes: Vec<String> = flow.routes.iter().map(|route| format!("{} to {}", route.label, name_of(&route.to))).collect();
                        if let Some(default) = &flow.default {
                            routes.push(format!("anything else to {}", name_of(default)));
                        }
                        format!("routes each message: {}", routes.join("; "))
                    }
                };
                println!("  {}: {how}", flow.name);
            }
        }
        println!();
        println!("Try saying");
        for starter in &template.starters {
            println!("  - {starter}");
        }
        println!();
        println!("Start a project:   adk-studio new \"{}\" --template {}", template.name, template.id);
        println!("Add to a project:  adk-studio add {}", template.id);
        return Ok(ExitCode::SUCCESS);
    }
    let words: Vec<String> = query.map(|query| query.split_whitespace().map(str::to_lowercase).collect()).unwrap_or_default();
    if let Some(category) = category
        && !CATEGORIES.iter().any(|(key, name)| *key == category || name.eq_ignore_ascii_case(category))
    {
        bail!(
            "unknown category `{category}`; use one of {}",
            CATEGORIES.iter().map(|(key, _)| *key).collect::<Vec<_>>().join(", ")
        );
    }
    let shown: Vec<&crate::library::LibraryTemplate> = library
        .iter()
        .filter(|template| {
            category.is_none_or(|category| template.category == category || template.category_name().eq_ignore_ascii_case(category))
        })
        .filter(|template| {
            let haystack = format!("{} {} {} {}", template.id, template.name, template.summary, template.tags.join(" ")).to_lowercase();
            words.iter().all(|word| haystack.contains(word.as_str()))
        })
        .collect();
    if json {
        print_json(&shown)?;
        return Ok(ExitCode::SUCCESS);
    }
    if shown.is_empty() {
        println!("No template matches. `adk-studio templates` lists them all.");
        return Ok(ExitCode::SUCCESS);
    }
    let mut current = "";
    for template in &shown {
        if template.category_name() != current {
            current = template.category_name();
            println!();
            println!("{current}");
        }
        let tools = tool_words(&template.tools());
        let agents = template.agents.len();
        println!(
            "  {:<38} {} · {agents} agent{}{}",
            template.id,
            template.shape(),
            if agents == 1 { "" } else { "s" },
            if tools.is_empty() { String::new() } else { format!(" · {tools}") }
        );
        println!("  {:<38} {}", "", template.summary);
    }
    println!();
    println!("{} templates. `adk-studio templates <id>` shows one; `adk-studio new <name> --template <id>` starts a project from it.", shown.len());
    Ok(ExitCode::SUCCESS)
}

/// Add a library template's agents to a project, with an entrypoint and tests of their own.
pub async fn add_template(dir: PathBuf, template: &str, project: Option<&str>, json: bool) -> anyhow::Result<ExitCode> {
    use crate::store::SaveProjectRevision;
    let template = library_template(template)?;
    let host = open(dir).await?;
    let mut loaded = resolve(&host, project).await?;
    let mut authoring = adk_studio_core::CanonicalAuthoringProject::from_bundle(&loaded.revision.bundle)?;
    let added = crate::library::add_to(template, &mut authoring);
    authoring.apply_to(&mut loaded.revision.bundle)?;
    let workspace = WorkspaceScope::local();
    let saved = host
        .files
        .save_revisioned(
            workspace,
            loaded.metadata.id,
            SaveProjectRevision {
                expected_revision: loaded.metadata.current_revision,
                author_id: Uuid::nil(),
                bundle: loaded.revision.bundle,
            },
        )
        .await?;
    if json {
        print_json(&serde_json::json!({ "project": ProjectRef::of(&host, &saved), "added": added }))?;
    } else {
        println!(
            "Added {} ({} agent{}) to {}.",
            template.name,
            added.agents,
            if added.agents == 1 { "" } else { "s" },
            saved.metadata.name
        );
        println!(
            "Talk to them through the entrypoint \"{}\": adk-studio run --entrypoint \"{}\"",
            added.entrypoint_name, added.entrypoint_name
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// A schedule by its id, or by the start of its id as `schedule list` prints it.
async fn find_schedule(host: &LocalHost, id: &str) -> anyhow::Result<crate::schedules::Schedule> {
    let id = id.trim();
    if id.len() < 4 {
        bail!("give at least the first four characters of the schedule's id");
    }
    let all = host.schedules.list().await.map_err(anyhow::Error::msg)?;
    let matching: Vec<_> = all.into_iter().filter(|schedule| schedule.id.to_string().starts_with(id)).collect();
    match matching.as_slice() {
        [one] => Ok(one.clone()),
        [] => bail!("no schedule `{id}`; `adk-studio schedule list` shows them"),
        _ => bail!("`{id}` matches several schedules; give more of the id"),
    }
}

pub async fn schedule_list(dir: PathBuf, json: bool) -> anyhow::Result<ExitCode> {
    let host = open(dir).await?;
    let now = chrono::Utc::now();
    let views: Vec<_> = host
        .schedules
        .list()
        .await
        .map_err(anyhow::Error::msg)?
        .into_iter()
        .map(|schedule| crate::schedules::WorkspaceSchedules::view(schedule, now))
        .collect();
    if json {
        print_json(&views)?;
        return Ok(ExitCode::SUCCESS);
    }
    if views.is_empty() {
        println!("No schedules. `adk-studio schedule add --cron \"0 9 * * 1-5\" --message \"...\"` adds one.");
        return Ok(ExitCode::SUCCESS);
    }
    for view in &views {
        let schedule = &view.schedule;
        let project = host
            .files
            .load_revisioned(WorkspaceScope::local(), schedule.project_id)
            .await
            .map(|loaded| loaded.metadata.name)
            .unwrap_or_else(|_| "a removed project".into());
        println!(
            "{}  {} · {}{}",
            &schedule.id.to_string()[..8],
            project,
            view.when,
            if schedule.enabled { String::new() } else { " · paused".into() }
        );
        println!("          asks {}: {}", schedule.entrypoint, schedule.message);
        if let Some(next) = view.next_run {
            println!("          next {}", next.with_timezone(&chrono::Local).format("%a %d %b %H:%M"));
        }
        if let Some(last) = &schedule.last_run {
            println!(
                "          last {} · {:?}{}",
                last.at.with_timezone(&chrono::Local).format("%a %d %b %H:%M"),
                last.outcome,
                if last.note.is_empty() { String::new() } else { format!(" · {}", last.note.lines().next().unwrap_or_default()) }
            );
        }
    }
    println!();
    println!("Schedules run while a Studio server runs over this folder (the UI, the VS Code extension or `adk-studio serve`).");
    Ok(ExitCode::SUCCESS)
}

pub async fn schedule_add(
    dir: PathBuf,
    project: Option<&str>,
    message: &str,
    cron: &str,
    timezone: &str,
    entrypoint: Option<&str>,
    json: bool,
) -> anyhow::Result<ExitCode> {
    let host = open(dir).await?;
    let loaded = resolve(&host, project).await?;
    let (entrypoint_id, _) = crate::chat::pick_entrypoint(&loaded, entrypoint).map_err(anyhow::Error::msg)?;
    let key = loaded.revision.bundle.project.entrypoints[&entrypoint_id].key.to_string();
    let now = chrono::Utc::now();
    let created = host
        .schedules
        .create(
            crate::schedules::ScheduleRequest {
                project_id: Some(loaded.metadata.id),
                entrypoint: Some(key),
                message: Some(message.into()),
                cron: Some(cron.into()),
                timezone: Some(timezone.into()),
                enabled: Some(true),
            },
            now,
        )
        .await
        .map_err(anyhow::Error::msg)?;
    let view = crate::schedules::WorkspaceSchedules::view(created, now);
    if json {
        print_json(&view)?;
    } else {
        println!("Scheduled {}: {}.", loaded.metadata.name, view.when);
        if let Some(next) = view.next_run {
            println!("The first run is {}.", next.with_timezone(&chrono::Local).format("%a %d %b at %H:%M"));
        }
        println!("It runs while a Studio server runs over this folder (the UI, VS Code or `adk-studio serve`).");
    }
    Ok(ExitCode::SUCCESS)
}

pub async fn schedule_enable(dir: PathBuf, id: &str, enabled: bool) -> anyhow::Result<ExitCode> {
    let host = open(dir).await?;
    let schedule = find_schedule(&host, id).await?;
    host.schedules
        .change(schedule.id, crate::schedules::ScheduleRequest { enabled: Some(enabled), ..Default::default() })
        .await
        .map_err(anyhow::Error::msg)?;
    println!("{} {}.", if enabled { "Resumed" } else { "Paused" }, &schedule.id.to_string()[..8]);
    Ok(ExitCode::SUCCESS)
}

pub async fn schedule_remove(dir: PathBuf, id: &str) -> anyhow::Result<ExitCode> {
    let host = open(dir).await?;
    let schedule = find_schedule(&host, id).await?;
    host.schedules.remove(schedule.id).await.map_err(anyhow::Error::msg)?;
    println!("Removed {}.", &schedule.id.to_string()[..8]);
    Ok(ExitCode::SUCCESS)
}

pub async fn schedule_run(dir: PathBuf, id: &str) -> anyhow::Result<ExitCode> {
    let host = open(dir).await?;
    let schedule = find_schedule(&host, id).await?;
    println!("Running {} now: {}", &schedule.id.to_string()[..8], schedule.message);
    let schedules = host.schedules.clone();
    // Nobody can approve a held call once this terminal closes, so such a
    // run is stopped and says so.
    match crate::schedules::run_now(&host, &schedules, &schedule, crate::schedules::WhenHeld::Stop).await {
        Ok(_) => {
            let last = host
                .schedules
                .list()
                .await
                .unwrap_or_default()
                .into_iter()
                .find(|candidate| candidate.id == schedule.id)
                .and_then(|schedule| schedule.last_run);
            if let Some(last) = last {
                println!("{:?} · {} tokens", last.outcome, last.tokens);
                println!("{}", last.note);
            }
            Ok(ExitCode::SUCCESS)
        }
        Err(error) => {
            eprintln!("The run did not finish: {error}");
            Ok(ExitCode::FAILURE)
        }
    }
}

#[cfg(test)]
mod graph_example_tests {
    #[test]
    fn the_graph_example_is_a_clean_routed_workflow() {
        let bundle = super::starter_bundle("Example", "graph").unwrap();
        assert_eq!(bundle.project.workflows.len(), 1);
        let findings = crate::findings::check_bundle(&bundle);
        assert!(findings.is_empty(), "{findings:#?}");
        let authoring = adk_studio_core::CanonicalAuthoringProject::from_bundle(&bundle).unwrap();
        assert_eq!(authoring.workflows[0].nodes.len(), 4);
        assert_eq!(authoring.entrypoints[0].workflow_id, Some(authoring.workflows[0].id));
    }

    #[test]
    fn the_supervisor_example_is_a_clean_team() {
        let bundle = super::starter_bundle("Example", "supervisor").unwrap();
        assert_eq!(bundle.project.teams.len(), 1);
        let findings = crate::findings::check_bundle(&bundle);
        assert!(findings.is_empty(), "{findings:#?}");
        let authoring = adk_studio_core::CanonicalAuthoringProject::from_bundle(&bundle).unwrap();
        assert_eq!(authoring.teams[0].members.len(), 3);
        assert_eq!(authoring.entrypoints[0].team_id, Some(authoring.teams[0].id));
    }
}

#[cfg(test)]
mod approval_tests {
    use super::{Approve, parse_approval};

    #[test]
    fn only_a_yes_allows() {
        assert_eq!(parse_approval("y\n"), (true, None));
        assert_eq!(parse_approval(" YES "), (true, None));
        assert_eq!(parse_approval(""), (false, None));
        assert_eq!(parse_approval("n"), (false, None));
        assert_eq!(parse_approval("No"), (false, None));
        assert_eq!(
            parse_approval("n because I said so\n"),
            (false, Some("because I said so".into()))
        );
        assert_eq!(
            parse_approval("No, wrong folder"),
            (false, Some("wrong folder".into()))
        );
        assert_eq!(parse_approval("no."), (false, None));
        assert_eq!(
            parse_approval("nothing in that folder is yours"),
            (false, Some("nothing in that folder is yours".into()))
        );
        assert_eq!(
            parse_approval("not that folder\n"),
            (false, Some("not that folder".into()))
        );
    }

    #[test]
    fn the_unattended_choice_is_spelled_out() {
        assert_eq!("all".parse::<Approve>(), Ok(Approve::All));
        assert_eq!("none".parse::<Approve>(), Ok(Approve::None));
        assert_eq!("ask".parse::<Approve>(), Ok(Approve::Ask));
        assert!("yes".parse::<Approve>().unwrap_err().contains("ask, all or none"));
    }
}
