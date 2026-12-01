//! Does the generated project actually run?
//!
//! `tests/compile.rs` proves the output builds, which it did even while `main`
//! constructed the whole hierarchy and then dropped the `Runner` — so it
//! compiled, exited 0, and served nothing. Compiling is not running, and this
//! is the difference.
//!
//! Invokes cargo and calls a real provider:
//! `cargo test -p adk-studio --test run -- --ignored --nocapture`

use adk_studio::codegen::generate;
use adk_studio::schema::*;
use std::io::Write;
use std::process::{Command, Stdio};

/// One agent, one short turn — the cheapest thing that still proves a real
/// provider was reached.
fn one_agent(provider: Provider, model: &str) -> ProjectSchema {
    let mut p = ProjectSchema::new("run probe");
    p.provider = provider;
    let wf = p.workflows.get_mut("main").expect("default workflow");
    let node = wf
        .nodes
        .iter_mut()
        .find(|n| matches!(n.kind, NodeKind::Agent { .. }))
        .expect("default agent");
    node.kind = NodeKind::Agent {
        model: model.into(),
        instruction: "Reply with exactly: ok".into(),
        tools: vec![],
    };
    p
}

/// Build the generated project and return the path to its binary.
fn build(p: &ProjectSchema, case: &str) -> std::path::PathBuf {
    let out = generate(p).expect("generation should succeed");
    let root = std::env::temp_dir().join(format!("studio-next-run-{case}"));
    let _ = std::fs::remove_dir_all(&root);
    for (path, contents) in &out.files {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).expect("mkdir");
        std::fs::write(&full, contents).expect("write");
    }
    // Keep it out of the parent workspace, and share one target directory so a
    // second run does not rebuild the adk crates.
    let toml = root.join("Cargo.toml");
    let mut c = std::fs::read_to_string(&toml).unwrap();
    c.push_str("\n[workspace]\n");
    std::fs::write(&toml, c).unwrap();
    // An adk-rust checkout named by ADK_STUDIO_ADK_SOURCE replaces the published crates.
    if let Some(patch) = adk_studio::native_target::adk_source_patch() {
        std::fs::create_dir_all(root.join(".cargo")).expect("mkdir .cargo");
        std::fs::write(root.join(".cargo/config.toml"), patch).expect("write patch");
    }
    let target = std::env::temp_dir().join("studio-next-run-target");

    let built = Command::new("cargo")
        .args(["build", "--message-format", "short"])
        .env("CARGO_TARGET_DIR", &target)
        .current_dir(&root)
        .output()
        .expect("cargo must be on PATH");
    assert!(
        built.status.success(),
        "generated project does not build:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    target.join("debug").join(crate_name(p))
}

fn crate_name(p: &ProjectSchema) -> String {
    p.name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

/// Feed one line in, read everything out.
fn drive(binary: &std::path::Path, turn: &str) -> String {
    let mut child = Command::new(binary)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the generated binary should start");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(format!("{turn}\nquit\n").as_bytes())
        .expect("write the turn");
    let out = child.wait_with_output().expect("the binary should exit");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        out.status.success(),
        "the generated binary failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    stdout
}

#[test]
#[ignore = "invokes cargo and a real provider; run with --ignored"]
fn a_generated_project_serves_a_turn_against_openai() {
    if std::env::var("OPENAI_API_KEY").is_err() {
        eprintln!("skipped: OPENAI_API_KEY is not set");
        return;
    }
    let p = one_agent(Provider::OpenAi, "gpt-5-mini");
    let binary = build(&p, "openai");
    let out = drive(&binary, "hi");

    // The four lines adk-studio's server already parses. Without these the run
    // happened but the platform could not observe it.
    assert!(out.contains("SESSION:"), "no session line:\n{out}");
    assert!(out.contains("TRACE:"), "no trace line:\n{out}");
    assert!(
        out.contains("RESPONSE:") || out.contains("CHUNK:"),
        "the model produced no text:\n{out}"
    );
}

#[test]
#[ignore = "invokes cargo; run with --ignored"]
fn a_missing_key_names_the_variable_it_wanted() {
    // The failure a user actually hits first. It must say which variable, at
    // start-up, rather than failing somewhere inside a turn.
    let p = one_agent(Provider::OpenAi, "gpt-5-mini");
    let binary = build(&p, "nokey");
    let out = Command::new(&binary)
        .env_remove("OPENAI_API_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start")
        .wait_with_output()
        .expect("exit");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "it should refuse without a key");
    assert!(err.contains("OPENAI_API_KEY"), "unhelpful failure: {err}");
}

#[test]
#[ignore = "invokes cargo; run with --ignored"]
fn an_empty_stdin_exits_cleanly() {
    // The supervisor treats exit 0 as a deliberate stop, so ending the input
    // must not look like a crash.
    //
    // A placeholder key is enough: the client is constructed at start-up but no
    // request is made, so this costs nothing and can gate CI.
    let p = one_agent(Provider::OpenAi, "gpt-5-mini");
    let binary = build(&p, "empty");
    let mut child = Command::new(&binary)
        .env("OPENAI_API_KEY", "placeholder-not-used")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start");
    drop(child.stdin.take());
    let out = child.wait_with_output().expect("exit");
    assert!(out.status.success(), "closing stdin should be a clean stop");
    // It still announced its session before waiting for a turn.
    assert!(String::from_utf8_lossy(&out.stdout).contains("SESSION:"));
}
