//! Exact-snapshot native target emission and local Cargo build cache.

use crate::target_capabilities::{NATIVE_EMITTER_VERSION, native_provider_supported};
use crate::{codegen::escape::escape_rust_string, store::StoredExecutionSnapshot};
use adk_studio_core::{
    AgentDefinition, AgentSpec, ComponentSourceRef, ConditionSpec, ConfirmationPolicy,
    GenerationConfig, HistoryPolicy, InstructionBinding, ModelAgentCore, RetryPolicy, RunnableKind,
    RunnableRef, SharedStatePolicy, SnapshotTarget, StateReducer, StudioProjectDocument,
    ToolExecutionStrategy, ValidationSeverity, WorkflowEdge, WorkflowNodeSpec, WorkflowSpec,
    WorkflowTarget, validate_document,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};
use tokio::process::Command;

/// Prepared immutable native target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeTargetBuild {
    pub build_id: String,
    pub executable: PathBuf,
    pub source_root: PathBuf,
    pub redacted_log: String,
}

/// Stable preparation failures surfaced before process launch.
#[derive(Debug, thiserror::Error)]
pub enum NativeTargetError {
    #[error("native_target_unsupported: {0}")]
    Unsupported(String),
    #[error("native_target_io_failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("native_target_build_failed: {0}")]
    Build(String),
}

/// Emit and compile the selected agent entrypoint into a checksum-addressed
/// local cache. The generated source contains authored configuration but no
/// resolved credential value.
pub async fn prepare_native_target(
    snapshot: &StoredExecutionSnapshot,
    entrypoint_id: uuid::Uuid,
) -> Result<NativeTargetBuild, NativeTargetError> {
    let files = native_source_files(snapshot, entrypoint_id)?;
    let manifest_checksum = &snapshot
        .content
        .entrypoints
        .get(&entrypoint_id)
        .ok_or_else(|| NativeTargetError::Unsupported("entrypoint is not in the snapshot".into()))?
        .manifest_checksum;

    let build_id = format!(
        "{NATIVE_EMITTER_VERSION}:{}:{}:{}",
        snapshot.id,
        &snapshot.snapshot_checksum.as_str()[..16],
        &manifest_checksum.as_str()[..16],
    );
    let cache_root = build_cache_root();
    let root = cache_root
        .join(NATIVE_EMITTER_VERSION)
        .join(native_build_cache_key(
            snapshot.id,
            &snapshot.snapshot_checksum,
            manifest_checksum,
        ));
    let executable = root.join("bin/studio_generated_target");
    let package_name = native_package_name(&snapshot.snapshot_checksum);
    if executable.is_file() {
        return Ok(NativeTargetBuild {
            build_id,
            executable,
            source_root: root,
            redacted_log: "checksum-addressed build cache hit".into(),
        });
    }
    tokio::fs::create_dir_all(root.join("src")).await?;
    for (path, bytes) in files {
        let path = root.join(path);
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(path, bytes).await?;
    }
    if let Some(config) = adk_source_patch() {
        tokio::fs::create_dir_all(root.join(".cargo")).await?;
        tokio::fs::write(root.join(".cargo/config.toml"), config).await?;
    }
    let shared_target = cache_root.join(SHARED_TARGET_DIR);
    let mut command = Command::new("cargo");
    command.arg("build");
    // An adk-rust checkout replaces crates the seed lock takes from
    // crates.io, so Cargo resolves those again; otherwise the lock holds.
    if adk_rust_checkout().is_none() {
        command.arg("--locked");
    }
    command
        .args(["--message-format", "short"])
        .current_dir(&root);
    // Cargo runs the dependencies' build scripts, which is code the tenant
    // chose: it gets the toolchain and the caches, not the host's secrets.
    crate::pipeline::apply_build_environment(&mut command);
    let output = command
        .env("RUSTUP_TOOLCHAIN", "1.95.0")
        .env("CARGO_TARGET_DIR", &shared_target)
        // Every generated target is built once, so incremental state buys
        // nothing, and two builds of the same package sharing this target
        // directory race on its session files ("failed to move dependency
        // graph"). Cargo's own lock serialises the rest of the build.
        .env("CARGO_INCREMENTAL", "0")
        // Nobody debugs a generated target with a debugger, and debug info is
        // most of its size: without it a target is a fraction as large and
        // links faster. Every run keeps a copy of this binary while it lives.
        .env("CARGO_PROFILE_DEV_DEBUG", "0")
        .env("CARGO_PROFILE_DEV_STRIP", "symbols")
        // A build abandoned by its caller (the builder's job timeout) takes
        // cargo with it instead of leaving it compiling.
        .kill_on_drop(true)
        .output()
        .await?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(NativeTargetError::Build(redact_build_error(&stderr)));
    }
    let built = shared_target.join("debug").join(&package_name);
    if !built.is_file() {
        return Err(NativeTargetError::Build(
            "Cargo succeeded without producing the expected executable".into(),
        ));
    }
    tokio::fs::create_dir_all(root.join("bin")).await?;
    tokio::fs::copy(&built, &executable).await?;
    // The shared target directory exists to reuse compiled dependencies. The
    // linked target itself is unique to this snapshot and now lives in the
    // cache entry, so leaving it behind only grows the directory with every
    // build.
    remove_linked_target(&shared_target.join("debug"), &package_name).await;
    Ok(NativeTargetBuild {
        build_id,
        executable,
        source_root: root,
        redacted_log: redact_build_error(&format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )),
    })
}

/// Cargo target directory shared by every generated build, so dependencies
/// compile once. Renamed when the build flags change.
pub const SHARED_TARGET_DIR: &str = "cargo-target-native-adk3-v4";

/// Environment variable naming an adk-rust checkout to build generated
/// targets against instead of the published crates, to try Studio on an
/// unreleased ADK-Rust.
///
/// When it is set, the build directory gets a Cargo `[patch.crates-io]` table
/// pointing every `adk-*` crate at the checkout. It is never part of the
/// emitted source bundle: exported code pins `=3.0.0` from crates.io.
pub const ADK_SOURCE_ENV: &str = "ADK_STUDIO_ADK_SOURCE";

fn adk_rust_checkout() -> Option<PathBuf> {
    std::env::var_os(ADK_SOURCE_ENV).map(PathBuf::from)
}

/// The Cargo config that patches every `adk-*` crate to the checkout named by
/// [`ADK_SOURCE_ENV`], or `None` when everything comes from crates.io.
pub fn adk_source_patch() -> Option<String> {
    let patches = adk_rust_patches(&adk_rust_checkout()?);
    if patches.is_empty() {
        return None;
    }
    let mut config = String::from("[patch.crates-io]\n");
    for (name, path) in patches {
        // A TOML literal string, so a Windows path needs no escaping.
        config.push_str(&format!("{name} = {{ path = '{}' }}\n", path.display()));
    }
    Some(config)
}

/// Every `adk-*` crate in an adk-rust checkout, sorted by name.
fn adk_rust_patches(checkout: &std::path::Path) -> Vec<(String, PathBuf)> {
    let Ok(checkout) = checkout.canonicalize() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&checkout) else {
        return Vec::new();
    };
    let mut crates: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if !name.starts_with("adk-") {
                return None;
            }
            let manifest = std::fs::read_to_string(entry.path().join("Cargo.toml")).ok()?;
            manifest
                .contains(&format!("name = \"{name}\""))
                .then(|| (name, entry.path()))
        })
        .collect();
    crates.sort();
    crates
}

/// Remove one package's linked outputs from a Cargo `debug` directory, keeping
/// every dependency artifact.
async fn remove_linked_target(debug: &std::path::Path, package_name: &str) {
    for dir in [debug.to_path_buf(), debug.join("deps")] {
        let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
            continue;
        };
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with(package_name)
                && entry.file_type().await.is_ok_and(|kind| kind.is_file())
            {
                let _ = tokio::fs::remove_file(entry.path()).await;
            }
        }
    }
}

/// Where generated targets are built and cached.
pub fn build_cache_root() -> PathBuf {
    std::env::var_os("STUDIO_BUILD_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("adk-studio-next-build-cache"))
}

fn native_build_cache_key(
    snapshot_id: uuid::Uuid,
    snapshot_checksum: &adk_studio_core::Sha256Digest,
    manifest_checksum: &adk_studio_core::Sha256Digest,
) -> String {
    format!(
        "{}-{snapshot_id}-{snapshot_checksum}-{manifest_checksum}",
        dependency_fingerprint()
    )
}

/// What a generated target is compiled against beside its own source: the
/// seed locks, and the revision of an adk-rust checkout that replaces the
/// published crates (with any edits not committed there). A cached build made
/// against other ones is not this build, so a new lock or checkout builds
/// again instead of running the old program.
fn dependency_fingerprint() -> &'static str {
    static FINGERPRINT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FINGERPRINT.get_or_init(|| {
        let revisions = [adk_rust_checkout()
            .as_deref()
            .map(checkout_revision)
            .unwrap_or_default()];
        fingerprint_of(&[SEED_LOCKFILE, SEED_LOCKFILE_GENUI], &revisions)
    })
}

/// A checkout's commit and its uncommitted changes to tracked files, or its
/// path when it is not a git checkout.
fn checkout_revision(checkout: &std::path::Path) -> String {
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(checkout)
            .args(args)
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
    };
    match git(&["rev-parse", "HEAD"]) {
        Some(head) => {
            let edits = git(&["diff", "HEAD"]).unwrap_or_default();
            format!("{}+{}", head.trim(), digest_hex(edits.as_bytes()))
        }
        None => checkout.display().to_string(),
    }
}

fn fingerprint_of(locks: &[&str], revisions: &[String]) -> String {
    let mut material = String::new();
    for part in locks.iter().copied().chain(revisions.iter().map(String::as_str)) {
        material.push_str(&part.len().to_string());
        material.push(':');
        material.push_str(part);
    }
    digest_hex(material.as_bytes())[..12].to_string()
}

fn digest_hex(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    hex::encode(sha2::Sha256::digest(bytes))
}

/// Emit the deterministic, binding-free native Rust source bundle consumed by
/// local, Enterprise, and external executors.
pub fn native_source_files(
    snapshot: &StoredExecutionSnapshot,
    entrypoint_id: uuid::Uuid,
) -> Result<BTreeMap<String, Vec<u8>>, NativeTargetError> {
    if snapshot.target != SnapshotTarget::Native {
        return Err(NativeTargetError::Unsupported(
            "the native Rust emitter requires a native snapshot".into(),
        ));
    }
    let manifest = snapshot
        .content
        .entrypoints
        .get(&entrypoint_id)
        .ok_or_else(|| {
            NativeTargetError::Unsupported("entrypoint is not in the snapshot".into())
        })?;
    if let Some(finding) = validate_document(&snapshot.content.source)
        .into_iter()
        .find(|finding| finding.severity == ValidationSeverity::Error)
    {
        return Err(NativeTargetError::Unsupported(format!(
            "canonical_validation_failed: {} at {}",
            finding.code, finding.path
        )));
    }
    reject_template_tokens(&snapshot.content.source)?;
    let root_agent = match manifest.root.runnable_kind {
        RunnableKind::Agent => emit_agent(
            &snapshot.content.source,
            manifest.root.component_id,
            &mut BTreeSet::new(),
        )?,
        RunnableKind::Workflow => emit_workflow(
            &snapshot.content.source,
            manifest.root.component_id,
            &mut BTreeSet::new(),
        )?,
        RunnableKind::Team => emit_team(
            &snapshot.content.source,
            manifest.root.component_id,
            &mut BTreeSet::new(),
        )?,
    };
    let package_name = native_package_name(&snapshot.snapshot_checksum);
    let seed = Seed::for_source(&root_agent);
    Ok(BTreeMap::from([
        ("Cargo.toml".into(), cargo_toml(&package_name, seed).into_bytes()),
        ("Cargo.lock".into(), cargo_lock(&package_name, seed)?.into_bytes()),
        (
            "rust-toolchain.toml".into(),
            b"[toolchain]\nchannel = \"1.95.0\"\nprofile = \"minimal\"\n".to_vec(),
        ),
        (
            "src/main.rs".into(),
            source(SourceInputs {
                app_name: &snapshot.content.source.name,
                root_agent: &root_agent,
                snapshot_id: snapshot.id,
                snapshot_checksum: snapshot.snapshot_checksum.as_str(),
                entrypoint_id,
                entrypoint_key: manifest.key.as_str(),
                entrypoint_name: &snapshot.content.source.entrypoints[&entrypoint_id].name,
                manifest_checksum: manifest.manifest_checksum.as_str(),
            })
            .into_bytes(),
        ),
        (
            "snapshot.json".into(),
            serde_json::to_vec_pretty(&snapshot.content)
                .map_err(|error| NativeTargetError::Build(error.to_string()))?,
        ),
        (
            "dependency-lock.json".into(),
            serde_json::to_vec_pretty(&snapshot.content.dependency_lock)
                .map_err(|error| NativeTargetError::Build(error.to_string()))?,
        ),
    ]))
}

fn native_package_name(checksum: &adk_studio_core::Sha256Digest) -> String {
    format!("studio_generated_target_{}", &checksum.as_str()[..16])
}

/// The dependency graph every generated target builds against. The builder
/// image's seed project declares exactly the dependencies of `cargo_toml`
/// below, and its image layer pre-fetches this graph, so a generated project
/// that ships this lockfile and builds with `--locked` resolves no crate that
/// was not reviewed with the seed: a new upstream release never enters a
/// build silently, and the same snapshot builds from the same sources.
const SEED_LOCKFILE: &str = include_str!("../seeds/base.lock");
/// The seed for a project with an agent that draws: the base seed plus
/// `adk-surface` with `genui`. Kept apart because the drawing tools bring 71
/// more packages (the kernel, harness and server crates `adk-surface` needs),
/// about 1 GB of build cache and minutes of first build, which a project that
/// draws nothing should not pay. `scripts/regenerate-seed-locks.sh` makes both.
const SEED_LOCKFILE_GENUI: &str = include_str!("../seeds/genui.lock");

/// What the generated code writes for an agent that draws forms and cards.
const DRAW_TOOLSET_EXPR: &str = ".toolset(Arc::new(adk_surface::genui::DrawToolset::forms()))";

/// What it writes for an agent that also draws charts and metrics: the same
/// render tools on adk-ui's insight catalog.
const INSIGHT_TOOLSET_EXPR: &str = ".toolset(Arc::new(adk_ui::toolset()))";

/// Which seed a generated project builds from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seed {
    Base,
    /// An agent draws: `adk-surface` with `genui` is linked.
    Genui,
}

impl Seed {
    fn for_source(agent_source: &str) -> Self {
        if agent_source.contains(DRAW_TOOLSET_EXPR) || agent_source.contains(INSIGHT_TOOLSET_EXPR) {
            Self::Genui
        } else {
            Self::Base
        }
    }

    fn lockfile(self) -> &'static str {
        match self {
            Self::Base => SEED_LOCKFILE,
            Self::Genui => SEED_LOCKFILE_GENUI,
        }
    }
}
const SEED_ROOT_PACKAGE: &str = "name = \"studio-builder-seed\"\nversion = \"0.0.0\"\n";
const LOCK_PACKAGE_HEADER: &str = "\n[[package]]\n";

/// The seed lockfile with its root package renamed to the generated one.
///
/// Cargo keeps lockfile packages sorted by name and rewrites a file that is
/// out of order, which `--locked` refuses, so the renamed root is moved to
/// where its new name sorts. Every other entry is kept byte for byte.
fn cargo_lock(package_name: &str, seed: Seed) -> Result<String, NativeTargetError> {
    let mut parts = seed.lockfile().split(LOCK_PACKAGE_HEADER);
    let header = parts.next().unwrap_or_default();
    let mut packages: Vec<String> = parts.map(str::to_owned).collect();
    let root = packages
        .iter()
        .position(|package| package.starts_with(SEED_ROOT_PACKAGE))
        .ok_or_else(|| {
            NativeTargetError::Build("the seed lockfile has no studio-builder-seed root".into())
        })?;
    let renamed = packages.remove(root).replacen(
        SEED_ROOT_PACKAGE,
        &format!("name = \"{package_name}\"\nversion = \"0.1.0\"\n"),
        1,
    );
    let name_of = |package: &str| {
        package
            .strip_prefix("name = \"")
            .and_then(|rest| rest.split('"').next())
            .unwrap_or_default()
            .to_owned()
    };
    let position = packages
        .iter()
        .position(|package| name_of(package).as_str() > package_name)
        .unwrap_or(packages.len());
    packages.insert(position, renamed);
    let mut lockfile = header.to_owned();
    for package in packages {
        lockfile.push_str(LOCK_PACKAGE_HEADER);
        lockfile.push_str(&package);
    }
    Ok(lockfile)
}

fn cargo_toml(package_name: &str, seed: Seed) -> String {
    const MANIFEST: &str = r#"[package]
name = "__PACKAGE_NAME__"
version = "0.1.0"
edition = "2021"

[dependencies]
adk-agent = { version = "=3.0.0", features = ["codeact", "team-tools"] }
adk-codeact-monty = "=3.0.0"
adk-core = "=3.0.0"
adk-action = "=3.0.0"
adk-graph = { version = "=3.0.0", features = ["action-full"] }
adk-model = { version = "=3.0.0", features = ["gemini", "openai", "anthropic"] }
adk-managed = "=3.0.0"
adk-runner = "=3.0.0"
adk-session = "=3.0.0"
adk-tool = { version = "=3.0.0", features = ["mcp", "http-transport"] }
anyhow = "=1.0.104"
async-trait = "=0.1.92"
get-size2 = "=0.10.1"
serde_json = "=1.0.154"
tokio = { version = "=1.54.1", features = ["full"] }
tokio-stream = "=0.1.19"
uuid = { version = "=1.29.2", features = ["v4"] }
__GENUI__
[workspace]
"#;
    let genui = match seed {
        Seed::Base => "",
        Seed::Genui => "adk-surface = { version = \"=3.0.0\", features = [\"genui\"] }\nadk-ui = \"=3.0.0\"\n",
    };
    render_template(MANIFEST, &[("__PACKAGE_NAME__", package_name), ("__GENUI__", genui)])
}

struct SourceInputs<'a> {
    app_name: &'a str,
    root_agent: &'a str,
    snapshot_id: uuid::Uuid,
    snapshot_checksum: &'a str,
    entrypoint_id: uuid::Uuid,
    entrypoint_key: &'a str,
    entrypoint_name: &'a str,
    manifest_checksum: &'a str,
}

fn source(input: SourceInputs<'_>) -> String {
    render_template(
        TARGET_SOURCE,
        &[
            ("__APP_NAME__", &escape_rust_string(input.app_name)),
            ("__ROOT_AGENT__", input.root_agent),
            ("__SNAPSHOT_ID__", &input.snapshot_id.to_string()),
            ("__SNAPSHOT_CHECKSUM__", input.snapshot_checksum),
            ("__ENTRYPOINT_ID__", &input.entrypoint_id.to_string()),
            (
                "__ENTRYPOINT_KEY__",
                &escape_rust_string(input.entrypoint_key),
            ),
            (
                "__ENTRYPOINT_NAME__",
                &escape_rust_string(input.entrypoint_name),
            ),
            ("__MANIFEST_CHECKSUM__", input.manifest_checksum),
        ],
    )
}

/// Fill a template in one pass.
///
/// The chain of `str::replace` this replaces re-scanned the whole document
/// after every substitution, so a value that contained another token's name
/// — a project called `__ROOT_AGENT__` — had that token expanded into it on
/// a later pass, and what `__ROOT_AGENT__` expands to is Rust, not a string.
/// Reading the template once means a substituted value is never read as
/// template.
fn render_template(template: &str, values: &[(&str, &str)]) -> String {
    let mut output = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("__") {
        output.push_str(&rest[..start]);
        let candidate = &rest[start..];
        match values
            .iter()
            .find(|(token, _)| candidate.starts_with(token))
        {
            Some((token, value)) => {
                output.push_str(value);
                rest = &candidate[token.len()..];
            }
            None => {
                output.push_str("__");
                rest = &candidate[2..];
            }
        }
    }
    output.push_str(rest);
    output
}

/// Refuse a document any of whose values is shaped like a template token.
///
/// Rendering is single-pass, so such a value is never expanded; this is the
/// second lock. A value that reads as a token in the generated source is an
/// ambiguity nobody auditing that source should have to resolve, and the
/// error names where it is.
fn reject_template_tokens(document: &StudioProjectDocument) -> Result<(), NativeTargetError> {
    let value = serde_json::to_value(document)
        .map_err(|error| NativeTargetError::Build(error.to_string()))?;
    let mut path = String::from("$");
    if let Some(token) = template_token_in_value(&value, &mut path) {
        return Err(NativeTargetError::Unsupported(format!(
            "template_token_in_value: `{token}` at {path}"
        )));
    }
    Ok(())
}

/// Depth-first search for a token-shaped string, keys included. `path` is
/// left pointing at the offending value when one is found.
fn template_token_in_value(value: &serde_json::Value, path: &mut String) -> Option<String> {
    match value {
        serde_json::Value::String(text) => template_token_in(text).map(str::to_owned),
        serde_json::Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                let length = path.len();
                path.push_str(&format!("[{index}]"));
                if let Some(found) = template_token_in_value(item, path) {
                    return Some(found);
                }
                path.truncate(length);
            }
            None
        }
        serde_json::Value::Object(fields) => {
            for (key, item) in fields {
                let length = path.len();
                path.push('.');
                path.push_str(key);
                if let Some(found) = template_token_in(key)
                    .map(str::to_owned)
                    .or_else(|| template_token_in_value(item, path))
                {
                    return Some(found);
                }
                path.truncate(length);
            }
            None
        }
        _ => None,
    }
}

/// The first `__[A-Z0-9_]+__` in `text`, if any. Lowercase dunder names such
/// as `__init__` are not tokens and pass.
fn template_token_in(text: &str) -> Option<&str> {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(offset) = text[from..].find("__") {
        let start = from + offset;
        let body = start + 2;
        let mut end = body;
        while end < bytes.len()
            && (bytes[end].is_ascii_uppercase()
                || bytes[end].is_ascii_digit()
                || bytes[end] == b'_')
        {
            end += 1;
        }
        if end - body >= 3 && bytes[end - 2..end] == *b"__" {
            return Some(&text[start..end]);
        }
        from = body;
    }
    None
}

fn emit_agent(
    document: &StudioProjectDocument,
    id: uuid::Uuid,
    visiting: &mut BTreeSet<uuid::Uuid>,
) -> Result<String, NativeTargetError> {
    emit_agent_named(document, id, visiting, None)
}

fn emit_agent_named(
    document: &StudioProjectDocument,
    id: uuid::Uuid,
    visiting: &mut BTreeSet<uuid::Uuid>,
    runtime_name: Option<&str>,
) -> Result<String, NativeTargetError> {
    if !visiting.insert(id) {
        return Err(NativeTargetError::Unsupported(format!(
            "agent_composition_cycle: `{id}` is recursive"
        )));
    }
    let agent = document.agents.get(&id).ok_or_else(|| {
        NativeTargetError::Unsupported(format!("agent_reference_missing: `{id}`"))
    })?;
    ensure_agent_boundary(agent)?;
    let name = escape_rust_string(runtime_name.unwrap_or(&agent.name));
    let description = escape_rust_string(&agent.description);
    let emitted = match &agent.spec {
        AgentSpec::Llm(spec) => {
            ensure_sprint_seven_model_core(&spec.core)?;
            let instruction = static_instruction(&spec.core.prompt.instruction)?;
            let mut builder = format!(
                "adk_agent::LlmAgentBuilder::new(\"{name}\").description(\"{description}\").model(build_model(\"{provider}\", \"{model}\", \"{reply}\", scripted, false)?).instruction(\"{instruction}\")",
                provider = escape_rust_string(spec.core.model.provider.as_str()),
                model = escape_rust_string(&spec.core.model.model),
                reply = escape_rust_string(&format!("{} completed", agent.name)),
                instruction = escape_rust_string(instruction),
            );
            builder.push_str(&emit_model_settings(
                agent,
                &spec.core,
                Some(spec.tool_execution_strategy),
            )?);
            builder.push_str(&emit_toolsets(document, &spec.core)?);
            if !spec.core.toolsets.is_empty() {
                // An authored tool server that cannot start fails the turn
                // and says so. The default is to carry on without its tools,
                // which reads as an agent that ignores its instructions.
                builder.push_str(".strict_toolsets(true)");
            }
            format!("Arc::new({builder}.build()?) as Arc<dyn Agent>")
        }
        AgentSpec::CodeAct(spec) => {
            ensure_sprint_seven_model_core(&spec.core)?;
            if spec.code_runtime.runtime.as_str() != "python" {
                return Err(NativeTargetError::Unsupported(format!(
                    "codeact_runtime_unsupported: `{}` is not available; select python",
                    spec.code_runtime.runtime
                )));
            }
            let instruction = static_instruction(&spec.core.prompt.instruction)?;
            let mut builder = format!(
                "adk_agent::codeact::CodeActAgent::builder().name(\"{name}\").description(\"{description}\").model(build_model(\"{provider}\", \"{model}\", \"CodeAct completed\", scripted, true)?).runtime(Arc::new(adk_codeact_monty::MontyRuntime::new())).instruction(\"{instruction}\").max_error_chars({max_error_chars})",
                provider = escape_rust_string(spec.core.model.provider.as_str()),
                model = escape_rust_string(&spec.core.model.model),
                instruction = escape_rust_string(instruction),
                max_error_chars = spec.max_error_chars,
            );
            builder.push_str(&emit_model_settings(agent, &spec.core, None)?);
            builder.push_str(&emit_toolsets(document, &spec.core)?);
            format!("Arc::new({builder}.build()?) as Arc<dyn Agent>")
        }
        AgentSpec::Sequential(spec) => {
            let members = emit_members(document, &spec.members, visiting)?;
            format!(
                "Arc::new(adk_agent::SequentialAgent::new(\"{name}\", vec![{members}]).with_description(\"{description}\")) as Arc<dyn Agent>"
            )
        }
        AgentSpec::Parallel(spec) => {
            let members = emit_members(document, &spec.members, visiting)?;
            let shared = match spec.shared_state {
                SharedStatePolicy::Shared => ".with_shared_state()",
                SharedStatePolicy::Isolated | SharedStatePolicy::Merge => "",
            };
            format!(
                "Arc::new(adk_agent::ParallelAgent::new(\"{name}\", vec![{members}]).with_description(\"{description}\"){shared}) as Arc<dyn Agent>"
            )
        }
        AgentSpec::Loop(spec) => {
            let members = emit_members(document, &spec.members, visiting)?;
            format!(
                "Arc::new(adk_agent::LoopAgent::new(\"{name}\", vec![{members}]).with_description(\"{description}\").with_max_iterations({})) as Arc<dyn Agent>",
                spec.max_iterations
            )
        }
        AgentSpec::Conditional(spec) => {
            let condition = emit_condition(&spec.condition)?;
            let if_agent = emit_runnable(document, &spec.if_true, visiting)?;
            let else_agent = spec
                .if_false
                .as_ref()
                .map(|reference| emit_runnable(document, reference, visiting))
                .transpose()?;
            let else_chain = else_agent
                .map(|agent| format!(".with_else({agent})"))
                .unwrap_or_default();
            format!(
                "Arc::new(adk_agent::ConditionalAgent::new(\"{name}\", {condition}, {if_agent}).with_description(\"{description}\"){else_chain}) as Arc<dyn Agent>"
            )
        }
        AgentSpec::LlmConditional(spec) => {
            ensure_provider(spec.model.provider.as_str())?;
            let instruction = static_instruction(&spec.instruction)?;
            let first_route = spec.routes.keys().next().ok_or_else(|| {
                NativeTargetError::Unsupported("llm_conditional_routes_empty".into())
            })?;
            let mut builder = format!(
                "adk_agent::LlmConditionalAgent::builder(\"{name}\", build_model(\"{provider}\", \"{model}\", \"{route}\", scripted, false)?).description(\"{description}\").instruction(\"{instruction}\")",
                provider = escape_rust_string(spec.model.provider.as_str()),
                model = escape_rust_string(&spec.model.model),
                route = escape_rust_string(first_route),
                instruction = escape_rust_string(instruction),
            );
            for (label, runnable) in &spec.routes {
                builder.push_str(&format!(
                    ".route(\"{}\", {})",
                    escape_rust_string(label),
                    emit_runnable(document, runnable, visiting)?
                ));
            }
            if let Some(default) = &spec.default_route {
                builder.push_str(&format!(
                    ".default_route({})",
                    emit_runnable(document, default, visiting)?
                ));
            }
            format!("Arc::new({builder}.build()?) as Arc<dyn Agent>")
        }
        AgentSpec::Realtime(_) | AgentSpec::Custom(_) | AgentSpec::Remote(_) => {
            return Err(NativeTargetError::Unsupported(format!(
                "agent_kind_unsupported: `{:?}` enters native emission in Sprint 8",
                agent.spec.kind()
            )));
        }
    };
    visiting.remove(&id);
    Ok(emitted)
}

/// The model provider's own web search, as a tool on the agent. Capped at
/// five searches a turn so one question cannot run up a bill.
fn web_search_expr(provider: &str) -> Result<&'static str, NativeTargetError> {
    match provider {
        "anthropic" => Ok(".tool(Arc::new(adk_tool::WebSearchTool::new().with_max_uses(5)))"),
        "gemini" => Ok(".tool(Arc::new(adk_tool::GoogleSearchTool::new()))"),
        "openai" => Ok(".tool(Arc::new(adk_tool::OpenAIWebSearchTool::new()))"),
        other => Err(NativeTargetError::Unsupported(format!(
            "agent.web_search_provider_unsupported: `{other}` has no built-in web search"
        ))),
    }
}

/// `.toolset(...)` for each MCP tool server the agent is given, and the
/// confirmation policy for the servers it asks before using.
///
/// Only a server's command and arguments, or its URL, are written into the
/// source. A credential is written as the name of its slot; its value arrives
/// in the target's environment when a run starts.
fn emit_toolsets(
    document: &StudioProjectDocument,
    core: &ModelAgentCore,
) -> Result<String, NativeTargetError> {
    let list = |values: Vec<&str>| {
        values
            .iter()
            .map(|value| format!("\"{}\"", escape_rust_string(value)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut emitted = String::new();
    let mut asking = Vec::new();
    for reference in &core.toolsets {
        let toolset = document
            .toolsets
            .get(&reference.toolset_id)
            .ok_or_else(|| {
                NativeTargetError::Unsupported(format!(
                    "toolset_reference_missing: `{}`",
                    reference.toolset_id
                ))
            })?;
        let key = escape_rust_string(toolset.key.as_str());
        let name = escape_rust_string(&toolset.name);
        match &toolset.spec {
            adk_studio_core::ToolsetSpec::Mcp {
                command,
                arguments,
                credentials,
            } => {
                if command.trim().is_empty() {
                    return Err(NativeTargetError::Unsupported(format!(
                        "toolset_command_empty: the tool server `{}` has no command",
                        toolset.name
                    )));
                }
                emitted.push_str(&format!(
                    ".toolset(studio_mcp(\"{key}\", \"{name}\", \"{command}\", &[{arguments}], &[{credentials}]))",
                    command = escape_rust_string(command.trim()),
                    arguments = list(arguments.iter().map(String::as_str).collect()),
                    credentials = list(credentials.iter().map(|c| c.key.as_str()).collect()),
                ));
            }
            adk_studio_core::ToolsetSpec::McpRemote { url, headers } => {
                if url.trim().is_empty() {
                    return Err(NativeTargetError::Unsupported(format!(
                        "toolset_url_empty: the remote tool server `{}` has no URL",
                        toolset.name
                    )));
                }
                let headers = headers
                    .iter()
                    .map(|header| {
                        format!(
                            "(\"{}\", \"{}\", \"{}\")",
                            escape_rust_string(header.name.trim()),
                            escape_rust_string(header.credential.key.as_str()),
                            escape_rust_string(&header.prefix),
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                emitted.push_str(&format!(
                    ".toolset(studio_mcp_remote(\"{key}\", \"{name}\", \"{url}\", &[{headers}]))",
                    url = escape_rust_string(url.trim()),
                ));
            }
            adk_studio_core::ToolsetSpec::Builtin { adapter, .. }
                if adapter.as_str() == adk_studio_core::GENUI_FORMS_ADAPTER =>
            {
                emitted.push_str(DRAW_TOOLSET_EXPR);
            }
            adk_studio_core::ToolsetSpec::Builtin { adapter, .. }
                if adapter.as_str() == adk_studio_core::INSIGHT_ADAPTER =>
            {
                emitted.push_str(INSIGHT_TOOLSET_EXPR);
            }
            adk_studio_core::ToolsetSpec::Builtin { adapter, .. }
                if adapter.as_str() == adk_studio_core::WEB_SEARCH_ADAPTER =>
            {
                emitted.push_str(web_search_expr(core.model.provider.as_str())?);
                // Runs on the provider's side: nothing for a person to approve.
                continue;
            }
            adk_studio_core::ToolsetSpec::Builtin { adapter, .. } => {
                return Err(NativeTargetError::Unsupported(format!(
                    "toolset_builtin_unknown: `{}` names the adapter `{adapter}`, which this emitter does not provide",
                    toolset.name
                )));
            }
            _ => {
                return Err(NativeTargetError::Unsupported(format!(
                    "toolset_kind_unsupported: `{}` is not an MCP tool server; the native emitter builds MCP tool servers only",
                    toolset.name
                )));
            }
        }
        match &reference.confirmation {
            adk_studio_core::ToolsetConfirmation::Never => {}
            adk_studio_core::ToolsetConfirmation::All => {
                asking.push(format!("(\"{key}\", &[] as &[&str])"));
            }
            adk_studio_core::ToolsetConfirmation::Tools(tools) => {
                asking.push(format!(
                    "(\"{key}\", &[{}] as &[&str])",
                    list(tools.iter().map(String::as_str).collect())
                ));
            }
        }
    }
    // An agent that asks before every tool already holds these calls.
    if !asking.is_empty() && core.tool_reliability.confirmation == ConfirmationPolicy::Never {
        emitted.push_str(&format!(
            ".tool_confirmation_policy(studio_confirmation(&[{}]).await)",
            asking.join(", ")
        ));
    }
    Ok(emitted)
}

fn ensure_agent_boundary(agent: &AgentDefinition) -> Result<(), NativeTargetError> {
    if agent.skills != adk_studio_core::SkillPolicy::default() {
        return Err(NativeTargetError::Unsupported(
            "agent_skills_unsupported: native skill-package resolution is not implemented".into(),
        ));
    }
    if agent.hooks != adk_studio_core::AgentHooks::default() {
        return Err(NativeTargetError::Unsupported(
            "agent_hooks_unsupported: native extension-hook resolution is not implemented".into(),
        ));
    }
    if agent.execution_requirements != adk_studio_core::AgentExecutionRequirements::default() {
        return Err(NativeTargetError::Unsupported(
            "agent_service_requirements_unsupported: native service adapters are not implemented"
                .into(),
        ));
    }
    if !matches!(agent.spec, AgentSpec::Llm(_) | AgentSpec::CodeAct(_))
        && agent.interface != adk_studio_core::AgentInterfaceContract::default()
    {
        return Err(NativeTargetError::Unsupported(
            "agent_interface_unsupported: this composition primitive cannot enforce the authored interface"
                .into(),
        ));
    }
    Ok(())
}

fn emit_model_settings(
    agent: &AgentDefinition,
    core: &ModelAgentCore,
    strategy: Option<ToolExecutionStrategy>,
) -> Result<String, NativeTargetError> {
    let mut settings = String::new();
    if let Some(global) = &core.prompt.global_instruction {
        let global = static_instruction(global)?;
        settings.push_str(&format!(
            ".global_instruction(\"{}\")",
            escape_rust_string(global)
        ));
    }
    match core.history {
        HistoryPolicy::Full => {
            settings.push_str(".include_contents(adk_core::IncludeContents::Default)")
        }
        HistoryPolicy::None | HistoryPolicy::CurrentTurn => {
            settings.push_str(".include_contents(adk_core::IncludeContents::None)")
        }
        HistoryPolicy::Window { .. } => {
            return Err(NativeTargetError::Unsupported(
                "history_window_unsupported: ADK-Rust 2.0 exposes full or current-turn history for this agent"
                    .into(),
            ));
        }
    }
    if core.generation != GenerationConfig::default() {
        settings.push_str(&format!(
            ".generate_content_config(serde_json::from_str::<adk_core::GenerateContentConfig>(\"{}\")?)",
            escape_rust_string(&generation_config_json(&core.generation)?)
        ));
    }
    settings.push_str(&format!(
        ".max_iterations({}).tool_timeout(std::time::Duration::from_millis({}))",
        core.limits.max_iterations, core.limits.tool_timeout.millis
    ));
    settings.push_str(&format!(
        ".disallow_transfer_to_parent({}).disallow_transfer_to_peers({})",
        !core.transfer_policy.allow_parent,
        core.transfer_policy.allowed_peers.is_empty()
    ));
    if !core.transfer_policy.allowed_peers.is_empty() {
        return Err(NativeTargetError::Unsupported(
            "transfer_allowlist_unsupported: peer allowlists require resolved delegate agents"
                .into(),
        ));
    }
    settings.push_str(&emit_tool_reliability(core)?);
    if let Some(strategy) = strategy {
        let variant = match strategy {
            ToolExecutionStrategy::Sequential => "Sequential",
            ToolExecutionStrategy::Parallel => "Parallel",
            ToolExecutionStrategy::Auto => "Auto",
        };
        settings.push_str(&format!(
            ".tool_execution_strategy(adk_core::ToolExecutionStrategy::{variant})"
        ));
    }
    if let Some(schema) = &agent.interface.input_schema {
        settings.push_str(&format!(
            ".input_schema(serde_json::from_str::<Value>(\"{}\")?)",
            escape_rust_string(&serde_json::to_string(schema).expect("schema serializes"))
        ));
    }
    if let Some(schema) = &agent.interface.output_schema {
        settings.push_str(&format!(
            ".output_schema(serde_json::from_str::<Value>(\"{}\")?)",
            escape_rust_string(&serde_json::to_string(schema).expect("schema serializes"))
        ));
    }
    if let Some(key) = &agent.interface.output_key {
        settings.push_str(&format!(".output_key(\"{}\")", escape_rust_string(key)));
    }
    settings.push_str(&format!(
        ".output_max_retries({})",
        agent.interface.output_validation_retries
    ));
    Ok(settings)
}

fn generation_config_json(config: &GenerationConfig) -> Result<String, NativeTargetError> {
    let top_k = config
        .top_k
        .map(i32::try_from)
        .transpose()
        .map_err(|_| NativeTargetError::Unsupported("generation_top_k_out_of_range".into()))?;
    let max_output_tokens = config
        .max_output_tokens
        .map(i32::try_from)
        .transpose()
        .map_err(|_| {
            NativeTargetError::Unsupported("generation_max_output_tokens_out_of_range".into())
        })?;
    let seed = config
        .seed
        .map(i64::try_from)
        .transpose()
        .map_err(|_| NativeTargetError::Unsupported("generation_seed_out_of_range".into()))?;
    let top_logprobs = config
        .top_logprobs
        .map(u8::try_from)
        .transpose()
        .map_err(|_| {
            NativeTargetError::Unsupported("generation_top_logprobs_out_of_range".into())
        })?;
    serde_json::to_string(&serde_json::json!({
        "temperature": config.temperature,
        "top_p": config.top_p,
        "top_k": top_k,
        "frequency_penalty": config.frequency_penalty,
        "presence_penalty": config.presence_penalty,
        "max_output_tokens": max_output_tokens,
        "seed": seed,
        "top_logprobs": top_logprobs,
        "stop_sequences": config.stop_sequences,
        "cached_content": config.cached_content,
        "extensions": config.provider_extensions,
    }))
    .map_err(|error| NativeTargetError::Unsupported(format!("generation_config_invalid: {error}")))
}

fn emit_tool_reliability(core: &ModelAgentCore) -> Result<String, NativeTargetError> {
    if !core.tool_reliability.per_tool_retry.is_empty() {
        return Err(NativeTargetError::Unsupported(
            "per_tool_retry_unsupported: tool IDs must first resolve to emitted tool names".into(),
        ));
    }
    let mut settings = String::new();
    match &core.tool_reliability.confirmation {
        ConfirmationPolicy::Never => {
            settings.push_str(".tool_confirmation_policy(adk_core::ToolConfirmationPolicy::Never)")
        }
        ConfirmationPolicy::Always => {
            settings.push_str(".tool_confirmation_policy(adk_core::ToolConfirmationPolicy::Always)")
        }
        ConfirmationPolicy::Selected(_) => {
            return Err(NativeTargetError::Unsupported(
                "tool_confirmation_selection_unsupported: tool IDs must first resolve to emitted tool names"
                    .into(),
            ));
        }
    }
    let retry = &core.tool_reliability.default_retry;
    if retry != &RetryPolicy::default() {
        if retry.exponential_backoff
            || retry.jitter
            || retry.initial_delay != retry.max_delay
            || retry.max_attempts == 0
        {
            return Err(NativeTargetError::Unsupported(
                "tool_retry_policy_unsupported: native ADK-Rust 2.0 supports a positive attempt count with flat delay"
                    .into(),
            ));
        }
        settings.push_str(&format!(
            ".default_retry_budget(adk_core::RetryBudget::new({}, std::time::Duration::from_millis({})))",
            retry.max_attempts - 1,
            retry.initial_delay.millis
        ));
    }
    if let Some(threshold) = core.tool_reliability.circuit_breaker_threshold {
        settings.push_str(&format!(".circuit_breaker_threshold({threshold})"));
    }
    Ok(settings)
}

fn emit_workflow(
    document: &StudioProjectDocument,
    id: uuid::Uuid,
    visiting: &mut BTreeSet<uuid::Uuid>,
) -> Result<String, NativeTargetError> {
    if !visiting.insert(id) {
        return Err(NativeTargetError::Unsupported(format!(
            "workflow_definition_cycle: `{id}` is recursive"
        )));
    }
    let workflow = document.workflows.get(&id).ok_or_else(|| {
        NativeTargetError::Unsupported(format!("workflow_reference_missing: `{id}`"))
    })?;
    if workflow.interface != adk_studio_core::WorkflowInterfaceContract::default() {
        return Err(NativeTargetError::Unsupported(
            "workflow_interface_unsupported: native graph input/output mapping is not implemented"
                .into(),
        ));
    }
    if workflow.hooks != adk_studio_core::WorkflowHooks::default() {
        return Err(NativeTargetError::Unsupported(
            "workflow_hooks_unsupported: native extension-hook resolution is not implemented"
                .into(),
        ));
    }
    if workflow.execution_requirements != adk_studio_core::WorkflowExecutionRequirements::default()
    {
        return Err(NativeTargetError::Unsupported(
            "workflow_service_requirements_unsupported: native service adapters are not implemented"
                .into(),
        ));
    }
    let WorkflowSpec::Declarative(graph) = &workflow.spec else {
        return Err(NativeTargetError::Unsupported(
            "functional_workflow_unsupported: versioned source compilation enters Sprint 10".into(),
        ));
    };
    if graph.execution.default_retry != RetryPolicy::default() {
        return Err(NativeTargetError::Unsupported(
            "workflow_default_retry_unsupported: GraphAgentBuilder does not expose graph retry defaults"
                .into(),
        ));
    }
    if graph.checkpointing.enabled {
        return Err(NativeTargetError::Unsupported(
            "workflow_checkpointing_unsupported: durable checkpointer binding enters Sprint 10"
                .into(),
        ));
    }
    if !graph.streaming.modes.is_empty() {
        return Err(NativeTargetError::Unsupported(
            "workflow_stream_modes_unsupported: generated-target event mapping enters Sprint 10"
                .into(),
        ));
    }

    let name = escape_rust_string(&workflow.name);
    let description = escape_rust_string(&workflow.description);
    // The workflow's own closing event repeats the last agent step's reply,
    // which the person already got from that step; only text a non-agent
    // step left is said again.
    let mut builder = format!(
        "adk_graph::GraphAgent::builder(\"{name}\").description(\"{description}\").state_schema({}).output_mapper(studio_graph_output)",
        emit_state_schema(&graph.state)?
    );
    for node in graph.nodes.values() {
        let runtime_name = node.runtime_name.as_str();
        match &node.spec {
            WorkflowNodeSpec::Agent(spec) => {
                if !spec.input_mapping.is_empty() || !spec.output_mapping.is_empty() {
                    return Err(NativeTargetError::Unsupported(format!(
                        "workflow_node_mapping_unsupported: node `{runtime_name}` has authored mappings"
                    )));
                }
                let RunnableRef::Agent(ComponentSourceRef::Local { component_id }) = &spec.agent
                else {
                    return Err(NativeTargetError::Unsupported(format!(
                        "workflow_agent_reference_unsupported: node `{runtime_name}` requires a local agent"
                    )));
                };
                let child =
                    emit_agent_named(document, *component_id, visiting, Some(runtime_name))?;
                // The step's last reply also lands in the state field named
                // like the step, so a router can choose on what it said.
                builder.push_str(&format!(
                    ".node(adk_graph::AgentNode::new({child}).with_output_mapper(|events: &[adk_core::Event]| studio_step_output(\"{}\", events)))",
                    escape_rust_string(runtime_name)
                ));
            }
            WorkflowNodeSpec::Passthrough => builder.push_str(&format!(
                ".node_fn(\"{}\", |_ctx| async {{ Ok(adk_graph::NodeOutput::new()) }})",
                escape_rust_string(runtime_name)
            )),
            WorkflowNodeSpec::Team(_) => {
                return Err(NativeTargetError::Unsupported(
                    "workflow_team_node_unsupported: a team runs from an entrypoint, not as a workflow step yet"
                        .into(),
                ));
            }
            WorkflowNodeSpec::Subgraph(_) => {
                return Err(NativeTargetError::Unsupported(
                    "workflow_subgraph_mapping_unsupported: exact parent/child state projection is not implemented"
                        .into(),
                ));
            }
            WorkflowNodeSpec::Action(action) => {
                let document = emit_action_document(node, action)?;
                builder.push_str(&format!(
                    ".action_node(serde_json::from_str::<adk_action::ActionNodeConfig>(\"{}\")?)",
                    escape_rust_string(&document)
                ));
            }
            WorkflowNodeSpec::Function(_) => {
                return Err(NativeTargetError::Unsupported(
                    "workflow_function_unsupported: versioned extension compilation enters Sprint 10"
                        .into(),
                ));
            }
        }
        builder.push_str(&emit_node_policy(runtime_name, &node.graph_policy)?);
    }
    builder.push_str(&format!(
        ".recursion_limit({}).max_concurrency({})",
        graph.execution.recursion_limit, graph.execution.max_parallel_nodes
    ));
    if let Some(timeout) = graph.execution.default_timeout {
        builder.push_str(&format!(
            ".default_timeout(adk_graph::TimeoutPolicy {{ run_timeout: Some(std::time::Duration::from_millis({})), idle_timeout: None, on_timeout: adk_graph::OnTimeout::Fail }})",
            timeout.millis
        ));
    }
    let interrupt_before = graph
        .nodes
        .values()
        .filter(|node| node.graph_policy.interrupt_before)
        .map(|node| format!("\"{}\"", escape_rust_string(node.runtime_name.as_str())))
        .collect::<Vec<_>>();
    if !interrupt_before.is_empty() {
        builder.push_str(&format!(
            ".interrupt_before(&[{}])",
            interrupt_before.join(",")
        ));
    }
    let interrupt_after = graph
        .nodes
        .values()
        .filter(|node| node.graph_policy.interrupt_after)
        .map(|node| format!("\"{}\"", escape_rust_string(node.runtime_name.as_str())))
        .collect::<Vec<_>>();
    if !interrupt_after.is_empty() {
        builder.push_str(&format!(
            ".interrupt_after(&[{}])",
            interrupt_after.join(",")
        ));
    }
    if !interrupt_before.is_empty() || !interrupt_after.is_empty() {
        builder.push_str(".checkpointer(adk_graph::checkpoint::MemoryCheckpointer::new())");
    }
    for edge in &graph.edges {
        match edge {
            WorkflowEdge::Entry { targets } => {
                for target in targets {
                    builder.push_str(&format!(
                        ".edge(adk_graph::START, \"{}\")",
                        escape_rust_string(workflow_node_name(graph, *target)?)
                    ));
                }
            }
            WorkflowEdge::Direct { source, target } => builder.push_str(&format!(
                ".edge(\"{}\", {})",
                escape_rust_string(workflow_node_name(graph, *source)?),
                emit_workflow_target(graph, target)?
            )),
            WorkflowEdge::Conditional {
                source,
                router,
                routes,
            } => {
                let route_pairs = routes
                    .iter()
                    .map(|(route, target)| {
                        Ok(format!(
                            "(\"{}\", {})",
                            escape_rust_string(route),
                            emit_workflow_target(graph, target)?
                        ))
                    })
                    .collect::<Result<Vec<_>, NativeTargetError>>()?;
                let mut router = emit_router(document, router)?;
                // A route labelled `default` takes every outcome no other
                // route names; the graph itself refuses an undeclared route.
                if routes.contains_key("default") {
                    let known = routes
                        .keys()
                        .map(|route| format!("\"{}\"", escape_rust_string(route)))
                        .collect::<Vec<_>>()
                        .join(",");
                    router = format!(
                        "{{ let route = {router}; let known: &[&str] = &[{known}]; move |state: &adk_graph::State| {{ let chosen = route(state); if known.contains(&chosen.as_str()) {{ chosen }} else {{ \"default\".to_string() }} }} }}"
                    );
                }
                let mut from = workflow_node_name(graph, *source)?.to_string();
                if matches!(edge, WorkflowEdge::Conditional { router: adk_studio_core::RouterSpec::MaximumIterations { .. }, .. }) {
                    // A round-count router counts the rounds itself: a step
                    // after its source adds one to `iteration`, then the
                    // router reads it. The turn's input sets it back to zero.
                    let counter = format!("{from}__rounds");
                    let summed = graph.state.channels.get("iteration").is_some_and(|channel| {
                        channel.reducer == StateReducer::NumericSum
                    });
                    let next = if summed {
                        "json!(1)"
                    } else {
                        "json!(ctx.state.get(\"iteration\").and_then(Value::as_u64).unwrap_or(0) + 1)"
                    };
                    builder.push_str(&format!(
                        ".node_fn(\"{counter}\", |ctx| async move {{ Ok(adk_graph::NodeOutput::new().with_update(\"iteration\", {next})) }}).edge(\"{from}\", \"{counter}\")",
                        counter = escape_rust_string(&counter),
                        from = escape_rust_string(&from),
                    ));
                    from = counter;
                }
                builder.push_str(&format!(
                    ".conditional_edge(\"{}\", {router}, [{}])",
                    escape_rust_string(&from),
                    route_pairs.join(",")
                ));
            }
        }
    }
    if graph.edges.iter().any(|edge| {
        matches!(
            edge,
            WorkflowEdge::Conditional {
                router: adk_studio_core::RouterSpec::MaximumIterations { .. },
                ..
            }
        )
    }) {
        builder.push_str(".input_mapper(studio_graph_input)");
    }
    visiting.remove(&id);
    Ok(format!("Arc::new({builder}.build()?) as Arc<dyn Agent>"))
}

fn emit_action_document(
    node: &adk_studio_core::WorkflowNode,
    action: &adk_studio_core::ActionSpec,
) -> Result<String, NativeTargetError> {
    let (kind, config) = match action {
        adk_studio_core::ActionSpec::Trigger(config) => ("trigger", config),
        adk_studio_core::ActionSpec::Http(_) => {
            return Err(NativeTargetError::Unsupported(
                "workflow_action_network_policy_required: http actions require an allowlisted network binding"
                    .into(),
            ));
        }
        adk_studio_core::ActionSpec::Set(config) => ("set", config),
        adk_studio_core::ActionSpec::Transform(config) => ("transform", config),
        adk_studio_core::ActionSpec::Switch(config) => ("switch", config),
        adk_studio_core::ActionSpec::Loop(config) => ("loop", config),
        adk_studio_core::ActionSpec::Merge(config) => ("merge", config),
        adk_studio_core::ActionSpec::Wait(config) => ("wait", config),
        adk_studio_core::ActionSpec::Code(_) => {
            return Err(NativeTargetError::Unsupported(
                "workflow_action_sandbox_required: code actions require a selected sandbox binding"
                    .into(),
            ));
        }
        adk_studio_core::ActionSpec::Database(_) => {
            return Err(NativeTargetError::Unsupported(
                "workflow_action_database_binding_required: database actions require a typed service binding"
                    .into(),
            ));
        }
        adk_studio_core::ActionSpec::Email(_)
        | adk_studio_core::ActionSpec::Notification(_)
        | adk_studio_core::ActionSpec::Rss(_) => {
            return Err(NativeTargetError::Unsupported(
                "workflow_action_network_policy_required: this action requires an allowlisted network binding"
                    .into(),
            ));
        }
        adk_studio_core::ActionSpec::File(_) => {
            return Err(NativeTargetError::Unsupported(
                "workflow_action_filesystem_policy_required: file actions require a sandbox filesystem binding"
                    .into(),
            ));
        }
    };
    if !config.credentials.is_empty() {
        return Err(NativeTargetError::Unsupported(
            "workflow_action_credential_adapter_required: action credentials require a typed runtime adapter"
                .into(),
        ));
    }
    if !config.input_mapping.is_empty() || !config.output_mapping.is_empty() {
        return Err(NativeTargetError::Unsupported(
            "workflow_action_mapping_unsupported: canonical multi-field action mapping is not implemented"
                .into(),
        ));
    }
    if config.hooks != adk_studio_core::ActionHooks::default() {
        return Err(NativeTargetError::Unsupported(
            "workflow_action_hooks_unsupported: action extension hooks are not resolved".into(),
        ));
    }
    let mut values = config
        .values
        .iter()
        .map(|(key, value)| {
            (
                key.clone(),
                value
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| value.to_string()),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    if let Some(timeout) = config.timeout {
        if timeout.millis % 1_000 != 0 {
            return Err(NativeTargetError::Unsupported(
                "workflow_action_timeout_precision_unsupported: action runtime accepts whole seconds"
                    .into(),
            ));
        }
        values.insert("timeout".into(), (timeout.millis / 1_000).to_string());
    }
    match &config.error {
        adk_studio_core::ActionErrorPolicy::Stop => {
            values.insert("error_mode".into(), "stop".into());
        }
        adk_studio_core::ActionErrorPolicy::Continue => {
            values.insert("error_mode".into(), "continue".into());
        }
        adk_studio_core::ActionErrorPolicy::Retry(retry) => {
            if retry.exponential_backoff
                || retry.jitter
                || retry.initial_delay != retry.max_delay
                || retry.initial_delay.millis % 1_000 != 0
            {
                return Err(NativeTargetError::Unsupported(
                    "workflow_action_retry_mode_unsupported: action runtime accepts flat whole-second retry delay"
                        .into(),
                ));
            }
            values.insert("error_mode".into(), "retry".into());
            values.insert("retry_count".into(), retry.max_attempts.to_string());
            values.insert(
                "retry_delay".into(),
                (retry.initial_delay.millis / 1_000).to_string(),
            );
        }
        adk_studio_core::ActionErrorPolicy::Fallback(value) => {
            values.insert("error_mode".into(), "fallback".into());
            values.insert("fallback_value".into(), value.to_string());
        }
    }
    if let Some(condition) = &config.condition {
        let adk_studio_core::ConditionSpec::Expression { expression } = condition else {
            return Err(NativeTargetError::Unsupported(
                "workflow_action_condition_extension_unsupported".into(),
            ));
        };
        values.insert("skip_condition".into(), expression.clone());
    }
    let legacy = crate::schema::NodeSchema {
        id: node.runtime_name.to_string(),
        label: node.name.clone(),
        kind: crate::schema::NodeKind::Action {
            action: kind.into(),
        },
        ports: Vec::new(),
        config: values,
        position: (0.0, 0.0),
    };
    crate::codegen::action::validate(&legacy, kind).map_err(|problem| {
        NativeTargetError::Unsupported(format!(
            "workflow_action_config_invalid: `{}`: {}",
            problem.node, problem.reason
        ))
    })
}

fn emit_state_schema(
    state: &adk_studio_core::WorkflowStateSchema,
) -> Result<String, NativeTargetError> {
    let mut channels = Vec::new();
    for (name, definition) in &state.channels {
        let reducer = match definition.reducer {
            StateReducer::Overwrite => "adk_graph::Reducer::Overwrite",
            StateReducer::Append => "adk_graph::Reducer::Append",
            StateReducer::NumericSum => "adk_graph::Reducer::Sum",
            StateReducer::MessageMerge => {
                "adk_graph::Reducer::Custom(Arc::new(|current, update| { let mut values = current.as_array().cloned().unwrap_or_default(); match update { Value::Array(items) => values.extend(items), value => values.push(value) }; Value::Array(values) }))"
            }
            StateReducer::Extension { .. } => {
                return Err(NativeTargetError::Unsupported(
                    "workflow_state_reducer_extension_unsupported".into(),
                ));
            }
        };
        let mut channel = format!(
            "adk_graph::Channel::new(\"{}\").with_reducer({reducer})",
            escape_rust_string(name)
        );
        if let Some(default) = &definition.default {
            channel.push_str(&format!(
                ".with_default(serde_json::from_str::<Value>(\"{}\")?)",
                escape_rust_string(
                    &serde_json::to_string(default).expect("state default serializes")
                )
            ));
        }
        channels.push(format!(
            "(\"{}\".to_string(), {channel})",
            escape_rust_string(name)
        ));
    }
    Ok(format!(
        "adk_graph::StateSchema {{ channels: std::collections::HashMap::from([{}]) }}",
        channels.join(",")
    ))
}

fn emit_node_policy(
    runtime_name: &str,
    policy: &adk_studio_core::NodeGraphPolicy,
) -> Result<String, NativeTargetError> {
    if policy.retry.is_some() {
        return Err(NativeTargetError::Unsupported(format!(
            "workflow_node_retry_unsupported: `{runtime_name}` cannot be emitted by GraphAgentBuilder"
        )));
    }
    if policy.error_handler.is_some() {
        return Err(NativeTargetError::Unsupported(
            "workflow_node_error_handler_unsupported".into(),
        ));
    }
    if policy.cache.is_some() {
        return Err(NativeTargetError::Unsupported(
            "workflow_node_cache_unsupported: cache service binding enters Sprint 10".into(),
        ));
    }
    let mut settings = String::new();
    if policy.wall_timeout.is_some() || policy.idle_timeout.is_some() {
        let run = policy
            .wall_timeout
            .map(|timeout| format!("Some(std::time::Duration::from_millis({}))", timeout.millis))
            .unwrap_or_else(|| "None".into());
        let idle = policy
            .idle_timeout
            .map(|timeout| format!("Some(std::time::Duration::from_millis({}))", timeout.millis))
            .unwrap_or_else(|| "None".into());
        let action: &str = match policy.timeout_action {
            adk_studio_core::TimeoutAction::Fail => "adk_graph::OnTimeout::Fail",
            adk_studio_core::TimeoutAction::Skip => "adk_graph::OnTimeout::Skip",
            adk_studio_core::TimeoutAction::Retry => {
                return Err(NativeTargetError::Unsupported(
                    "workflow_timeout_retry_requires_retry_policy".into(),
                ));
            }
        };
        settings.push_str(&format!(
            ".node_timeout(\"{}\", adk_graph::TimeoutPolicy {{ run_timeout: {run}, idle_timeout: {idle}, on_timeout: {action} }})",
            escape_rust_string(runtime_name)
        ));
    }
    if let Some(fan_in) = &policy.fan_in {
        let strategy = match fan_in.mode {
            adk_studio_core::FanInMode::Collect => "adk_graph::MergeStrategy::Collect",
            adk_studio_core::FanInMode::MapMerge => "adk_graph::MergeStrategy::MergeMap",
            adk_studio_core::FanInMode::First => "adk_graph::MergeStrategy::First",
            adk_studio_core::FanInMode::Extension { .. } => {
                return Err(NativeTargetError::Unsupported(
                    "workflow_fan_in_extension_unsupported".into(),
                ));
            }
        };
        let timeout = fan_in
            .timeout
            .map(|timeout| format!("Some(std::time::Duration::from_millis({}))", timeout.millis))
            .unwrap_or_else(|| "None".into());
        let minimum = fan_in
            .minimum_predecessors
            .map(|value| format!("Some({value}usize)"))
            .unwrap_or_else(|| "None".into());
        settings.push_str(&format!(
            ".mark_deferred(\"{}\", adk_graph::DeferredNodeConfig {{ merge_strategy: {strategy}, fan_in_timeout: {timeout}, min_predecessors: {minimum} }})",
            escape_rust_string(runtime_name)
        ));
    }
    Ok(settings)
}

fn workflow_node_name(
    graph: &adk_studio_core::DeclarativeGraphSpec,
    id: uuid::Uuid,
) -> Result<&str, NativeTargetError> {
    graph
        .nodes
        .get(&id)
        .map(|node| node.runtime_name.as_str())
        .ok_or_else(|| {
            NativeTargetError::Unsupported(format!("workflow_node_reference_missing: `{id}`"))
        })
}

fn emit_workflow_target(
    graph: &adk_studio_core::DeclarativeGraphSpec,
    target: &WorkflowTarget,
) -> Result<String, NativeTargetError> {
    Ok(match target {
        WorkflowTarget::Node(id) => {
            format!(
                "\"{}\"",
                escape_rust_string(workflow_node_name(graph, *id)?)
            )
        }
        WorkflowTarget::End => "adk_graph::END".into(),
    })
}

fn emit_router(
    document: &StudioProjectDocument,
    router: &adk_studio_core::RouterSpec,
) -> Result<String, NativeTargetError> {
    Ok(match router {
        adk_studio_core::RouterSpec::StateField { field } => format!(
            "adk_graph::Router::by_field(\"{}\")",
            escape_rust_string(field)
        ),
        adk_studio_core::RouterSpec::BooleanField { field } => format!(
            "|state: &adk_graph::State| if state.get(\"{}\").and_then(Value::as_bool).unwrap_or(false) {{ \"true\".to_string() }} else {{ \"false\".to_string() }}",
            escape_rust_string(field)
        ),
        adk_studio_core::RouterSpec::ToolCallPresence { tool_id } => {
            let tool = document.tools.get(tool_id).ok_or_else(|| {
                NativeTargetError::Unsupported(format!(
                    "workflow_router_tool_missing: `{tool_id}`"
                ))
            })?;
            let tool_id = escape_rust_string(&tool_id.to_string());
            let tool_name = escape_rust_string(tool.key.as_str());
            format!(
                "|state: &adk_graph::State| {{ let present = state.get(\"messages\").and_then(Value::as_array).and_then(|messages| messages.last()).and_then(|message| message.get(\"tool_calls\")).and_then(Value::as_array).is_some_and(|calls| calls.iter().any(|call| call.get(\"tool_id\").and_then(Value::as_str) == Some(\"{tool_id}\") || call.get(\"name\").and_then(Value::as_str) == Some(\"{tool_name}\") || call.pointer(\"/function/name\").and_then(Value::as_str) == Some(\"{tool_name}\"))); if present {{ \"true\".to_string() }} else {{ \"false\".to_string() }} }}"
            )
        }
        adk_studio_core::RouterSpec::MaximumIterations { maximum } => format!(
            "|state: &adk_graph::State| if state.get(\"iteration\").and_then(Value::as_u64).unwrap_or(0) < {maximum}u64 {{ \"continue\".to_string() }} else {{ \"done\".to_string() }}"
        ),
        adk_studio_core::RouterSpec::ErrorPresence =>
            "|state: &adk_graph::State| if state.get(\"error\").is_some_and(|value| !value.is_null()) { \"true\".to_string() } else { \"false\".to_string() }".into(),
        adk_studio_core::RouterSpec::Expression { .. } => {
            return Err(NativeTargetError::Unsupported(
                "workflow_router_expression_unsupported: use a typed router mode".into(),
            ));
        }
        adk_studio_core::RouterSpec::Extension { .. } => {
            return Err(NativeTargetError::Unsupported(
                "workflow_router_extension_unsupported".into(),
            ));
        }
    })
}

fn emit_members(
    document: &StudioProjectDocument,
    members: &[RunnableRef],
    visiting: &mut BTreeSet<uuid::Uuid>,
) -> Result<String, NativeTargetError> {
    members
        .iter()
        .map(|member| emit_runnable(document, member, visiting))
        .collect::<Result<Vec<_>, _>>()
        .map(|members| members.join(","))
}

fn emit_runnable(
    document: &StudioProjectDocument,
    runnable: &RunnableRef,
    visiting: &mut BTreeSet<uuid::Uuid>,
) -> Result<String, NativeTargetError> {
    match runnable {
        RunnableRef::Agent(ComponentSourceRef::Local { component_id }) => {
            emit_agent(document, *component_id, visiting)
        }
        RunnableRef::Workflow(ComponentSourceRef::Local { component_id }) => {
            emit_workflow(document, *component_id, visiting)
        }
        RunnableRef::Team(ComponentSourceRef::Local { component_id }) => {
            emit_team(document, *component_id, visiting)
        }
        _ => Err(NativeTargetError::Unsupported(
            "runnable_package_resolution_unsupported: native generation requires a locked local component"
                .into(),
        )),
    }
}

/// A name ADK-Rust can bind a team member by: the text's letters and digits,
/// lower case, joined by underscores.
fn team_key(text: &str, fallback: &str) -> String {
    let mut key = String::new();
    for character in text.trim().chars() {
        if character.is_ascii_alphanumeric() {
            key.push(character.to_ascii_lowercase());
        } else if !key.ends_with('_') && !key.is_empty() {
            key.push('_');
        }
    }
    let key = key.trim_end_matches('_').to_string();
    if key.is_empty() { fallback.to_string() } else { key }
}

/// A supervisor team as an ADK-Rust `TeamSpec`, compiled over its members.
/// Each member is built under its team name, so the spec binds it; the
/// coordinator gets a tool per delegated member and can hand off to the rest.
/// Other topologies have no honest ADK-Rust team equivalent and are refused.
fn emit_team(
    document: &StudioProjectDocument,
    id: uuid::Uuid,
    visiting: &mut BTreeSet<uuid::Uuid>,
) -> Result<String, NativeTargetError> {
    if !visiting.insert(id) {
        return Err(NativeTargetError::Unsupported(format!(
            "team_definition_cycle: `{id}` is recursive"
        )));
    }
    let team = document.teams.get(&id).ok_or_else(|| {
        NativeTargetError::Unsupported(format!("team_reference_missing: `{id}`"))
    })?;
    let adk_studio_core::TeamTopologyDefinition::Supervisor { coordinator, .. } = &team.topology
    else {
        return Err(NativeTargetError::Unsupported(
            "team_topology_unsupported: only supervisor teams are built; use a Sequential or Parallel agent, or a workflow, for the others"
                .into(),
        ));
    };
    if !team.guardrails.is_empty() {
        return Err(NativeTargetError::Unsupported(
            "team_guardrails_unsupported: team guardrails are not built by the native emitter yet"
                .into(),
        ));
    }
    let root = team_key(&team.name, "team");
    let mut used = BTreeSet::from([root.clone()]);
    let mut names = BTreeMap::new();
    for member in team.members.values() {
        let base = team_key(&member.name, "member");
        let mut key = base.clone();
        let mut next = 2;
        while !used.insert(key.clone()) {
            key = format!("{base}_{next}");
            next += 1;
        }
        names.insert(member.id, key);
    }
    let name_of = |member: &uuid::Uuid| {
        names.get(member).cloned().ok_or_else(|| {
            NativeTargetError::Unsupported(format!("team_member_missing: `{member}`"))
        })
    };
    let mut agents = Vec::new();
    for member in team.members.values() {
        let RunnableRef::Agent(ComponentSourceRef::Local { component_id }) = &member.runnable
        else {
            return Err(NativeTargetError::Unsupported(format!(
                "team_member_unsupported: member `{}` must be one of the project's agents",
                member.name
            )));
        };
        let key = name_of(&member.id)?;
        agents.push(emit_agent_named(document, *component_id, visiting, Some(&key))?);
    }
    let members = team
        .members
        .keys()
        .map(|member| {
            Ok(format!(
                "adk_agent::TeamMemberSpec::new(\"{}\")",
                escape_rust_string(&name_of(member)?)
            ))
        })
        .collect::<Result<Vec<_>, NativeTargetError>>()?;
    let relationships = team
        .relationships
        .iter()
        .map(|relationship| {
            Ok(format!(
                "adk_agent::TeamRelationship::new(\"{}\", \"{}\", adk_agent::RelationshipKind::{})",
                escape_rust_string(&name_of(&relationship.from)?),
                escape_rust_string(&name_of(&relationship.to)?),
                match relationship.interaction {
                    adk_studio_core::TeamInteraction::Delegate => "Delegate",
                    adk_studio_core::TeamInteraction::Handoff => "Handoff",
                }
            ))
        })
        .collect::<Result<Vec<_>, NativeTargetError>>()?;
    let policy = &team.policy;
    let depth = policy.max_depth.max(1);
    let invocations = u64::from(policy.max_member_invocations.max(1));
    let spec = format!(
        "adk_agent::TeamSpec {{ name: \"{root}\".to_string(), description: \"{description}\".to_string(), coordinator: \"{coordinator}\".to_string(), members: vec![{members}], relationships: vec![{relationships}], policy: adk_agent::TeamPolicy {{ max_transfer_depth: {depth}, max_delegation_depth: {depth}, max_concurrent_delegations: {concurrency}, context: adk_agent::TeamContextPolicy::{context}, failure: adk_agent::TeamFailurePolicy::{failure}, budget: adk_agent::TeamBudget {{ max_delegations: Some({invocations}), max_handoffs: Some({invocations}), max_wall_time_ms: {wall}, ..Default::default() }}, ..Default::default() }} }}",
        root = escape_rust_string(&root),
        description = escape_rust_string(team.description.as_deref().unwrap_or_default()),
        coordinator = escape_rust_string(&name_of(coordinator)?),
        members = members.join(","),
        relationships = relationships.join(","),
        concurrency = policy.max_concurrency.max(1),
        context = match policy.history_visibility {
            adk_studio_core::TeamVisibilityPolicy::None => "Isolated",
            adk_studio_core::TeamVisibilityPolicy::ReadOnly
            | adk_studio_core::TeamVisibilityPolicy::Shared => "Shared",
        },
        failure = match policy.failure {
            adk_studio_core::TeamFailurePolicy::FailFast => "Propagate",
            adk_studio_core::TeamFailurePolicy::Continue
            | adk_studio_core::TeamFailurePolicy::PartialResult => "ReturnDelegateError",
        },
        wall = policy
            .deadline
            .map_or_else(|| "None".to_string(), |deadline| format!("Some({})", deadline.millis)),
    );
    visiting.remove(&id);
    Ok(format!(
        "Arc::new({spec}.compile(vec![{}])?) as Arc<dyn Agent>",
        agents.join(",")
    ))
}

fn ensure_sprint_seven_model_core(
    core: &adk_studio_core::ModelAgentCore,
) -> Result<(), NativeTargetError> {
    if !core.tools.is_empty()
        || !core.delegates.is_empty()
        || !core.plugins.is_empty()
        || !core.guardrails.input.is_empty()
        || !core.guardrails.output.is_empty()
    {
        return Err(NativeTargetError::Unsupported(
            "agent_integrations_unsupported: an agent takes its tools from MCP tool servers; single tools, delegates, plugins and guardrails are not built by the native emitter yet".into(),
        ));
    }
    ensure_provider(core.model.provider.as_str())
}

fn ensure_provider(provider: &str) -> Result<(), NativeTargetError> {
    if native_provider_supported(provider) {
        Ok(())
    } else {
        Err(NativeTargetError::Unsupported(format!(
            "model_provider_unsupported: `{provider}` is not available in the native target"
        )))
    }
}

fn static_instruction(binding: &InstructionBinding) -> Result<&str, NativeTargetError> {
    let InstructionBinding::Static(instruction) = binding else {
        return Err(NativeTargetError::Unsupported(
            "instruction_binding_unsupported: native Sprint 7 requires a static instruction".into(),
        ));
    };
    Ok(instruction)
}

fn emit_condition(condition: &ConditionSpec) -> Result<String, NativeTargetError> {
    let ConditionSpec::Expression { expression } = condition else {
        return Err(NativeTargetError::Unsupported(
            "condition_extension_unsupported: native Sprint 7 requires an expression".into(),
        ));
    };
    let (operator, left, right) = if let Some((left, right)) = expression.split_once("==") {
        ("==", left, right)
    } else if let Some((left, right)) = expression.split_once("!=") {
        ("!=", left, right)
    } else {
        return Err(NativeTargetError::Unsupported(
            "condition_expression_unsupported: use `state.<key> == <json>` or `state.<key> != <json>`"
                .into(),
        ));
    };
    let key = left
        .trim()
        .strip_prefix("state.")
        .filter(|key| {
            !key.is_empty()
                && key.chars().all(|character| {
                    character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '-')
                })
        })
        .ok_or_else(|| {
            NativeTargetError::Unsupported(
                "condition_expression_invalid: left side must be a state key".into(),
            )
        })?;
    let value: serde_json::Value = serde_json::from_str(right.trim()).map_err(|_| {
        NativeTargetError::Unsupported(
            "condition_expression_invalid: right side must be valid JSON".into(),
        )
    })?;
    let comparison = if operator == "==" { "==" } else { "!=" };
    Ok(format!(
        "|ctx: &dyn adk_core::InvocationContext| ctx.session().state().get(\"{}\").unwrap_or(Value::Null) {comparison} serde_json::from_str::<Value>(\"{}\").expect(\"validated condition literal\")",
        escape_rust_string(key),
        escape_rust_string(&serde_json::to_string(&value).expect("JSON value serializes")),
    ))
}

fn redact_build_error(stderr: &str) -> String {
    let mut lines = stderr.lines().take(40).collect::<Vec<_>>().join("\n");
    for variable in ["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GEMINI_API_KEY"] {
        if let Ok(secret) = std::env::var(variable)
            && !secret.is_empty()
        {
            lines = lines.replace(&secret, "[REDACTED]");
        }
    }
    lines
}

const TARGET_SOURCE: &str = r###"//! Generated from immutable ADK Studio snapshot __SNAPSHOT_CHECKSUM__.
use adk_core::{
    AdkIdentity, Agent, AppName, Content, Llm, LlmRequest, LlmResponseStream, Part,
    Result as AdkResult, SessionId, UsageMetadata, UserId,
};
use adk_managed::{ScriptedLlm, ScriptedToolCall, ScriptedTurn};
use adk_runner::Runner;
use adk_session::{CreateRequest, InMemorySessionService};
use adk_session::service::SessionService;
use serde_json::{Value, json};
use std::{collections::{HashMap, HashSet}, sync::Arc};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;
use tokio_stream::StreamExt;

const PROTOCOL: &str = "1.1";
const APP: &str = "__APP_NAME__";
const ENTRYPOINT_ID: &str = "__ENTRYPOINT_ID__";
const SNAPSHOT_ID: &str = "__SNAPSHOT_ID__";
const SNAPSHOT_CHECKSUM: &str = "__SNAPSHOT_CHECKSUM__";
const MANIFEST_CHECKSUM: &str = "__MANIFEST_CHECKSUM__";

struct DelayedScriptedLlm {
    inner: ScriptedLlm,
    delay: std::time::Duration,
    fail: bool,
    /// Tokens each scripted call reports, so a run budget can be exercised
    /// without a provider. Zero reports no usage, as ScriptedLlm does.
    tokens_per_call: i32,
}

#[async_trait::async_trait]
impl Llm for DelayedScriptedLlm {
    fn name(&self) -> &str {
        self.inner.name()
    }

    async fn generate_content(
        &self,
        request: LlmRequest,
        stream: bool,
    ) -> AdkResult<LlmResponseStream> {
        tokio::time::sleep(self.delay).await;
        if self.fail {
            return Err(adk_core::AdkError::model("scripted model failure"));
        }
        let responses = self.inner.generate_content(request, stream).await?;
        let tokens = self.tokens_per_call;
        if tokens <= 0 {
            return Ok(responses);
        }
        Ok(Box::pin(responses.map(move |response| {
            response.map(|mut response| {
                response.usage_metadata = Some(UsageMetadata {
                    total_token_count: tokens,
                    ..UsageMetadata::default()
                });
                response
            })
        })))
    }
}

fn build_model(provider: &str, model: &str, scripted_reply: &str, scripted: bool, codeact: bool) -> anyhow::Result<Arc<dyn Llm>> {
    if scripted {
        let scripted_reply = std::env::var("STUDIO_SCRIPTED_REPLY")
            .unwrap_or_else(|_| scripted_reply.to_string());
        let text = if codeact {
            format!("```python\n{{\"type\": \"final_result\", \"value\": {}}}\n```", serde_json::to_string(&scripted_reply)?)
        } else {
            scripted_reply
        };
        let turn = ScriptedTurn { text: Some(text), tool_calls: vec![] };
        // A fixture can ask for tool steps before the reply. The tool does not
        // exist, so each step is a model call, a "not found" result and another
        // model call: the boundary a steering message is delivered at.
        let tool_steps = std::env::var("STUDIO_SCRIPTED_TOOL_STEPS")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0)
            .min(64);
        let mut turns = (0..tool_steps)
            .map(|step| ScriptedTurn {
                text: None,
                tool_calls: vec![ScriptedToolCall {
                    name: "studio_scripted_step".into(),
                    input: json!({"step": step + 1}),
                    id: None,
                }],
            })
            .collect::<Vec<_>>();
        // A fixture can also name one real tool to call first, which is how a
        // tool server is exercised end to end without a provider.
        if let Some(call) = std::env::var("STUDIO_SCRIPTED_TOOL_CALL")
            .ok()
            .and_then(|value| serde_json::from_str::<Value>(&value).ok())
        {
            if let Some(name) = call["name"].as_str() {
                turns.insert(0, ScriptedTurn {
                    text: None,
                    tool_calls: vec![ScriptedToolCall {
                        name: name.into(),
                        input: if call["arguments"].is_object() { call["arguments"].clone() } else { json!({}) },
                        id: None,
                    }],
                });
            }
        }
        turns.extend(vec![turn; 128]);
        let delay = std::env::var("STUDIO_SCRIPTED_DELAY_MS")
            .ok()
            .and_then(|value| value.parse().ok())
            .map(std::time::Duration::from_millis)
            .unwrap_or_default();
        return Ok(Arc::new(DelayedScriptedLlm {
            inner: ScriptedLlm::new(model, turns),
            delay,
            fail: std::env::var("STUDIO_SCRIPTED_FAIL").is_ok_and(|value| value == "1"),
            tokens_per_call: std::env::var("STUDIO_SCRIPTED_TOKENS_PER_CALL")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(0),
        }));
    }
    // An endpoint of the person's own (a local server, a gateway), set with
    // the variable the provider's SDKs read. Studio checked it before launch.
    let base_url = |variable: &str| std::env::var(variable).ok().filter(|value| !value.trim().is_empty());
    match provider {
        "openai" => {
            let api_key = std::env::var("OPENAI_API_KEY")
                .map_err(|_| anyhow::anyhow!("OPENAI_API_KEY binding is required"))?;
            match base_url("OPENAI_BASE_URL") {
                // Chat Completions only: the endpoint speaks OpenAI's API,
                // which is not to say it has OpenAI's Responses API too.
                Some(url) => Ok(Arc::new(adk_model::OpenAIClient::compatible(api_key, url, model)?)),
                None => Ok(Arc::new(adk_model::OpenAIClient::new(
                    adk_model::OpenAIConfig::new(api_key, model),
                )?)),
            }
        }
        "gemini" => {
            let api_key = std::env::var("GEMINI_API_KEY")
                .or_else(|_| std::env::var("GOOGLE_API_KEY"))
                .map_err(|_| anyhow::anyhow!("GEMINI_API_KEY or GOOGLE_API_KEY binding is required"))?;
            Ok(Arc::new(adk_model::GeminiModel::new(api_key, model)?))
        }
        "anthropic" => {
            let api_key = std::env::var("ANTHROPIC_API_KEY")
                .map_err(|_| anyhow::anyhow!("ANTHROPIC_API_KEY binding is required"))?;
            let mut config = adk_model::anthropic::AnthropicConfig::new(api_key, model);
            if let Some(url) = base_url("ANTHROPIC_BASE_URL") {
                config = config.with_base_url(url);
            }
            Ok(Arc::new(adk_model::AnthropicClient::new(config)?))
        }
        other => anyhow::bail!("model_provider_unsupported: `{other}` is not available in the native target"),
    }
}

/// How long a tool server has to start and answer the MCP handshake.
const TOOL_SERVER_START_SECS: u64 = 30;
/// Host variables a tool server inherits: where programs and its files are.
const TOOL_SERVER_ENVIRONMENT: &[&str] = &[
    "PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "LC_ALL", "TMPDIR", "TEMP", "TMP",
    "SYSTEMROOT", "APPDATA", "LOCALAPPDATA", "USERPROFILE", "XDG_CACHE_HOME", "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
];

/// How Studio reaches one tool server.
enum StudioMcpTransport {
    /// A program started beside the target, spoken to over stdio.
    Local { command: String, arguments: Vec<String>, credentials: Vec<String> },
    /// A server reached over streamable HTTP. Header values come from
    /// credential slots: `(header, slot, prefix)`.
    Remote { url: String, headers: Vec<(String, String, String)> },
}

/// One MCP tool server, connected the first time an agent needs its tools.
///
/// Connecting lazily means a server that cannot be reached fails the turn that
/// needed it, with a message naming the server, instead of the whole target.
struct StudioMcpToolset {
    key: String,
    name: String,
    transport: StudioMcpTransport,
    server: tokio::sync::OnceCell<adk_tool::McpToolset>,
}

/// A credential slot's value, as the host passed it to this process.
fn credential_value(slot: &str) -> Option<(String, String)> {
    let variable = slot.to_ascii_uppercase().replace('-', "_");
    std::env::var(format!("ADK_BINDING_{variable}")).ok().map(|value| (variable, value))
}

impl StudioMcpToolset {
    async fn server(&self) -> AdkResult<&adk_tool::McpToolset> {
        self.server.get_or_try_init(|| async {
            match &self.transport {
                StudioMcpTransport::Local { command: program, arguments, credentials } => {
                    use adk_tool::mcp::rmcp::{ServiceExt, transport::TokioChildProcess};
                    let mut command = tokio::process::Command::new(program);
                    // The server gets what it needs to start and its own credentials,
                    // not the model keys this process holds.
                    command.args(arguments).env_clear();
                    for name in TOOL_SERVER_ENVIRONMENT {
                        if let Some(value) = std::env::var_os(name) {
                            command.env(name, value);
                        }
                    }
                    for credential in credentials {
                        if let Some((variable, value)) = credential_value(credential) {
                            command.env(variable, value);
                        }
                    }
                    let failed = |reason: String| adk_core::AdkError::tool(format!(
                        "tool_server_unavailable: the tool server \"{}\" could not be started with `{}`: {}",
                        self.name, program, reason
                    ));
                    let transport = TokioChildProcess::new(command).map_err(|error| failed(error.to_string()))?;
                    let client = tokio::time::timeout(
                        std::time::Duration::from_secs(TOOL_SERVER_START_SECS),
                        ().serve(transport),
                    )
                    .await
                    .map_err(|_| failed(format!("it did not answer within {TOOL_SERVER_START_SECS} seconds")))?
                    .map_err(|error| failed(error.to_string()))?;
                    Ok(adk_tool::McpToolset::new(client).with_name(self.key.clone()))
                }
                StudioMcpTransport::Remote { url, headers } => {
                    let failed = |reason: String| adk_core::AdkError::tool(format!(
                        "tool_server_unavailable: the remote tool server \"{}\" at {} could not be reached: {}",
                        self.name, url, reason
                    ));
                    let mut builder = adk_tool::mcp::McpHttpClientBuilder::new(url.clone())
                        .timeout(std::time::Duration::from_secs(TOOL_SERVER_START_SECS));
                    for (header, slot, prefix) in headers {
                        let (_, value) = credential_value(slot).ok_or_else(|| failed(format!(
                            "the credential `{slot}` for the header {header} is not set"
                        )))?;
                        builder = builder.header(header.clone(), format!("{prefix}{value}"));
                    }
                    let toolset = tokio::time::timeout(
                        std::time::Duration::from_secs(TOOL_SERVER_START_SECS),
                        builder.connect(),
                    )
                    .await
                    .map_err(|_| failed(format!("it did not answer within {TOOL_SERVER_START_SECS} seconds")))?
                    .map_err(|error| failed(error.to_string()))?;
                    Ok(toolset.with_name(self.key.clone()))
                }
            }
        }).await
    }
}

#[async_trait::async_trait]
impl adk_core::Toolset for StudioMcpToolset {
    fn name(&self) -> &str {
        &self.key
    }

    async fn tools(&self, ctx: Arc<dyn adk_core::ReadonlyContext>) -> AdkResult<Vec<Arc<dyn adk_core::Tool>>> {
        self.server().await?.tools(ctx).await
    }

    async fn close(&self) {
        if let Some(server) = self.server.get() {
            server.close().await;
        }
    }
}

fn tool_servers() -> &'static std::sync::Mutex<HashMap<String, Arc<StudioMcpToolset>>> {
    static SERVERS: std::sync::OnceLock<std::sync::Mutex<HashMap<String, Arc<StudioMcpToolset>>>> = std::sync::OnceLock::new();
    SERVERS.get_or_init(Default::default)
}

fn register_tool_server(key: &str, name: &str, transport: StudioMcpTransport) -> Arc<dyn adk_core::Toolset> {
    let mut servers = tool_servers().lock().expect("tool server registry");
    servers.entry(key.to_string()).or_insert_with(|| Arc::new(StudioMcpToolset {
        key: key.into(),
        name: name.into(),
        transport,
        server: tokio::sync::OnceCell::new(),
    })).clone()
}

/// The toolset for one authored local tool server. Agents that share a
/// server share one process.
fn studio_mcp(key: &str, name: &str, command: &str, arguments: &[&str], credentials: &[&str]) -> Arc<dyn adk_core::Toolset> {
    register_tool_server(key, name, StudioMcpTransport::Local {
        command: command.into(),
        arguments: arguments.iter().map(|value| value.to_string()).collect(),
        credentials: credentials.iter().map(|value| value.to_string()).collect(),
    })
}

/// The toolset for one authored remote tool server. Agents that share a
/// server share one connection.
fn studio_mcp_remote(key: &str, name: &str, url: &str, headers: &[(&str, &str, &str)]) -> Arc<dyn adk_core::Toolset> {
    register_tool_server(key, name, StudioMcpTransport::Remote {
        url: url.into(),
        headers: headers
            .iter()
            .map(|(header, slot, prefix)| (header.to_string(), slot.to_string(), prefix.to_string()))
            .collect(),
    })
}

/// The confirmation policy for an agent that asks before using some of its
/// tool servers: `(server key, tool names)`, where no names means every tool.
///
/// A server's tools are only known by asking it, so it is connected here,
/// while the agent is built. If that fails the agent asks before every tool:
/// a call is never let through because its server could not be listed.
async fn studio_confirmation(asking: &[(&str, &[&str])]) -> adk_core::ToolConfirmationPolicy {
    let mut names = std::collections::BTreeSet::new();
    for (key, tools) in asking {
        if !tools.is_empty() {
            names.extend(tools.iter().map(|tool| tool.to_string()));
            continue;
        }
        let server = tool_servers().lock().expect("tool server registry").get(*key).cloned();
        let Some(server) = server else {
            return adk_core::ToolConfirmationPolicy::Always;
        };
        let ctx: Arc<dyn adk_core::ReadonlyContext> = Arc::new(adk_tool::SimpleToolContext::new("studio"));
        match adk_core::Toolset::tools(server.as_ref(), ctx).await {
            Ok(listed) => names.extend(listed.iter().map(|tool| tool.name().to_string())),
            Err(_) => return adk_core::ToolConfirmationPolicy::Always,
        }
    }
    adk_core::ToolConfirmationPolicy::PerTool(names)
}

type Writer = Arc<Mutex<tokio::io::Stdout>>;
type Sequences = Arc<Mutex<HashMap<String, u64>>>;

/// A workflow's input, as the graph takes it, with its round count back at
/// zero: a loop with a round-count router counts each turn's rounds afresh.
#[allow(dead_code)]
fn studio_graph_input(ctx: &dyn adk_core::InvocationContext) -> adk_graph::State {
    let mut state = adk_graph::State::new();
    let text = adk_core::ReadonlyContext::user_content(ctx)
        .parts
        .iter()
        .filter_map(Part::text)
        .collect::<Vec<_>>()
        .join("\n");
    if !text.is_empty() {
        state.insert("input".to_string(), json!(text));
        state.insert("messages".to_string(), json!([{"role": "user", "content": text}]));
    }
    state.insert("session_id".to_string(), json!(adk_core::ReadonlyContext::session_id(ctx)));
    state.insert("iteration".to_string(), json!(0));
    state
}

/// What a workflow says when it finishes. Its agent steps' replies reached the
/// person as each step said them, so the workflow repeats none of them; text
/// a non-agent step left in `output` or `result` is said once, here.
#[allow(dead_code)]
fn studio_graph_output(state: &adk_graph::State) -> Vec<adk_core::Event> {
    let text = state
        .get("output")
        .and_then(Value::as_str)
        .or_else(|| state.get("result").and_then(Value::as_str))
        .filter(|text| !text.is_empty());
    let Some(text) = text else { return Vec::new() };
    let mut event = adk_core::Event::new("graph_output");
    event.set_content(Content::new("assistant").with_text(text));
    vec![event]
}

/// What an agent step leaves in the workflow's state: its replies, as the
/// graph's own agent node writes them, and its last reply under the step's
/// name, so a router can choose on what the step said.
#[allow(dead_code)]
fn studio_step_output(step: &str, events: &[adk_core::Event]) -> HashMap<String, Value> {
    let text_of = |content: &Content| -> String { content.parts.iter().filter_map(Part::text).collect() };
    let mut streamed: HashMap<(String, String), String> = HashMap::new();
    let mut messages = Vec::new();
    let mut last = None;
    for event in events {
        let key = (event.invocation_id.clone(), event.id.clone());
        if event.llm_response.partial {
            if let Some(content) = event.content() {
                streamed.entry(key).or_default().push_str(&text_of(content));
            }
            continue;
        }
        let chunks = streamed.remove(&key);
        let text = match event.content() {
            Some(content) => text_of(content),
            None => chunks.unwrap_or_default(),
        };
        if !text.is_empty() {
            messages.push(json!({"role": "assistant", "content": text}));
            last = Some(text);
        }
    }
    let mut updates = HashMap::new();
    if !messages.is_empty() {
        updates.insert("messages".to_string(), Value::Array(messages));
    }
    if let Some(text) = last {
        updates.insert(step.to_string(), Value::String(text.trim().to_string()));
    }
    updates
}

async fn write(writer: &Writer, value: Value) -> anyhow::Result<()> {
    let mut stdout = writer.lock().await;
    stdout.write_all(&serde_json::to_vec(&value)?).await?;
    stdout.write_all(b"\n").await?;
    stdout.flush().await?;
    Ok(())
}

async fn next_sequence(sequences: &Sequences, session_id: &str) -> anyhow::Result<u64> {
    let mut sequences = sequences.lock().await;
    let sequence = sequences.get_mut(session_id).ok_or_else(|| anyhow::anyhow!("unknown session"))?;
    *sequence += 1;
    Ok(*sequence)
}

fn process_event(request_id: &Value, event: &str, payload: Value) -> Value {
    json!({
        "protocol_version": PROTOCOL,
        "request_id": request_id,
        "session_id": null,
        "sequence": 0,
        "event": event,
        "payload": payload,
    })
}

fn session_event(session_id: &str, sequence: u64, event: &str, payload: Value) -> Value {
    json!({
        "protocol_version": PROTOCOL,
        "request_id": null,
        "session_id": session_id,
        "sequence": sequence,
        "event": event,
        "payload": payload,
    })
}

/// Tool calls waiting for a person, by session and call id. The sender wakes
/// the held call with the decision: allow or deny, and why not.
type Approvals = Arc<Mutex<HashMap<(String, String), tokio::sync::oneshot::Sender<(bool, Option<String>)>>>>;

/// How long a held tool call waits for a person before it is denied.
fn approval_wait() -> std::time::Duration {
    std::time::Duration::from_secs(
        std::env::var("STUDIO_APPROVAL_TIMEOUT_SECS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(1800),
    )
}

/// Asks the person at the other end of the protocol before a tool runs. The
/// turn stays alive while it waits: the call is reported as held, and the
/// host's `tool_decision` command resumes it.
#[derive(Debug)]
struct StudioApprovals {
    writer: Writer,
    sequences: Sequences,
    pending: Approvals,
    session_id: String,
}

#[async_trait::async_trait]
impl adk_core::ToolConfirmationHandler for StudioApprovals {
    async fn decide(
        &self,
        request: &adk_core::ToolConfirmationRequest,
    ) -> AdkResult<adk_core::ToolConfirmationDecision> {
        Ok(self.decide_approval(request).await?.decision)
    }

    async fn decide_approval(
        &self,
        request: &adk_core::ToolConfirmationRequest,
    ) -> AdkResult<adk_core::ToolApproval> {
        let call_id = request
            .function_call_id
            .clone()
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let key = (self.session_id.clone(), call_id.clone());
        let (decide, decided) = tokio::sync::oneshot::channel();
        self.pending.lock().await.insert(key.clone(), decide);
        let node = request
            .acting
            .as_ref()
            .and_then(|acting| serde_json::to_value(&acting.agent.id).ok())
            .and_then(|id| id.as_str().map(str::to_owned));
        if let Ok(sequence) = next_sequence(&self.sequences, &self.session_id).await {
            let _ = write(&self.writer, session_event(&self.session_id, sequence, "tool_approval", json!({
                "status": "requested", "call_id": call_id, "name": request.tool_name,
                "arguments": request.args, "node": node
            }))).await;
        }
        match tokio::time::timeout(approval_wait(), decided).await {
            Ok(Ok((true, _))) => Ok(adk_core::ToolApproval::approve()),
            Ok(Ok((false, reason))) => Ok(adk_core::ToolApproval::deny().with_message(
                reason.unwrap_or_else(|| "The person using this agent did not allow this tool call.".into()),
            )),
            _ => {
                self.pending.lock().await.remove(&key);
                let reason = "Nobody allowed or denied this tool call in time, so it was not run.";
                if let Ok(sequence) = next_sequence(&self.sequences, &self.session_id).await {
                    let _ = write(&self.writer, session_event(&self.session_id, sequence, "tool_approval", json!({
                        "status": "expired", "call_id": call_id, "reason": reason
                    }))).await;
                }
                Ok(adk_core::ToolApproval::deny().with_message(reason))
            }
        }
    }
}

async fn run_turn(
    runner: Arc<Runner>,
    writer: Writer,
    sequences: Sequences,
    approvals: Approvals,
    cancelled: Arc<Mutex<HashSet<String>>>,
    session_id: String,
    user_id: String,
    message: String,
    root_agent: String,
    requested: Option<Value>,
) -> anyhow::Result<()> {
    let result = async {
        let mut active_author = root_agent;
        let mut active_since = std::time::Instant::now();
        let sequence = next_sequence(&sequences, &session_id).await?;
        write(&writer, session_event(&session_id, sequence, "trace", json!({"value": {
            "type": "node_start", "node": active_author
        }}))).await?;
        // Every turn can hold a tool call for the person: whether one is held
        // is the agent's confirmation policy, set when the project was built.
        let mut config = runner.run_config().clone();
        config.tool_confirmation_handler = Some(Arc::new(StudioApprovals {
            writer: writer.clone(),
            sequences: sequences.clone(),
            pending: approvals.clone(),
            session_id: session_id.clone(),
        }));
        config.tool_confirmation_timeout = approval_wait() + std::time::Duration::from_secs(30);
        // A form the agent drew, sent by the person: the turn carries the call
        // the form's button names, as adk-surface delivers it. The agent holds
        // it for the person's decision, then runs it (or not) and answers.
        if let Some(requested) = &requested {
            let text = |key: &str| requested[key].as_str().unwrap_or_default().to_string();
            // The person at Studio is the run's own user: the host only
            // delivers a send it took from them, after checking it.
            config.request_context = Some(adk_core::RequestContext {
                user_id: user_id.clone(),
                scopes: Vec::new(),
                metadata: Default::default(),
            });
            config.requested_call = Some(adk_core::RequestedCall::new(
                text("tool"),
                requested["args"].clone(),
                adk_core::SubjectRef::human(user_id.clone()),
                adk_core::RequestedVia::form(text("surface_id"), requested["version"].as_u64().unwrap_or(0), text("action_id")),
            ));
        }
        let mut message = message;
        let mut replies_by_author = HashMap::<String, String>::new();
        let mut streamed_authors = HashSet::<String>::new();
        let mut last_reply_author: Option<String> = None;
        // Each model call reports its own total; the turn spends the sum. The
        // peak covers a provider that reports usage on partial events only.
        let mut turn_tokens = 0_u64;
        let mut peak_tokens = 0_u64;
        let mut pending_interrupt: Option<Value> = None;
        loop {
        let mut held_for_person: Option<adk_core::ToolConfirmationRequest> = None;
        // A pass carrying a form's call makes no model call: its text is the
        // framework's own word on the call. Shown only if the call was not
        // held; a held call is shown as the held call instead.
        let form_pass = config.requested_call.is_some();
        let mut form_pass_text: Vec<(String, String)> = Vec::new();
        let mut stream = runner.run_with_config(
            UserId::new(&user_id)?, SessionId::new(&session_id)?,
            Content::new("user").with_text(std::mem::take(&mut message)),
            Some(config.clone()),
        ).await?;
        while let Some(event) = stream.next().await {
            if cancelled.lock().await.contains(&session_id) {
                return Ok::<(), anyhow::Error>(());
            }
            let event = event?;
            if config.requested_call.is_some() {
                if let Some(request) = &event.actions.tool_confirmation {
                    held_for_person = Some(request.clone());
                }
            }
            // A steering message the agent took at a safe point. It is the
            // person's text, not a step of the agent, so it is reported as the
            // message's outcome and nothing else.
            if let Some(marker) = &event.actions.steering {
                let sequence = next_sequence(&sequences, &session_id).await?;
                write(&writer, session_event(&session_id, sequence, "steer", json!({
                    "status": "delivered", "steer_id": marker.steer_id
                }))).await?;
                continue;
            }
            if !event.author.is_empty() && event.author != active_author {
                let sequence = next_sequence(&sequences, &session_id).await?;
                write(&writer, session_event(&session_id, sequence, "trace", json!({"value": {
                    "type": "node_end", "node": active_author,
                    "duration_ms": active_since.elapsed().as_millis()
                }}))).await?;
                active_author = event.author.clone();
                active_since = std::time::Instant::now();
                let sequence = next_sequence(&sequences, &session_id).await?;
                write(&writer, session_event(&session_id, sequence, "trace", json!({"value": {
                    "type": "node_start", "node": active_author
                }}))).await?;
            }
            if let Some(usage) = &event.llm_response.usage_metadata {
                let total = u64::try_from(usage.total_token_count.max(0)).unwrap_or(0);
                peak_tokens = peak_tokens.max(total);
                if !event.llm_response.partial && total > 0 {
                    turn_tokens += total;
                    // Reported per model call so the host can hold a run to
                    // its token ceiling while the turn is still running.
                    let sequence = next_sequence(&sequences, &session_id).await?;
                    write(&writer, session_event(&session_id, sequence, "trace", json!({"value": {
                        "phase": "usage", "total_tokens": total, "turn_tokens": turn_tokens,
                        "node": event.author
                    }}))).await?;
                }
            }
            if !event.actions.state_delta.is_empty() {
                let sequence = next_sequence(&sequences, &session_id).await?;
                write(&writer, session_event(&session_id, sequence, "state_change", json!({
                    "delta": event.actions.state_delta, "node": event.author
                }))).await?;
            }
            for call in event.tool_calls() {
                let sequence = next_sequence(&sequences, &session_id).await?;
                write(&writer, session_event(&session_id, sequence, "tool_call", json!({
                    "name": call.name, "call_id": call.call_id, "arguments": call.args,
                    "node": event.author
                }))).await?;
            }
            for result in event.tool_results() {
                let sequence = next_sequence(&sequences, &session_id).await?;
                write(&writer, session_event(&session_id, sequence, "tool_result", json!({
                    "name": result.name, "call_id": result.call_id, "result": result.response,
                    "node": event.author
                }))).await?;
            }
            // A search the provider ran itself (web search) arrives as content
            // parts, not as a function call. It is reported as a tool step so
            // it shows wherever tool calls do, with each result's title and
            // address and none of the provider's encrypted page text.
            if !event.llm_response.partial {
                for part in event.llm_response.content.iter().flat_map(|content| content.parts.iter()) {
                    match part {
                        adk_core::Part::ServerToolCall { server_tool_call }
                            if server_tool_call.get("name").and_then(|name| name.as_str()).is_some() =>
                        {
                            let sequence = next_sequence(&sequences, &session_id).await?;
                            write(&writer, session_event(&session_id, sequence, "tool_call", json!({
                                "name": server_tool_call.get("name").and_then(|name| name.as_str()).unwrap_or_default(),
                                "call_id": server_tool_call.get("id").cloned().unwrap_or(serde_json::Value::Null),
                                "arguments": server_tool_call.get("input").cloned().unwrap_or(json!({})),
                                "node": event.author
                            }))).await?;
                        }
                        // Only a tool's result: the provider's other content
                        // (its raw message, kept for the next turn) is not a step.
                        adk_core::Part::ServerToolResponse { server_tool_response }
                            if server_tool_response
                                .get("type")
                                .and_then(|kind| kind.as_str())
                                .is_some_and(|kind| kind.ends_with("_tool_result")) =>
                        {
                            let found: Vec<serde_json::Value> = server_tool_response
                                .get("content")
                                .and_then(|content| content.as_array())
                                .map(|items| items.iter().filter_map(|item| {
                                    let url = item.get("url")?.as_str()?;
                                    Some(json!({ "title": item.get("title").cloned().unwrap_or(serde_json::Value::Null), "url": url }))
                                }).collect())
                                .unwrap_or_default();
                            let kind = server_tool_response.get("type").and_then(|kind| kind.as_str()).unwrap_or("web_search_tool_result");
                            let sequence = next_sequence(&sequences, &session_id).await?;
                            write(&writer, session_event(&session_id, sequence, "tool_result", json!({
                                "name": kind.strip_suffix("_tool_result").unwrap_or(kind),
                                "call_id": server_tool_response.get("tool_use_id").cloned().unwrap_or(serde_json::Value::Null),
                                "result": { "results": found },
                                "node": event.author
                            }))).await?;
                        }
                        _ => {}
                    }
                }
            }
            if let Some(pause) = adk_graph::interrupt::GraphInterruptPayload::from_event(&event) {
                pending_interrupt = Some(json!({
                    "interrupt_id": uuid::Uuid::new_v4(),
                    "node": pause.node.as_deref().unwrap_or(&event.author),
                    "message": pause.message.as_deref().unwrap_or("Execution is waiting for approval."),
                    "request": pause
                }));
            }
            // A streaming provider sends the text as partial events and then
            // once more, whole, in the event that closes the model call.
            // Text that was already streamed is not sent a second time.
            let repeats_stream = !event.llm_response.partial
                && streamed_authors.remove(&event.author);
            if let Some(content) = event.content() {
                for part in &content.parts {
                    match part {
                        Part::Text { .. } if repeats_stream => {}
                        Part::Text { text } if form_pass => {
                            form_pass_text.push((event.author.clone(), text.clone()));
                        }
                        Part::Text { text } => {
                            if event.llm_response.partial && !text.is_empty() {
                                streamed_authors.insert(event.author.clone());
                            }
                            replies_by_author
                                .entry(event.author.clone())
                                .or_default()
                                .push_str(text);
                            last_reply_author = Some(event.author.clone());
                            let sequence = next_sequence(&sequences, &session_id).await?;
                            write(&writer, session_event(&session_id, sequence, "output_chunk", json!({
                                "text": text, "node": event.author
                            }))).await?;
                        }
                        Part::Thinking { thinking, .. } if !thinking.is_empty() => {
                            let sequence = next_sequence(&sequences, &session_id).await?;
                            write(&writer, session_event(&session_id, sequence, "thinking", json!({
                                "text": thinking, "node": event.author
                            }))).await?;
                        }
                        _ => {}
                    }
                }
            }
            // Partial provider events are already represented by the compact
            // output_chunk/thinking events above. Repeating the complete ADK
            // event (including request metadata) for every token made one
            // short turn produce megabytes of duplicate timeline data.
            if !event.llm_response.partial {
                let sequence = next_sequence(&sequences, &session_id).await?;
                write(&writer, session_event(&session_id, sequence, "trace", json!({"value": event}))).await?;
            }
            if pending_interrupt.is_some() {
                break;
            }
        }
        // The press is the request, never the approval (adk-rust spec 3.3
        // §7.4 rule 5): the call a form asked for is held for the person, and
        // the turn goes on with their decision, keyed by the call's ID.
        let Some(request) = held_for_person else {
            for (author, text) in form_pass_text {
                replies_by_author.entry(author.clone()).or_default().push_str(&text);
                last_reply_author = Some(author.clone());
                let sequence = next_sequence(&sequences, &session_id).await?;
                write(&writer, session_event(&session_id, sequence, "output_chunk", json!({
                    "text": text, "node": author
                }))).await?;
            }
            break;
        };
        if pending_interrupt.is_some() || cancelled.lock().await.contains(&session_id) {
            break;
        }
        let asker = StudioApprovals {
            writer: writer.clone(),
            sequences: sequences.clone(),
            pending: approvals.clone(),
            session_id: session_id.clone(),
        };
        let approval = adk_core::ToolConfirmationHandler::decide_approval(&asker, &request).await?;
        config.requested_call = None;
        config.tool_confirmation_decisions.insert(
            request.function_call_id.clone().unwrap_or_default(),
            approval.decision,
        );
        }
        if cancelled.lock().await.contains(&session_id) {
            return Ok(());
        }
        let sequence = next_sequence(&sequences, &session_id).await?;
        write(&writer, session_event(&session_id, sequence, "trace", json!({"value": {
            "type": "node_end", "node": active_author,
            "duration_ms": active_since.elapsed().as_millis()
        }}))).await?;
        if let Some(interrupt) = pending_interrupt {
            let sequence = next_sequence(&sequences, &session_id).await?;
            write(&writer, session_event(&session_id, sequence, "interrupt", interrupt)).await?;
            return Ok(());
        }
        let sequence = next_sequence(&sequences, &session_id).await?;
        write(&writer, session_event(&session_id, sequence, "trace", json!({
            "value": {"phase": "turn_completed", "usage": {"total_tokens": turn_tokens.max(peak_tokens)}}
        }))).await?;
        // Composition agents expose intermediate member output as events. The
        // response a user sees is the last agent that actually produced text
        // (for a reviewed sequence, the Reviewer), while every earlier output
        // remains available in the timeline.
        let reply = last_reply_author
            .and_then(|author| replies_by_author.remove(&author))
            .unwrap_or_default();
        let sequence = next_sequence(&sequences, &session_id).await?;
        write(&writer, session_event(&session_id, sequence, "response", json!({"content": {"text": reply}}))).await?;
        let sequence = next_sequence(&sequences, &session_id).await?;
        write(&writer, session_event(&session_id, sequence, "completed", Value::Null)).await?;
        Ok(())
    }.await;
    if let Err(error) = result {
        let sequence = next_sequence(&sequences, &session_id).await?;
        write(&writer, session_event(&session_id, sequence, "failure", json!({
            "code": "target_turn_failed", "message": error.to_string(), "retryable": false
        }))).await?;
    }
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let scripted = std::env::var("STUDIO_SCRIPTED").is_ok_and(|value| value == "1");
    let agent: Arc<dyn Agent> = __ROOT_AGENT__;
    let root_agent = agent.name().to_string();
    let session_service: Arc<dyn SessionService> = Arc::new(InMemorySessionService::new());
    let runner = Arc::new(Runner::builder()
        .app_name(APP)
        .agent(agent)
        .session_service(session_service.clone())
        .build()?);
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let writer: Writer = Arc::new(Mutex::new(tokio::io::stdout()));
    let sequences: Sequences = Arc::new(Mutex::new(HashMap::new()));
    let cancelled = Arc::new(Mutex::new(HashSet::<String>::new()));
    let approvals: Approvals = Arc::new(Mutex::new(HashMap::new()));
    let mut identities = HashMap::<String, Value>::new();
    let mut interrupt_responses = HashMap::<String, String>::new();

    while let Some(line) = lines.next_line().await? {
        let command: Value = serde_json::from_str(&line)?;
        let request_id = &command["request_id"];
        if command["protocol_version"] != PROTOCOL {
            write(&writer, process_event(request_id, "failure", json!({
                "code": "target_protocol_version_unsupported",
                "message": "generated target requires protocol 1.1",
                "retryable": false
            }))).await?;
            continue;
        }
        match command["command"].as_str().unwrap_or_default() {
            "handshake" => write(&writer, process_event(request_id, "handshake", json!({
                "target_name": APP,
                "target_version": &SNAPSHOT_CHECKSUM[..12],
                "protocol_version": PROTOCOL,
                "capabilities": ["openai", "gemini", "anthropic", "streaming", "cancellation", "steering", "usage", "mcp_tools", "tool_approvals"]
            }))).await?,
            "describe_entrypoints" => write(&writer, process_event(request_id, "entrypoints", json!({
                "entrypoints": [{
                    "id": ENTRYPOINT_ID,
                    "key": "__ENTRYPOINT_KEY__",
                    "name": "__ENTRYPOINT_NAME__",
                    "manifest_checksum": MANIFEST_CHECKSUM
                }]
            }))).await?,
            "start_session" => {
                let identity = command["payload"].clone();
                let session_id = identity["session_id"].as_str().unwrap_or_default();
                if identity["snapshot_id"] != SNAPSHOT_ID
                    || identity["snapshot_checksum"] != SNAPSHOT_CHECKSUM
                    || identity["entrypoint_id"] != ENTRYPOINT_ID
                    || identity["entrypoint_manifest_checksum"] != MANIFEST_CHECKSUM
                {
                    write(&writer, process_event(request_id, "failure", json!({
                        "code": "target_session_identity_mismatch",
                        "message": "session identity does not match generated snapshot",
                        "retryable": false
                    }))).await?;
                    continue;
                }
                let user_id = identity["user_id"].as_str().unwrap_or_default();
                session_service.create(CreateRequest {
                    app_name: APP.into(), user_id: user_id.into(),
                    session_id: Some(session_id.into()), state: HashMap::new(),
                }).await?;
                sequences.lock().await.insert(session_id.into(), 1);
                identities.insert(session_id.into(), identity.clone());
                let mut event = session_event(session_id, 1, "session_started", json!({"identity": identity}));
                event["request_id"] = request_id.clone();
                write(&writer, event).await?;
            }
            "input" => {
                let payload = &command["payload"];
                let session_id = payload["session_id"].as_str().unwrap_or_default().to_string();
                let identity = identities.get(&session_id).ok_or_else(|| anyhow::anyhow!("unknown session"))?;
                let user_id = identity["user_id"].as_str().unwrap_or_default().to_string();
                let message = payload["content"]["text"].as_str().unwrap_or_default().to_string();
                let requested = payload.get("requested_call").filter(|call| !call.is_null()).cloned();
                cancelled.lock().await.remove(&session_id);
                tokio::spawn(run_turn(
                    runner.clone(), writer.clone(), sequences.clone(), approvals.clone(), cancelled.clone(),
                    session_id, user_id, message, root_agent.clone(), requested,
                ));
            }
            "remember" => {
                // Earlier turns of a conversation this session continues: added
                // to the session as they happened, so the agent knows them.
                let payload = &command["payload"];
                let session_id = payload["session_id"].as_str().unwrap_or_default().to_string();
                let mut count = 0;
                for turn in payload["turns"].as_array().into_iter().flatten() {
                    for (author, role, key) in [("user", "user", "said"), (root_agent.as_str(), "model", "replied")] {
                        let text = turn[key].as_str().unwrap_or_default();
                        if text.trim().is_empty() {
                            continue;
                        }
                        let mut event = adk_core::Event::new("studio-remembered");
                        event.author = author.to_string();
                        event.llm_response.content = Some(adk_core::Content::new(role).with_text(text));
                        session_service.append_event(&session_id, event).await?;
                    }
                    count += 1;
                }
                let sequence = next_sequence(&sequences, &session_id).await?;
                let mut event = session_event(&session_id, sequence, "trace", json!({"value": {"phase": "remembered", "count": count}}));
                event["request_id"] = request_id.clone();
                write(&writer, event).await?;
            }
            "cancel" => {
                let payload = &command["payload"];
                let session_id = payload["session_id"].as_str().unwrap_or_default();
                cancelled.lock().await.insert(session_id.into());
                runner.interrupt_identity(APP, identities[session_id]["user_id"].as_str().unwrap_or_default(), session_id);
                let sequence = next_sequence(&sequences, session_id).await?;
                write(&writer, session_event(session_id, sequence, "cancelled", json!({"reason": payload["reason"]}))).await?;
            }
            "interrupt_response" => {
                let payload = &command["payload"];
                let session_id = payload["session_id"].as_str().unwrap_or_default();
                let response = payload["response"]["text"].as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| payload["response"].to_string());
                interrupt_responses.insert(session_id.to_string(), response);
                let sequence = next_sequence(&sequences, session_id).await?;
                write(&writer, session_event(session_id, sequence, "trace", json!({"value": {
                    "phase": "interrupt_response", "interrupt_id": payload["interrupt_id"],
                    "response": payload["response"]
                }}))).await?;
            }
            "resume" => {
                let payload = &command["payload"];
                let session_id = payload["session_id"].as_str().unwrap_or_default().to_string();
                let identity = identities.get(&session_id).ok_or_else(|| anyhow::anyhow!("unknown session"))?;
                let user_id = identity["user_id"].as_str().unwrap_or_default().to_string();
                let message = interrupt_responses.remove(&session_id).unwrap_or_default();
                cancelled.lock().await.remove(&session_id);
                let sequence = next_sequence(&sequences, &session_id).await?;
                write(&writer, session_event(&session_id, sequence, "resumed", json!({"checkpoint_id": payload["checkpoint_id"]}))).await?;
                tokio::spawn(run_turn(
                    runner.clone(), writer.clone(), sequences.clone(), approvals.clone(), cancelled.clone(),
                    session_id, user_id, message, root_agent.clone(), None,
                ));
            }
            "tool_decision" => {
                let payload = &command["payload"];
                let session_id = payload["session_id"].as_str().unwrap_or_default().to_string();
                let call_id = payload["call_id"].as_str().unwrap_or_default().to_string();
                let allow = payload["allow"].as_bool().unwrap_or(false);
                let reason = payload["reason"].as_str().map(str::to_owned);
                let held = approvals.lock().await.remove(&(session_id.clone(), call_id.clone()));
                // A held call whose turn was cancelled has nobody listening.
                let taken = held.is_some_and(|decide| decide.send((allow, reason.clone())).is_ok());
                if taken {
                    let sequence = next_sequence(&sequences, &session_id).await?;
                    let mut event = session_event(&session_id, sequence, "tool_approval", json!({
                        "status": if allow { "allowed" } else { "denied" },
                        "call_id": call_id, "reason": reason
                    }));
                    event["request_id"] = request_id.clone();
                    write(&writer, event).await?;
                } else {
                    write(&writer, process_event(request_id, "tool_approval", json!({
                        "status": "unknown", "call_id": call_id,
                        "reason": "no tool call with this id is being held"
                    }))).await?;
                }
            }
            "steer" => {
                let payload = &command["payload"];
                let session_id = payload["session_id"].as_str().unwrap_or_default().to_string();
                let Some(identity) = identities.get(&session_id) else {
                    write(&writer, process_event(request_id, "failure", json!({
                        "code": "target_session_missing",
                        "message": "steer names a session this target did not start",
                        "retryable": false
                    }))).await?;
                    continue;
                };
                let user_id = identity["user_id"].as_str().unwrap_or_default();
                let text = payload["text"].as_str().unwrap_or_default();
                // The runner is the authority on whether a turn is in flight:
                // it queues the message on that run's inbox or refuses it.
                let queued = match (AppName::new(APP), UserId::new(user_id), SessionId::new(&session_id)) {
                    (Ok(app), Ok(user), Ok(session)) => runner
                        .steer(&AdkIdentity::new(app, user, session), Content::new("user").with_text(text))
                        .await
                        .map_err(|error| (error.code, error.to_string())),
                    _ => Err(("target_session_identity_invalid", "session identity is not addressable".to_string())),
                };
                let sequence = next_sequence(&sequences, &session_id).await?;
                let mut event = match queued {
                    Ok(receipt) => {
                        let steer_id = receipt.steer_id().to_string();
                        let accepted = session_event(&session_id, sequence, "steer", json!({
                            "status": "accepted", "steer_id": steer_id
                        }));
                        let (writer, sequences, session_id, returned_id) =
                            (writer.clone(), sequences.clone(), session_id.clone(), steer_id);
                        // Delivery is reported by the turn when the agent takes
                        // the message. A turn that ends first hands it back.
                        tokio::spawn(async move {
                            if let Ok(adk_core::SteerOutcome::Returned(_)) = receipt.outcome().await {
                                if let Ok(sequence) = next_sequence(&sequences, &session_id).await {
                                    let _ = write(&writer, session_event(&session_id, sequence, "steer", json!({
                                        "status": "returned", "steer_id": returned_id,
                                        "message": "steer_returned_no_safe_point: the turn ended before its next model call, so the message was not used"
                                    }))).await;
                                }
                            }
                        });
                        accepted
                    }
                    Err((code, _)) if code == adk_core::STEER_NO_ACTIVE_RUN_CODE => {
                        session_event(&session_id, sequence, "steer", json!({"status": "no_active_turn"}))
                    }
                    Err((_, message)) => {
                        session_event(&session_id, sequence, "steer", json!({
                            "status": "rejected", "message": message
                        }))
                    }
                };
                event["request_id"] = request_id.clone();
                write(&writer, event).await?;
            }
            "health" => write(&writer, process_event(request_id, "health", json!({"healthy": true}))).await?,
            "shutdown" => {
                for (session_id, identity) in &identities {
                    cancelled.lock().await.insert(session_id.clone());
                    runner.interrupt_identity(APP, identity["user_id"].as_str().unwrap_or_default(), session_id);
                }
                write(&writer, process_event(request_id, "shutdown", Value::Null)).await?;
                break;
            }
            other => write(&writer, process_event(request_id, "failure", json!({
                "code": "target_protocol_command_unknown",
                "message": format!("unknown command {other}"),
                "retryable": false
            }))).await?,
        }
    }
    Ok(())
}
"###;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_manifest_has_no_credential_value() {
        let manifest = cargo_toml("studio_generated_target_test", Seed::Base);
        assert!(!manifest.contains("sk-"));
        assert!(manifest.contains("adk-agent = { version = \"=3.0.0\""));
        assert!(manifest.contains("adk-codeact-monty = \"=3.0.0\""));
    }

    fn document_with_a_tool_server(
        spec: adk_studio_core::ToolsetSpec,
    ) -> (StudioProjectDocument, uuid::Uuid) {
        let project_id = uuid::Uuid::from_u128(1);
        let agent_id = uuid::Uuid::from_u128(2);
        let toolset_id = uuid::Uuid::from_u128(3);
        let mut agent: adk_studio_core::AuthoringAgent = adk_studio_core::AuthoringLlmAgent {
            id: agent_id,
            name: "Support".into(),
            description: String::new(),
            provider: "anthropic".into(),
            model: "claude-opus-5-5".into(),
            instruction: "Help.".into(),
            temperature: None,
            max_output_tokens: None,
            x: 0.0,
            y: 0.0,
        }
        .into();
        agent.toolsets = vec![toolset_id];
        let mut bundle = adk_studio_core::CanonicalAuthoringProject::blank(project_id, "Tools");
        adk_studio_core::CanonicalAuthoringProject {
            schema_version: "1.0".into(),
            project_id,
            name: "Tools".into(),
            description: String::new(),
            agents: vec![agent],
            entrypoints: vec![],
            toolsets: vec![adk_studio_core::AuthoringToolset {
                id: toolset_id,
                key: "orders".into(),
                name: "Orders \"db\"".into(),
                command: "npx".into(),
                arguments: vec!["-y".into(), "@acme/orders".into()],
                credentials: vec!["orders_token".into()],
                url: None,
                headers: vec![],
                builtin: None,
            }],
            tests: None,
            workflows: Vec::new(),
            teams: Vec::new(),
        }
        .apply_to(&mut bundle)
        .unwrap();
        bundle.project.toolsets.get_mut(&toolset_id).unwrap().spec = spec;
        (bundle.project, agent_id)
    }

    #[test]
    fn an_mcp_tool_server_is_emitted_with_slot_names_and_no_values() {
        let (document, agent_id) = document_with_a_tool_server(adk_studio_core::ToolsetSpec::Mcp {
            command: "npx".into(),
            arguments: vec!["-y".into(), "@acme/orders".into()],
            credentials: vec![adk_studio_core::CredentialRequirementRef {
                key: adk_studio_core::StableKey::new("orders_token").unwrap(),
            }],
        });
        let emitted = emit_agent(&document, agent_id, &mut BTreeSet::new()).unwrap();
        assert!(
            emitted.contains(
                r#".toolset(studio_mcp("orders", "Orders \"db\"", "npx", &["-y", "@acme/orders"], &["orders_token"]))"#
            ),
            "{emitted}"
        );
        // A server that cannot start must fail the turn, not vanish.
        assert!(emitted.contains(".strict_toolsets(true)"));
        // The generated project can build it.
        assert!(
            cargo_toml("x", Seed::Base).contains("adk-tool = { version = \"=3.0.0\", features = [\"mcp\", \"http-transport\"] }")
        );
        assert!(SEED_LOCKFILE.contains("name = \"rmcp\""));
    }

    #[test]
    fn a_remote_tool_server_is_emitted_with_its_url_and_header_slots() {
        let (document, agent_id) = document_with_a_tool_server(adk_studio_core::ToolsetSpec::McpRemote {
            url: "https://mcp.example.com/v1".into(),
            headers: vec![adk_studio_core::McpHeader {
                name: "Authorization".into(),
                credential: adk_studio_core::CredentialRequirementRef {
                    key: adk_studio_core::StableKey::new("orders_token").unwrap(),
                },
                prefix: "Bearer ".into(),
            }],
        });
        let emitted = emit_agent(&document, agent_id, &mut BTreeSet::new()).unwrap();
        assert!(
            emitted.contains(
                r#".toolset(studio_mcp_remote("orders", "Orders \"db\"", "https://mcp.example.com/v1", &[("Authorization", "orders_token", "Bearer ")]))"#
            ),
            "{emitted}"
        );
        assert!(emitted.contains(".strict_toolsets(true)"));
        assert!(SEED_LOCKFILE.contains("name = \"sse-stream\""), "the seed resolves the HTTP transport");
    }

    fn model_core(document: &mut StudioProjectDocument, agent_id: uuid::Uuid) -> &mut ModelAgentCore {
        match &mut document.agents.get_mut(&agent_id).unwrap().spec {
            AgentSpec::Llm(spec) => &mut spec.core,
            _ => unreachable!("the fixture is an LLM agent"),
        }
    }

    #[test]
    fn asking_before_one_server_emits_a_policy_built_from_its_tool_names() {
        let (mut document, agent_id) = document_with_a_tool_server(adk_studio_core::ToolsetSpec::Mcp {
            command: "npx".into(),
            arguments: vec![],
            credentials: vec![],
        });
        model_core(&mut document, agent_id).toolsets[0].confirmation =
            adk_studio_core::ToolsetConfirmation::All;
        let emitted = emit_agent(&document, agent_id, &mut BTreeSet::new()).unwrap();
        assert!(
            emitted.contains(r#".tool_confirmation_policy(studio_confirmation(&[("orders", &[] as &[&str])]).await)"#),
            "{emitted}"
        );
        model_core(&mut document, agent_id).toolsets[0].confirmation =
            adk_studio_core::ToolsetConfirmation::Tools(["refund".to_string()].into_iter().collect());
        let emitted = emit_agent(&document, agent_id, &mut BTreeSet::new()).unwrap();
        assert!(
            emitted.contains(r#"studio_confirmation(&[("orders", &["refund"] as &[&str])]).await"#),
            "{emitted}"
        );
        // Asking before every tool covers it already: no second policy.
        model_core(&mut document, agent_id).tool_reliability.confirmation = ConfirmationPolicy::Always;
        let emitted = emit_agent(&document, agent_id, &mut BTreeSet::new()).unwrap();
        assert!(!emitted.contains("studio_confirmation"), "{emitted}");
        assert!(emitted.contains("ToolConfirmationPolicy::Always"));
    }

    #[test]
    fn other_toolset_kinds_are_refused_by_name() {
        let (document, agent_id) =
            document_with_a_tool_server(adk_studio_core::ToolsetSpec::Static { tools: vec![] });
        let error = emit_agent(&document, agent_id, &mut BTreeSet::new()).unwrap_err();
        assert!(
            error.to_string().contains("toolset_kind_unsupported"),
            "{error}"
        );
    }

    /// A value shaped like a token is emitted as that value, not expanded as
    /// the token: the template is read once.
    #[test]
    fn a_value_shaped_like_a_token_is_never_expanded() {
        let rendered = render_template(
            "name = \"__APP_NAME__\"; let agent = __ROOT_AGENT__;",
            &[
                ("__APP_NAME__", "__ROOT_AGENT__"),
                ("__ROOT_AGENT__", "build_agent()"),
            ],
        );
        assert_eq!(
            rendered,
            "name = \"__ROOT_AGENT__\"; let agent = build_agent();"
        );
        // Underscores that are not a known token pass through unchanged.
        assert_eq!(
            render_template("a __ b __x__ c __Y__", &[("__X__", "no")]),
            "a __ b __x__ c __Y__"
        );
    }

    #[test]
    fn template_tokens_are_recognised_precisely() {
        assert_eq!(
            template_token_in("call __ROOT_AGENT__ now"),
            Some("__ROOT_AGENT__")
        );
        assert_eq!(template_token_in("__A1__"), Some("__A1__"));
        assert_eq!(template_token_in("__init__"), None);
        assert_eq!(template_token_in("____"), None);
        assert_eq!(template_token_in("__OPEN"), None);
        assert_eq!(template_token_in("plain text"), None);
    }

    /// Belt and braces: a project whose name is a token name is refused
    /// before any source is emitted, and the error says where the value is.
    #[test]
    fn a_project_named_like_a_token_is_refused_with_its_path() {
        let bundle = adk_studio_core::CanonicalAuthoringProject::blank(
            uuid::Uuid::now_v7(),
            "__ROOT_AGENT__",
        );
        let error = reject_template_tokens(&bundle.project).expect_err("token-shaped name");
        let message = error.to_string();
        assert!(message.contains("template_token_in_value"), "{message}");
        assert!(message.contains("`__ROOT_AGENT__`"), "{message}");
        assert!(message.contains("at $.name"), "{message}");

        let clean =
            adk_studio_core::CanonicalAuthoringProject::blank(uuid::Uuid::now_v7(), "Support desk");
        reject_template_tokens(&clean.project).expect("an ordinary name");
    }

    /// The generated lockfile is the seed's graph with only the root renamed
    /// and moved to its sorted place, so `cargo build --locked` accepts it.
    #[test]
    fn the_generated_lockfile_is_the_seed_graph_under_the_generated_name() {
        let name = "studio_generated_target_0123456789abcdef";
        let lockfile = cargo_lock(name, Seed::Base).expect("seed lockfile has a root");
        let names = |text: &str| {
            text.split(LOCK_PACKAGE_HEADER)
                .skip(1)
                .map(|package| {
                    package
                        .strip_prefix("name = \"")
                        .and_then(|rest| rest.split('"').next())
                        .unwrap()
                        .to_owned()
                })
                .collect::<Vec<_>>()
        };
        let generated = names(&lockfile);
        let seed = names(SEED_LOCKFILE);
        assert_eq!(generated.len(), seed.len());
        assert!(generated.iter().any(|package| package == name));
        assert!(!lockfile.contains("studio-builder-seed"));
        let mut sorted = generated.clone();
        sorted.sort();
        assert_eq!(generated, sorted, "cargo keeps packages sorted by name");
        assert!(lockfile.contains(&format!("name = \"{name}\"\nversion = \"0.1.0\"\n")));
        // Every dependency entry other than the root is untouched.
        let without_root = |text: &str, root: &str| {
            text.split(LOCK_PACKAGE_HEADER)
                .filter(|package| !package.starts_with(&format!("name = \"{root}\"")))
                .map(str::to_owned)
                .collect::<std::collections::BTreeSet<_>>()
        };
        assert_eq!(
            without_root(&lockfile, name),
            without_root(SEED_LOCKFILE, "studio-builder-seed")
        );
    }

    #[test]
    fn cache_identity_includes_the_entrypoint_manifest() {
        let snapshot_id = uuid::Uuid::now_v7();
        let snapshot = adk_studio_core::Sha256Digest::new("1".repeat(64)).unwrap();
        let first = adk_studio_core::Sha256Digest::new("2".repeat(64)).unwrap();
        let second = adk_studio_core::Sha256Digest::new("3".repeat(64)).unwrap();

        assert_ne!(
            native_build_cache_key(snapshot_id, &snapshot, &first),
            native_build_cache_key(snapshot_id, &snapshot, &second)
        );
        assert!(native_build_cache_key(snapshot_id, &snapshot, &first).contains(first.as_str()));
    }

    #[test]
    fn cache_identity_changes_with_what_the_target_is_compiled_against() {
        let locks = ["lock one", "lock two"];
        let at = |revision: &str| fingerprint_of(&locks, &[revision.to_string(), "ui@1".into()]);
        assert_eq!(at("adk@1+clean"), at("adk@1+clean"));
        // Moving the pin, or editing the checkout, is another build.
        assert_ne!(at("adk@1+clean"), at("adk@2+clean"));
        assert_ne!(at("adk@1+clean"), at("adk@1+edited"));
        // So are new seed locks.
        assert_ne!(
            fingerprint_of(&["lock one", "lock two"], &[]),
            fingerprint_of(&["lock one", "lock three"], &[])
        );
        // Parts cannot run into one another.
        assert_ne!(fingerprint_of(&["ab", "c"], &[]), fingerprint_of(&["a", "bc"], &[]));
        assert!(native_build_cache_key(
            uuid::Uuid::now_v7(),
            &adk_studio_core::Sha256Digest::new("1".repeat(64)).unwrap(),
            &adk_studio_core::Sha256Digest::new("2".repeat(64)).unwrap(),
        )
        .starts_with(dependency_fingerprint()));
    }

    #[test]
    fn cache_identity_includes_the_snapshot_artifact_id() {
        let checksum = adk_studio_core::Sha256Digest::new("1".repeat(64)).unwrap();
        let manifest = adk_studio_core::Sha256Digest::new("2".repeat(64)).unwrap();

        assert_ne!(
            native_build_cache_key(uuid::Uuid::now_v7(), &checksum, &manifest),
            native_build_cache_key(uuid::Uuid::now_v7(), &checksum, &manifest)
        );
    }

    #[test]
    fn native_target_capability_report_matches_emitter_blockers() {
        let emitter = include_str!("native_target.rs");
        let resolver = include_str!("../../adk-studio-core/src/snapshot.rs");
        let report = crate::target_capabilities::native_target_capability_report();
        for blocker in report
            .capabilities
            .iter()
            .filter_map(|row| row.blocker_code)
        {
            assert!(
                emitter.contains(blocker) || resolver.contains(blocker),
                "capability blocker `{blocker}` has no checked-in enforcement path"
            );
        }
        assert!(crate::target_capabilities::report_covers_resolver_support());
    }

    #[test]
    fn canonical_action_sub_modes_are_supported_or_blocked_explicitly() {
        let node = adk_studio_core::WorkflowNode {
            id: uuid::Uuid::from_u128(1),
            runtime_name: adk_studio_core::StableKey::new("action_step").unwrap(),
            name: "Action step".into(),
            spec: adk_studio_core::WorkflowNodeSpec::Passthrough,
            graph_policy: adk_studio_core::NodeGraphPolicy::default(),
            ports: adk_studio_core::NodePortContract::default(),
            annotations: std::collections::BTreeMap::new(),
        };
        let config = adk_studio_core::ActionConfig::default();
        for action in [
            adk_studio_core::ActionSpec::Trigger(config.clone()),
            adk_studio_core::ActionSpec::Set(config.clone()),
            adk_studio_core::ActionSpec::Transform(config.clone()),
            adk_studio_core::ActionSpec::Switch(config.clone()),
            adk_studio_core::ActionSpec::Loop(config.clone()),
            adk_studio_core::ActionSpec::Merge(config.clone()),
            adk_studio_core::ActionSpec::Wait(config.clone()),
        ] {
            emit_action_document(&node, &action).expect("provider-free action must emit");
        }
        for (action, code) in [
            (
                adk_studio_core::ActionSpec::Http(config.clone()),
                "workflow_action_network_policy_required",
            ),
            (
                adk_studio_core::ActionSpec::Code(config.clone()),
                "workflow_action_sandbox_required",
            ),
            (
                adk_studio_core::ActionSpec::Database(config.clone()),
                "workflow_action_database_binding_required",
            ),
            (
                adk_studio_core::ActionSpec::File(config),
                "workflow_action_filesystem_policy_required",
            ),
        ] {
            assert!(
                emit_action_document(&node, &action)
                    .unwrap_err()
                    .to_string()
                    .contains(code)
            );
        }
    }

    #[test]
    fn tool_call_router_preserves_the_authored_tool_identity() {
        let mut document = StudioProjectDocument::new(uuid::Uuid::from_u128(1), "router");
        let tool_id = uuid::Uuid::from_u128(30);
        document.tools.insert(
            tool_id,
            adk_studio_core::ToolDefinition {
                id: tool_id,
                key: adk_studio_core::StableKey::new("lookup_customer").unwrap(),
                name: "Lookup customer".into(),
                description: String::new(),
                input_schema: serde_json::json!({"type": "object"}),
                output_schema: None,
                spec: adk_studio_core::ToolSpec::Builtin {
                    adapter: adk_studio_core::StableKey::new("lookup_customer").unwrap(),
                    config: std::collections::BTreeMap::new(),
                },
                credential_requirements: Vec::new(),
                annotations: std::collections::BTreeMap::new(),
            },
        );
        let emitted = emit_router(
            &document,
            &adk_studio_core::RouterSpec::ToolCallPresence { tool_id },
        )
        .unwrap();
        assert!(emitted.contains(&tool_id.to_string()));
        assert!(emitted.contains("lookup_customer"));
        assert!(emitted.contains("/function/name"));
    }
}

#[cfg(test)]
mod seed_copy_tests {
    /// The crate builds from `seeds/`, the regeneration script writes the
    /// seed folders: the two must say the same. Skipped outside the
    /// repository, where only `seeds/` is published.
    #[test]
    fn the_packaged_seed_locks_match_the_seed_folders() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for (folder, copy) in [("builder-seed", super::SEED_LOCKFILE), ("builder-seed-genui", super::SEED_LOCKFILE_GENUI)] {
            let Ok(source) = std::fs::read_to_string(root.join(folder).join("Cargo.lock")) else {
                continue;
            };
            assert!(
                source == copy,
                "{folder}/Cargo.lock differs from its copy in seeds/: run scripts/regenerate-seed-locks.sh"
            );
        }
    }
}
