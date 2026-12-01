//! Does the generated project actually build?
//!
//! Marked `#[ignore]` because it invokes Cargo and takes minutes; run with
//! `cargo test -p adk-studio --test compile -- --ignored`.
//!
//! This exists because string assertions have previously passed against a
//! program that did not compile — `OpenAIConfig::with_base_url` was asserted on
//! and does not exist. Only a compiler settles it. Design §11, task C6.

use adk_studio::codegen::generate;
use adk_studio::schema::*;
use std::path::PathBuf;
use std::process::Command;

fn agent(id: &str, tools: Vec<ToolRef>) -> NodeSchema {
    NodeSchema {
        id: id.into(),
        label: id.into(),
        kind: NodeKind::Agent {
            model: "gemini-2.5-flash".into(),
            instruction: "Classify the input and return a decision.".into(),
            tools,
        },
        ports: Vec::new(),
        config: Default::default(),
        position: (0.0, 0.0),
    }
}

/// Write a generated project into a scratch directory and `cargo check` it,
/// vendoring the workspace's own registry so the adk crates resolve.
fn check_builds(p: &ProjectSchema, case: &str) {
    let out = generate(p).expect("generation should succeed");
    let root = std::env::temp_dir().join(format!("studio-next-compile-{case}"));
    let _ = std::fs::remove_dir_all(&root);
    for (path, contents) in &out.files {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).expect("mkdir");
        std::fs::write(&full, contents).expect("write");
    }
    // Keep the generated project out of the parent workspace.
    let toml = root.join("Cargo.toml");
    let mut c = std::fs::read_to_string(&toml).unwrap();
    c.push_str("\n[workspace]\n");
    std::fs::write(&toml, c).unwrap();
    // An adk-rust checkout named by ADK_STUDIO_ADK_SOURCE replaces the published crates.
    if let Some(patch) = adk_studio::native_target::adk_source_patch() {
        std::fs::create_dir_all(root.join(".cargo")).expect("mkdir .cargo");
        std::fs::write(root.join(".cargo/config.toml"), patch).expect("write patch");
    }

    // Do not let nested Cargo reuse the parent workspace target directory.
    // Besides bloating the workspace, that lets the outer test build and the
    // generated-project build race over the same metadata files.
    let target = std::env::temp_dir().join("studio-next-compile-target");
    let out = Command::new("cargo")
        .args(["check", "--message-format", "short"])
        .env("CARGO_TARGET_DIR", target)
        .current_dir(&root)
        .output()
        .expect("cargo must be on PATH for this test");

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let src = std::fs::read_to_string(root.join("src/main.rs")).unwrap_or_default();
        panic!(
            "generated project `{case}` does not compile:\n\
             ---- cargo ----\n{stderr}\n---- generated src/main.rs ----\n{src}"
        );
    }
}

#[test]
#[ignore = "invokes cargo; run with --ignored"]
fn a_single_agent_project_compiles() {
    let mut p = ProjectSchema::new("solo build");
    p.workflows
        .get_mut("main")
        .unwrap()
        .nodes
        .push(agent("intake", vec![]));
    check_builds(&p, "solo");
}

#[test]
#[ignore = "invokes cargo; run with --ignored"]
fn a_team_with_both_reach_modes_compiles() {
    let mut p = ProjectSchema::new("team build");
    p.workflows
        .get_mut("main")
        .unwrap()
        .nodes
        .push(agent("coordinate", vec![]));
    for (key, id) in [("research", "m1"), ("outreach", "m2")] {
        let mut wf = WorkflowSchema::with_entry(key);
        wf.nodes.push(agent("worker", vec![]));
        p.workflows.insert(key.into(), wf);
        p.team.members.push(TeamMember {
            id: id.into(),
            label: key.into(),
            workflow: key.into(),
            position: (0.0, 0.0),
        });
    }
    p.team.edges.push(TeamEdge {
        from: "m0".into(),
        to: "m1".into(),
        mode: Reach::Delegate,
    });
    p.team.edges.push(TeamEdge {
        from: "m0".into(),
        to: "m2".into(),
        mode: Reach::Handoff,
    });
    check_builds(&p, "team");
}

#[test]
#[ignore = "invokes cargo; run with --ignored"]
fn a_project_with_an_artifact_store_compiles() {
    // The inherited defect in reverse: the tool AND its service must both be
    // present in code that builds.
    let mut p = ProjectSchema::new("artifact build");
    p.services.artifact = ArtifactBackend::File;
    p.workflows.get_mut("main").unwrap().nodes.push(agent(
        "intake",
        vec![ToolRef {
            key: "art_load".into(),
            name: "Load Artifact".into(),
        }],
    ));
    check_builds(&p, "artifact");
}

#[test]
#[ignore = "invokes cargo; run with --ignored"]
fn a_composed_subgraph_compiles_with_its_channel_mapping() {
    let mut p = ProjectSchema::new("subgraph build");
    let mut child = WorkflowSchema::with_entry("child");
    child.channels = vec!["record".into(), "score".into()];
    child.nodes.push(agent("enrich", vec![]));
    p.workflows.insert("child".into(), child);
    p.workflows
        .get_mut("main")
        .unwrap()
        .nodes
        .push(agent("intake", vec![]));
    p.workflows.get_mut("main").unwrap().nodes.push(NodeSchema {
        id: "enrichment".into(),
        label: "Enrichment".into(),
        kind: NodeKind::Subgraph {
            workflow: "child".into(),
        },
        ports: vec![
            Port {
                side: PortSide::In,
                parent: "lead".into(),
                child: "record".into(),
            },
            Port {
                side: PortSide::Out,
                parent: "lead_score".into(),
                child: "score".into(),
            },
        ],
        config: Default::default(),
        position: (0.0, 0.0),
    });
    p.workflows.get_mut("main").unwrap().edges.push(EdgeSchema {
        from: "intake".into(),
        to: "enrichment".into(),
        channel: "lead".into(),
    });
    check_builds(&p, "subgraph");
}

/// Guard the guard: the harness must actually fail on bad output.
#[test]
#[ignore = "invokes cargo; run with --ignored"]
fn the_compile_harness_detects_broken_output() {
    let root: PathBuf = std::env::temp_dir().join("studio-next-compile-negative");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"broken\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/main.rs"),
        "fn main() { does_not_exist(); }\n",
    )
    .unwrap();
    let out = Command::new("cargo")
        .args(["check"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(!out.status.success(), "the harness would pass broken code");
}

#[test]
#[ignore = "invokes cargo; run with --ignored"]
fn a_project_with_a_configured_action_compiles() {
    let mut p = ProjectSchema::new("action build");
    p.workflows
        .get_mut("main")
        .unwrap()
        .nodes
        .push(agent("intake", vec![]));
    let mut cfg = std::collections::BTreeMap::new();
    cfg.insert("method".to_string(), "POST".to_string());
    cfg.insert("url".to_string(), "https://example.com".to_string());
    p.workflows.get_mut("main").unwrap().nodes.push(NodeSchema {
        id: "fetch".into(),
        label: "Fetch".into(),
        kind: NodeKind::Action {
            action: "http".into(),
        },
        ports: Vec::new(),
        config: cfg,
        position: (0.0, 0.0),
    });
    check_builds(&p, "action");
}

/// Several action types in one project, so the generated imports, the feature
/// flag and every config document are exercised together.
#[test]
#[ignore = "invokes cargo; run with --ignored"]
fn a_project_with_many_action_types_compiles() {
    let mut p = ProjectSchema::new("many actions");
    p.workflows
        .get_mut("main")
        .unwrap()
        .nodes
        .push(agent("intake", vec![]));

    type ActionCase<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);
    let cases: &[ActionCase<'_>] = &[
        (
            "fetch",
            "http",
            &[("url", "https://example.com"), ("method", "POST")],
        ),
        (
            "route",
            "switch",
            &[
                ("field", "state.score"),
                ("operator", "gt"),
                ("value", "0.5"),
                ("output_port", "sales"),
            ],
        ),
        (
            "persist",
            "database",
            &[
                ("provider", "postgresql"),
                ("connection", "{{DATABASE_URL}}"),
            ],
        ),
        (
            "notify",
            "notification",
            &[
                ("channel", "slack"),
                ("webhook_url", "https://hooks"),
                ("message", "done"),
            ],
        ),
        ("hold", "wait", &[("mode", "fixed"), ("duration", "30")]),
        (
            "script",
            "code",
            &[("language", "rust"), ("source", "fn f() {}")],
        ),
    ];
    for (id, action, pairs) in cases {
        let mut cfg = std::collections::BTreeMap::new();
        for (k, v) in *pairs {
            cfg.insert(k.to_string(), v.to_string());
        }
        p.workflows.get_mut("main").unwrap().nodes.push(NodeSchema {
            id: (*id).into(),
            label: (*id).into(),
            kind: NodeKind::Action {
                action: (*action).into(),
            },
            ports: Vec::new(),
            config: cfg,
            position: (0.0, 0.0),
        });
    }
    check_builds(&p, "many-actions");
}

/// Every provider, because `adk-model` gates each behind a feature and defaults
/// to Gemini alone. Until this existed, the compile suite only ever built the
/// default and a project targeting OpenAI failed on an unresolved import that
/// no test would have caught.
#[test]
#[ignore = "invokes cargo; run with --ignored"]
fn each_provider_compiles() {
    for (provider, model, case) in [
        (Provider::Gemini, "gemini-2.5-flash", "prov-gemini"),
        (Provider::OpenAi, "gpt-5-mini", "prov-openai"),
        (Provider::Anthropic, "claude-sonnet-5", "prov-anthropic"),
    ] {
        let mut p = ProjectSchema::new("provider probe");
        p.provider = provider;
        let wf = p.workflows.get_mut("main").expect("default workflow");
        let node = wf
            .nodes
            .iter_mut()
            .find(|n| matches!(n.kind, NodeKind::Agent { .. }))
            .expect("default agent");
        node.kind = NodeKind::Agent {
            model: model.into(),
            instruction: "Answer briefly.".into(),
            tools: vec![],
        };
        check_builds(&p, case);
    }
}
