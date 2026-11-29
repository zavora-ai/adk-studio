//! What changed in a project since a git revision, in the terms a person
//! designs in: agents, entrypoints, tool servers and tests, not JSON lines.
//!
//! A project is a file in git, so "what did I change since the last commit?"
//! has a precise answer. A line diff of `studio.project.json` gives it as a
//! wall of nested JSON; this gives it as "renamed agent Triage to Router,
//! added tool server Files, removed test suite Smoke". The canvas, the command
//! line and coding agents all read it from here.
//!
//! Git is run with fixed arguments and one validated revision; nothing else a
//! caller sends reaches the command line.

use serde::Serialize;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long one git command may take before the comparison gives up.
const GIT_TIMEOUT: Duration = Duration::from_secs(10);

/// The revision compared with when none is named.
pub const DEFAULT_BASE: &str = "HEAD";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Removed,
    Changed,
}

/// One component that differs between the base and the project as it is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    pub change: ChangeKind,
    /// `project`, `agent`, `entrypoint`, `tool_server`, `test_suite`, or
    /// another section of the document (`workflow`, `team`, `tool`, ...).
    pub component: &'static str,
    pub id: String,
    pub name: String,
    /// The name in the base, when the component was renamed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_name: Option<String>,
    /// What changed, in words ("instruction", "case \"Greets\" added").
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    /// The canvas node that shows this change, when one does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    /// The change as one sentence.
    pub summary: String,
}

/// The revision a comparison was made against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BaseInfo {
    /// The revision as asked for (`HEAD`, `main`, `HEAD~2`).
    pub revision: String,
    /// Short commit id it resolved to.
    pub commit: String,
    /// The commit's subject line.
    pub subject: String,
    /// Whether the project file existed in that commit. When it did not,
    /// everything in the project is new since then.
    pub exists: bool,
}

#[derive(Debug, Serialize)]
pub struct Comparison {
    pub project: crate::cli::ProjectRef,
    pub base: BaseInfo,
    /// The project file, relative to the repository root.
    pub path: String,
    pub changes: Vec<Change>,
    pub summary: String,
    /// The project document at the base revision, when it existed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_document: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompareError {
    BadRevision(String),
    GitUnavailable,
    NotARepository,
    UnknownRevision(String),
    Git(String),
}

impl CompareError {
    pub fn code(&self) -> &'static str {
        match self {
            CompareError::BadRevision(_) => "compare_bad_revision",
            CompareError::GitUnavailable => "compare_git_unavailable",
            CompareError::NotARepository => "compare_not_a_repository",
            CompareError::UnknownRevision(_) => "compare_unknown_revision",
            CompareError::Git(_) => "compare_git_failed",
        }
    }

    /// Whether the request itself was wrong, as opposed to the workspace not
    /// having what it asked for.
    pub fn is_bad_request(&self) -> bool {
        matches!(self, CompareError::BadRevision(_))
    }
}

impl std::fmt::Display for CompareError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CompareError::BadRevision(revision) => write!(
                f,
                "`{revision}` is not a revision Studio compares with. Use HEAD, HEAD~N, a branch or tag name, or a commit id"
            ),
            CompareError::GitUnavailable => {
                write!(f, "git is not installed, so there is no commit to compare with")
            }
            CompareError::NotARepository => write!(
                f,
                "this workspace is not in a git repository, so there is no commit to compare with"
            ),
            CompareError::UnknownRevision(revision) => write!(
                f,
                "`{revision}` does not name a commit in this repository. Commit the project first, or name another revision"
            ),
            CompareError::Git(message) => write!(f, "git could not read the project: {message}"),
        }
    }
}

impl std::error::Error for CompareError {}

// ---- revisions -----------------------------------------------------------

/// Accept only the shapes of revision a person asks to compare with: `HEAD`
/// with an optional `~N` or `^`, a commit id, or a branch or tag name. Anything
/// that git could read as an option or a range is refused.
pub fn validate_revision(revision: &str) -> Result<&str, CompareError> {
    let refuse = || CompareError::BadRevision(revision.to_owned());
    let revision = revision.trim();
    if revision.is_empty() || revision.len() > 100 {
        return Err(refuse());
    }
    if let Some(rest) = revision.strip_prefix("HEAD") {
        let ok = rest.is_empty()
            || (rest.len() <= 5 && rest.chars().all(|c| c == '^'))
            || rest
                .strip_prefix('~')
                .is_some_and(|n| !n.is_empty() && n.len() <= 4 && n.chars().all(|c| c.is_ascii_digit()));
        return if ok { Ok(revision) } else { Err(refuse()) };
    }
    let first = revision.chars().next().expect("not empty");
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/');
    if !first.is_ascii_alphanumeric()
        || !revision.chars().all(allowed)
        || revision.contains("..")
        || revision.contains("//")
        || revision.ends_with('/')
        || revision.ends_with('.')
        || revision.ends_with(".lock")
    {
        return Err(refuse());
    }
    Ok(revision)
}

// ---- git -----------------------------------------------------------------

async fn git(dir: &Path, arguments: &[&str]) -> Result<std::process::Output, CompareError> {
    let mut command = tokio::process::Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .args(arguments)
        // Never wait for a password or open a pager.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    match tokio::time::timeout(GIT_TIMEOUT, command.output()).await {
        Err(_) => Err(CompareError::Git("it took too long to answer".into())),
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(CompareError::GitUnavailable)
        }
        Ok(Err(error)) => Err(CompareError::Git(error.to_string())),
        Ok(Ok(output)) => Ok(output),
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_owned()
}

/// The project file at a revision: the revision's description, the file's
/// path relative to the repository root, and its content when it existed.
pub async fn file_at_revision(
    file: &Path,
    revision: &str,
) -> Result<(BaseInfo, String, Option<String>), CompareError> {
    let revision = validate_revision(revision)?.to_owned();
    let dir = file.parent().unwrap_or(Path::new("."));
    let top = git(dir, &["rev-parse", "--show-toplevel"]).await?;
    if !top.status.success() {
        return Err(CompareError::NotARepository);
    }
    let top = PathBuf::from(text(&top.stdout));
    // macOS reaches temp folders through a symlink; compare real paths.
    let top_real = top.canonicalize().unwrap_or(top.clone());
    let file_real = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    let relative = file_real
        .strip_prefix(&top_real)
        .map_err(|_| CompareError::NotARepository)?
        .to_string_lossy()
        .replace('\\', "/");

    let commit = git(
        &top_real,
        &["rev-parse", "--verify", "--quiet", &format!("{revision}^{{commit}}")],
    )
    .await?;
    if !commit.status.success() {
        return Err(CompareError::UnknownRevision(revision));
    }
    let commit = text(&commit.stdout);
    let described = git(&top_real, &["log", "-1", "--format=%h%x00%s", &commit]).await?;
    let described = text(&described.stdout);
    let (short, subject) = described
        .split_once('\0')
        .map(|(short, subject)| (short.to_owned(), subject.to_owned()))
        .unwrap_or_else(|| (commit.chars().take(7).collect(), String::new()));

    let object = format!("{commit}:{relative}");
    let present = git(&top_real, &["cat-file", "-e", &object]).await?;
    let content = if present.status.success() {
        let blob = git(&top_real, &["cat-file", "blob", &object]).await?;
        if !blob.status.success() {
            return Err(CompareError::Git(text(&blob.stderr)));
        }
        Some(String::from_utf8_lossy(&blob.stdout).into_owned())
    } else {
        None
    };
    Ok((
        BaseInfo {
            revision,
            commit: short,
            subject,
            exists: content.is_some(),
        },
        relative,
        content,
    ))
}

/// Compare the project as it is now with the project file at `revision`.
pub async fn compare_project(
    host: &crate::local_host::LocalHost,
    loaded: &crate::store::LoadedProject,
    revision: &str,
) -> Result<Comparison, CompareError> {
    let project = crate::cli::ProjectRef::of(host, loaded);
    let folder = project.path.clone().unwrap_or_default();
    let file = host
        .files
        .root()
        .join(&folder)
        .join(crate::workspace_store::PROJECT_FILE);
    let (base, path, content) = file_at_revision(&file, revision).await?;
    let now = serde_json::to_value(&loaded.revision.bundle.project).unwrap_or(Value::Null);
    let before = content.as_deref().map(normalized);
    let changes = compare_documents(before.as_ref(), &now);
    let summary = summary_line(&changes, &base);
    Ok(Comparison {
        project,
        base,
        path,
        changes,
        summary,
        base_document: before,
    })
}

/// Read a project file from history in the same shape the current one is
/// serialized in, so defaulted fields do not show up as changes. A file Studio
/// cannot read as a project is compared as plain JSON.
fn normalized(content: &str) -> Value {
    match serde_json::from_str::<adk_studio_core::StudioProjectDocument>(content) {
        Ok(document) => serde_json::to_value(document).unwrap_or(Value::Null),
        Err(_) => serde_json::from_str(content).unwrap_or(Value::Null),
    }
}

// ---- comparing documents ------------------------------------------------

/// The document's sections, in the order changes are listed.
const SECTIONS: &[(&str, &str, &str)] = &[
    ("agents", "agent", "agent"),
    ("entrypoints", "entrypoint", "entrypoint"),
    ("toolsets", "tool_server", "tool server"),
    ("evaluation_suites", "test_suite", "test suite"),
    ("workflows", "workflow", "workflow"),
    ("teams", "team", "team"),
    ("tools", "tool", "tool"),
    ("skills", "skill", "skill"),
    ("guardrails", "guardrail", "guardrail"),
    ("retrieval_pipelines", "retrieval_pipeline", "retrieval pipeline"),
    ("extensions", "extension", "extension"),
    ("credential_requirements", "credential", "credential"),
    ("service_requirements", "service", "service"),
];

/// Top-level fields that describe the project itself.
const PROJECT_FIELDS: &[&str] = &["name", "description", "settings", "schema_version", "vendor_extensions"];

/// Paths into a component, longest first, and how a person calls them.
const FIELD_WORDS: &[(&str, &str)] = &[
    ("spec/config/core/tool_reliability/confirmation", "asking before tools"),
    ("spec/config/core/tool_reliability", "tool retries"),
    ("spec/config/core/transfer_policy", "transfers"),
    ("spec/config/core/generation", "generation settings"),
    ("spec/config/core/guardrails", "guardrails"),
    ("spec/config/core/delegates", "delegates"),
    ("spec/config/core/toolsets", "tool servers"),
    ("spec/config/core/history", "history"),
    ("spec/config/core/limits", "limits"),
    ("spec/config/core/prompt", "instruction"),
    ("spec/config/core/model", "model"),
    ("spec/config/core/tools", "tools"),
    ("spec/config/core/plugins", "plugins"),
    ("spec/config/core", "model settings"),
    ("spec/config/credentials", "credentials"),
    ("spec/config/arguments", "arguments"),
    ("spec/config/command", "command"),
    ("spec/config/members", "members"),
    ("spec/config/routes", "routes"),
    ("spec/config/default_route", "default route"),
    ("spec/config/condition", "condition"),
    ("spec/config/if_true", "branches"),
    ("spec/config/if_false", "branches"),
    ("spec/config/max_iterations", "iterations"),
    ("spec/kind", "kind"),
    ("spec", "configuration"),
    ("invocation/max_tokens", "token budget"),
    ("invocation/confirmation", "confirmation"),
    ("invocation", "invocation settings"),
    ("execution_requirements", "requirements"),
    ("entrypoint_id", "entrypoint"),
    ("activations", "triggers"),
    ("runnable", "target"),
    ("interface", "interface"),
    ("description", "description"),
    ("scripted", "scripted reply"),
    ("expected", "expectations"),
    ("hooks", "hooks"),
    ("skills", "skills"),
    ("input", "input"),
    ("name", "name"),
    ("tags", "tags"),
    ("key", "key"),
];

fn humanize(segment: &str) -> String {
    segment.replace('_', " ")
}

fn words_for(path: &[String]) -> String {
    let joined = path.join("/");
    FIELD_WORDS
        .iter()
        .find(|(prefix, _)| joined == *prefix || joined.starts_with(&format!("{prefix}/")))
        .map(|(_, words)| (*words).to_owned())
        .unwrap_or_else(|| {
            path.iter()
                .rev()
                .find(|segment| !segment.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))
                .map(|segment| humanize(segment))
                .unwrap_or_else(|| "content".into())
        })
}

fn singular(collection: &str) -> String {
    match collection {
        "cases" => "case".into(),
        "activations" => "trigger".into(),
        other => humanize(other.strip_suffix('s').unwrap_or(other)),
    }
}

fn label_of(value: &Value, fallback: &str) -> String {
    ["name", "key", "label"]
        .iter()
        .find_map(|key| value.get(*key).and_then(Value::as_str).filter(|text| !text.is_empty()))
        .map(str::to_owned)
        .unwrap_or_else(|| fallback.to_owned())
}

/// Entries of a section by id: a map's keys, or the `id` of each list item.
fn entries(section: Option<&Value>) -> Vec<(String, Value)> {
    match section {
        Some(Value::Object(map)) => map.iter().map(|(id, value)| (id.clone(), value.clone())).collect(),
        Some(Value::Array(items)) => items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let id = item
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| index.to_string());
                (id, item.clone())
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn is_list_of_identified(items: &[Value]) -> bool {
    !items.is_empty() && items.iter().all(|item| item.get("id").and_then(Value::as_str).is_some())
}

/// Collect what differs between two versions of one component, in words.
fn differences(before: &Value, after: &Value, path: &mut Vec<String>, out: &mut Vec<String>) {
    if before == after {
        return;
    }
    match (before, after) {
        (Value::Object(a), Value::Object(b)) => {
            let keys = a.keys().chain(b.keys().filter(|key| !a.contains_key(*key)));
            for key in keys.cloned().collect::<Vec<_>>() {
                path.push(key.clone());
                differences(
                    a.get(&key).unwrap_or(&Value::Null),
                    b.get(&key).unwrap_or(&Value::Null),
                    path,
                    out,
                );
                path.pop();
            }
        }
        (Value::Array(a), Value::Array(b)) if is_list_of_identified(a) || is_list_of_identified(b) => {
            // A list of things with ids (test cases, triggers): say which ones.
            let collection = path.last().cloned().unwrap_or_default();
            let thing = singular(&collection);
            let was = entries(Some(before));
            let now = entries(Some(after));
            for (id, item) in &now {
                match was.iter().find(|(other, _)| other == id) {
                    None => out.push(format!("{thing} \"{}\" added", label_of(item, id))),
                    Some((_, previous)) if previous != item => {
                        let mut inner = Vec::new();
                        differences(previous, item, &mut Vec::new(), &mut inner);
                        let inner = dedup(inner);
                        out.push(if inner.is_empty() {
                            format!("{thing} \"{}\" changed", label_of(item, id))
                        } else {
                            format!("{thing} \"{}\" ({})", label_of(item, id), inner.join(", "))
                        });
                    }
                    Some(_) => {}
                }
            }
            for (id, item) in &was {
                if !now.iter().any(|(other, _)| other == id) {
                    out.push(format!("{thing} \"{}\" removed", label_of(item, id)));
                }
            }
        }
        _ => out.push(words_for(path)),
    }
}

fn dedup(words: Vec<String>) -> Vec<String> {
    let mut seen = Vec::new();
    for word in words {
        if !seen.contains(&word) {
            seen.push(word);
        }
    }
    seen
}

fn listed(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// The agent the canvas shows for a component of the current document.
fn node_for(component: &str, id: &str, value: &Value, now: &Value) -> Option<String> {
    match component {
        "agent" | "entrypoint" => Some(id.to_owned()),
        "tool_server" => entries(now.get("agents")).into_iter().find_map(|(agent, definition)| {
            definition
                .pointer("/spec/config/core/toolsets")
                .and_then(Value::as_array)
                .is_some_and(|sets| {
                    sets.iter().any(|set| set.get("toolset_id").and_then(Value::as_str) == Some(id))
                })
                .then_some(agent)
        }),
        "test_suite" => value
            .get("entrypoint_id")
            .and_then(Value::as_str)
            .map(str::to_owned),
        _ => None,
    }
}

/// Every component that differs between `before` (absent: the project is new)
/// and `now`, project details first, then section by section.
pub fn compare_documents(before: Option<&Value>, now: &Value) -> Vec<Change> {
    let empty = Value::Object(Map::new());
    let base = before.unwrap_or(&empty);
    let mut changes = Vec::new();

    if before.is_some() {
        let mut fields = Vec::new();
        for field in PROJECT_FIELDS {
            let (a, b) = (base.get(*field), now.get(*field));
            if a != b {
                let mut path = vec![(*field).to_owned()];
                differences(a.unwrap_or(&Value::Null), b.unwrap_or(&Value::Null), &mut path, &mut fields);
            }
        }
        let fields = dedup(fields);
        if !fields.is_empty() {
            let name = label_of(now, "project");
            let previous = label_of(base, "project");
            changes.push(Change {
                change: ChangeKind::Changed,
                component: "project",
                id: now.get("project_id").and_then(Value::as_str).unwrap_or_default().to_owned(),
                summary: if previous != name {
                    format!("Renamed the project from {previous} to {name}")
                } else {
                    format!("Changed the project's {}", listed(&fields))
                },
                previous_name: (previous != name).then_some(previous),
                name,
                fields,
                node_id: None,
            });
        }
    }

    for (key, component, word) in SECTIONS {
        let was = entries(base.get(*key));
        let is = entries(now.get(*key));
        let mut section = Vec::new();
        for (id, value) in &is {
            let name = label_of(value, id);
            match was.iter().find(|(other, _)| other == id) {
                None => section.push(Change {
                    change: ChangeKind::Added,
                    component,
                    id: id.clone(),
                    summary: format!("Added {word} {name}"),
                    name,
                    previous_name: None,
                    fields: Vec::new(),
                    node_id: node_for(component, id, value, now),
                }),
                Some((_, previous)) if previous != value => {
                    let mut fields = Vec::new();
                    differences(previous, value, &mut Vec::new(), &mut fields);
                    let fields = dedup(fields);
                    let previous_name = label_of(previous, id);
                    let renamed = previous_name != name;
                    let others = fields
                        .iter()
                        .filter(|field| !(renamed && field.as_str() == "name"))
                        .cloned()
                        .collect::<Vec<_>>();
                    let summary = match (renamed, others.is_empty()) {
                        (true, true) => format!("Renamed {word} {previous_name} to {name}"),
                        (true, false) => format!(
                            "Renamed {word} {previous_name} to {name}, and changed its {}",
                            listed(&others)
                        ),
                        (false, _) => format!("Changed {word} {name}: {}", listed(&fields)),
                    };
                    section.push(Change {
                        change: ChangeKind::Changed,
                        component,
                        id: id.clone(),
                        previous_name: renamed.then_some(previous_name),
                        summary,
                        name,
                        fields,
                        node_id: node_for(component, id, value, now),
                    });
                }
                Some(_) => {}
            }
        }
        for (id, value) in &was {
            if !is.iter().any(|(other, _)| other == id) {
                let name = label_of(value, id);
                section.push(Change {
                    change: ChangeKind::Removed,
                    component,
                    id: id.clone(),
                    summary: format!("Removed {word} {name}"),
                    name,
                    previous_name: None,
                    fields: Vec::new(),
                    node_id: None,
                });
            }
        }
        changes.extend(section);
    }
    changes
}

/// "3 changes since a1b2c3d (1 added, 1 changed, 1 removed)", or "No changes".
pub fn summary_line(changes: &[Change], base: &BaseInfo) -> String {
    let since = if base.subject.is_empty() {
        base.commit.clone()
    } else {
        format!("{} \"{}\"", base.commit, base.subject)
    };
    if !base.exists {
        return format!("New since {since}: the project was not in that commit");
    }
    if changes.is_empty() {
        return format!("No changes since {since}");
    }
    let count = |kind: ChangeKind| changes.iter().filter(|change| change.change == kind).count();
    let parts = [
        (count(ChangeKind::Added), "added"),
        (count(ChangeKind::Changed), "changed"),
        (count(ChangeKind::Removed), "removed"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, word)| format!("{n} {word}"))
    .collect::<Vec<_>>()
    .join(", ");
    let total = changes.len();
    format!(
        "{total} {} since {since} ({parts})",
        if total == 1 { "change" } else { "changes" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn starter() -> Value {
        let bundle = crate::cli::starter_bundle("Desk", "team").unwrap();
        serde_json::to_value(bundle.project).unwrap()
    }

    /// An agent with a model loop (`spec.config.core`), not the router.
    fn llm_agent(document: &Value) -> String {
        document["agents"]
            .as_object()
            .unwrap()
            .iter()
            .find(|(_, agent)| agent["spec"]["kind"] == "llm")
            .map(|(id, _)| id.clone())
            .unwrap()
    }

    #[test]
    fn an_unchanged_project_has_no_changes() {
        let document = starter();
        assert!(compare_documents(Some(&document), &document).is_empty());
    }

    #[test]
    fn a_rename_and_an_instruction_change_read_as_one_change() {
        let before = starter();
        let mut after = before.clone();
        let agent = llm_agent(&before);
        let old_name = before["agents"][&agent]["name"].as_str().unwrap().to_owned();
        after["agents"][&agent]["name"] = json!("Router");
        after["agents"][&agent]["spec"]["config"]["core"]["prompt"]["instruction"]["value"] =
            json!("Route every question.");
        let changes = compare_documents(Some(&before), &after);
        assert_eq!(changes.len(), 1, "{changes:#?}");
        let change = &changes[0];
        assert_eq!(change.change, ChangeKind::Changed);
        assert_eq!(change.component, "agent");
        assert_eq!(change.previous_name.as_deref(), Some(old_name.as_str()));
        assert_eq!(change.fields, vec!["name", "instruction"]);
        assert_eq!(change.node_id.as_deref(), Some(agent.as_str()));
        assert_eq!(
            change.summary,
            format!("Renamed agent {old_name} to Router, and changed its instruction")
        );
    }

    #[test]
    fn added_tool_servers_point_at_the_agent_that_holds_them() {
        let before = starter();
        let mut after = before.clone();
        let agent = llm_agent(&before);
        let server = "7f000000-0000-4000-8000-000000000001";
        after["toolsets"][server] = json!({
            "id": server, "key": "files", "name": "Files",
            "spec": {"kind": "mcp", "config": {"command": "npx", "arguments": [], "credentials": []}},
            "annotations": {}
        });
        after["agents"][&agent]["spec"]["config"]["core"]["toolsets"] = json!([{ "toolset_id": server }]);
        let changes = compare_documents(Some(&before), &after);
        let summaries = changes.iter().map(|change| change.summary.as_str()).collect::<Vec<_>>();
        assert!(summaries.iter().any(|s| s.ends_with(": tool servers")), "{summaries:?}");
        let added = changes.iter().find(|change| change.component == "tool_server").unwrap();
        assert_eq!(added.change, ChangeKind::Added);
        assert_eq!(added.summary, "Added tool server Files");
        assert_eq!(added.node_id.as_deref(), Some(agent.as_str()));
    }

    #[test]
    fn tests_are_compared_by_suite_and_case() {
        let before = starter();
        let mut after = before.clone();
        let suite = before["evaluation_suites"][0].clone();
        let suite_name = suite["name"].as_str().unwrap().to_owned();
        // Change the only case's expectation and add a second one.
        after["evaluation_suites"][0]["cases"][0]["expected"]["contains_text"] = json!(["refund"]);
        let mut extra = suite["cases"][0].clone();
        extra["id"] = json!("01a1f000-0000-7000-8000-0000000000aa");
        extra["name"] = json!("Asks for a refund");
        after["evaluation_suites"][0]["cases"].as_array_mut().unwrap().push(extra);
        let changes = compare_documents(Some(&before), &after);
        assert_eq!(changes.len(), 1, "{changes:#?}");
        assert_eq!(changes[0].component, "test_suite");
        assert_eq!(
            changes[0].fields,
            vec![
                "case \"Answers a greeting\" (expectations)".to_owned(),
                "case \"Asks for a refund\" added".to_owned()
            ]
        );
        assert_eq!(changes[0].node_id, suite["entrypoint_id"].as_str().map(str::to_owned));

        // Removing the suite is one removal, named.
        let mut gone = before.clone();
        gone["evaluation_suites"] = json!([]);
        let changes = compare_documents(Some(&before), &gone);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].summary, format!("Removed test suite {suite_name}"));
        assert_eq!(changes[0].node_id, None);
    }

    #[test]
    fn project_details_come_first_and_a_new_project_is_all_added() {
        let before = starter();
        let mut after = before.clone();
        after["description"] = json!("Answers the front desk");
        let changes = compare_documents(Some(&before), &after);
        assert_eq!(changes[0].component, "project");
        assert_eq!(changes[0].summary, "Changed the project's description");

        let fresh = compare_documents(None, &before);
        assert!(!fresh.is_empty());
        assert!(fresh.iter().all(|change| change.change == ChangeKind::Added));
        assert!(fresh.iter().all(|change| change.component != "project"));
    }

    #[test]
    fn words_cover_the_fields_people_edit() {
        let path = |p: &str| p.split('/').map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(words_for(&path("spec/config/core/model/model")), "model");
        assert_eq!(words_for(&path("spec/config/core/tool_reliability/confirmation/mode")), "asking before tools");
        assert_eq!(words_for(&path("spec/config/command")), "command");
        assert_eq!(words_for(&path("invocation/max_tokens")), "token budget");
        assert_eq!(words_for(&path("annotations/owner")), "owner");
        assert_eq!(listed(&["a".into(), "b".into(), "c".into()]), "a, b and c");
    }

    #[test]
    fn only_plain_revisions_are_accepted() {
        for ok in ["HEAD", "HEAD~1", "HEAD~12", "HEAD^", "HEAD^^", "main", "release/3.0", "v3.0.0", "a1b2c3d", "feature_x-2"] {
            assert_eq!(validate_revision(ok), Ok(ok), "{ok}");
        }
        for bad in [
            "", "--output=/tmp/x", "-p", "HEAD~", "HEAD~x", "HEAD@{1}", "main..dev", "a b", "main;rm",
            "refs//x", "branch/", "x.lock", "$(id)", "HEAD:path", ".hidden", "x~1",
        ] {
            assert!(validate_revision(bad).is_err(), "{bad} should be refused");
        }
    }

    #[test]
    fn summaries_count_by_kind() {
        let base = BaseInfo { revision: "HEAD".into(), commit: "abc1234".into(), subject: "Start".into(), exists: true };
        assert_eq!(summary_line(&[], &base), "No changes since abc1234 \"Start\"");
        let change = |kind| Change {
            change: kind, component: "agent", id: "x".into(), name: "x".into(), previous_name: None,
            fields: vec![], node_id: None, summary: String::new(),
        };
        assert_eq!(
            summary_line(&[change(ChangeKind::Added), change(ChangeKind::Removed), change(ChangeKind::Removed)], &base),
            "3 changes since abc1234 \"Start\" (1 added, 2 removed)"
        );
        let new = BaseInfo { exists: false, ..base };
        assert_eq!(summary_line(&[], &new), "New since abc1234 \"Start\": the project was not in that commit");
    }

    // ---- against a real repository -------------------------------------

    fn run(dir: &Path, arguments: &[&str]) {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=Studio Test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false"])
            .args(arguments)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(status.status.success(), "git {arguments:?}: {}", text(&status.stderr));
    }

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("adk-studio-compare-{}", uuid::Uuid::now_v7().simple()));
        std::fs::create_dir_all(dir.join("desk")).unwrap();
        dir
    }

    #[tokio::test]
    async fn reads_the_file_at_a_revision_and_says_when_it_was_not_there() {
        let repo = scratch();
        let file = repo.join("desk").join("studio.project.json");

        // Not a repository yet.
        std::fs::write(&file, "{}").unwrap();
        assert_eq!(file_at_revision(&file, "HEAD").await.unwrap_err(), CompareError::NotARepository);

        // A repository with no commit: HEAD names nothing.
        run(&repo, &["init", "-q"]);
        assert_eq!(
            file_at_revision(&file, "HEAD").await.unwrap_err(),
            CompareError::UnknownRevision("HEAD".into())
        );

        // A commit without the project file.
        std::fs::write(repo.join("README"), "x").unwrap();
        run(&repo, &["add", "README"]);
        run(&repo, &["commit", "-q", "-m", "Readme"]);
        let (base, path, content) = file_at_revision(&file, "HEAD").await.unwrap();
        assert_eq!(path, "desk/studio.project.json");
        assert!(!base.exists);
        assert_eq!(base.subject, "Readme");
        assert_eq!(content, None);

        // Committed, then changed on disk: the commit's content comes back.
        std::fs::write(&file, "{\"name\":\"Committed\"}").unwrap();
        run(&repo, &["add", "desk/studio.project.json"]);
        run(&repo, &["commit", "-q", "-m", "Add the desk"]);
        std::fs::write(&file, "{\"name\":\"On disk\"}").unwrap();
        let (base, _, content) = file_at_revision(&file, "HEAD").await.unwrap();
        assert!(base.exists);
        assert_eq!(base.subject, "Add the desk");
        assert!(base.commit.len() >= 7, "{}", base.commit);
        assert_eq!(content.as_deref(), Some("{\"name\":\"Committed\"}"));

        // An older revision and a refused one.
        let (base, _, content) = file_at_revision(&file, "HEAD~1").await.unwrap();
        assert!(!base.exists && content.is_none());
        assert!(matches!(
            file_at_revision(&file, "--output=/tmp/owned").await,
            Err(CompareError::BadRevision(_))
        ));
        assert_eq!(
            file_at_revision(&file, "no-such-branch").await.unwrap_err(),
            CompareError::UnknownRevision("no-such-branch".into())
        );
        let _ = std::fs::remove_dir_all(repo);
    }
}
