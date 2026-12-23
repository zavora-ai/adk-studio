# adk-studio-core

The project document behind [ADK Studio](https://github.com/zavora-ai/adk-studio): its types,
validation, checksums and imports.

[![Crates.io](https://img.shields.io/crates/v/adk-studio-core.svg)](https://crates.io/crates/adk-studio-core)
[![Documentation](https://docs.rs/adk-studio-core/badge.svg)](https://docs.rs/adk-studio-core)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/zavora-ai/adk-studio/blob/main/LICENSE)

`adk-studio-core` depends on no database, HTTP server, cloud service, user interface or ADK-Rust
crate. Use it to read, check, compare or convert Studio projects in your own tools. To design and
run agents, install [`adk-studio`](https://crates.io/crates/adk-studio) instead.

## Installation

```toml
[dependencies]
adk-studio-core = "3.0"
serde_json = "1"
uuid = { version = "1", features = ["v4"] }
```

## Quick start

```rust
use adk_studio_core::{
    CanonicalAuthoringProject, StudioProjectBundle, executable_checksum, validate_bundle,
};
use uuid::Uuid;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut bundle = CanonicalAuthoringProject::blank(Uuid::new_v4(), "Support desk");
    assert!(validate_bundle(&bundle).is_empty());

    // What the editor shows does not change what the project runs.
    let checksum = executable_checksum(&bundle.project)?;
    bundle.layout.editor.open_panels.push("inspector".to_string());
    assert_eq!(executable_checksum(&bundle.project)?, checksum);

    // A change to the project itself does.
    bundle.project.description = "Answers billing questions".to_string();
    assert_ne!(executable_checksum(&bundle.project)?, checksum);

    let json = serde_json::to_string_pretty(&bundle)?;
    let read: StudioProjectBundle = serde_json::from_str(&json)?;
    assert_eq!(read, bundle);
    Ok(())
}
```

## The document

A `StudioProjectBundle` holds two documents with one project ID:

| Document | Holds |
|----------|-------|
| `StudioProjectDocument` | What runs: agents, workflows, teams, tools, toolsets, skills, guardrails, retrieval pipelines, entrypoints, evaluation suites, settings, and the services and credentials the project needs |
| `ProjectLayoutDocument` | What the editor shows: canvases, node positions and open panels |

- **Schema version**: this release writes 1.0. A document with another major version is refused with
  `schema_version_unsupported_major`.
- **Unknown fields** in the project document are refused. Data of your own goes in
  `vendor_extensions`, under a namespaced key.
- **Credentials** are named, never stored: `credential_requirements` says what a project needs, and
  the host supplies the value.

## What the crate does

| Task | Start with |
|------|------------|
| Check a project | `validate_document`, `validate_bundle` |
| Tell whether a project changed | `executable_checksum`, `layout_checksum`, `normalized_json` |
| Edit the part of a project the Studio editor supports | `CanonicalAuthoringProject::from_bundle`, `apply_to` |
| Import a Studio 1.x or `studio-next` project | `preview_v1`, `preview_studio_next` |
| Fix the exact content an entrypoint runs | `resolve_execution_snapshot` |
| Publish, install and upgrade reusable components | `publish_component_package`, `install_component_export`, `upgrade_component_package_references` |

Validation returns a list of `ValidationFinding`, each with a stable `code`, a `severity`, the
`path` of the value and a `message`. An empty list means the project has no structural problem. It
does not run the agents or contact a provider.

## Importing an older project

An import is a preview: it returns the converted project and a report, and writes nothing.

```rust,no_run
use adk_studio_core::{ImportOptions, preview_v1};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = std::fs::read_to_string("old-project.json")?;
    let preview = preview_v1(&source, &ImportOptions { archive_source: false })?;
    if !preview.report.can_commit() {
        println!("{} blockers", preview.report.blockers.len());
    }
    Ok(())
}
```

The repository has both tasks as runnable examples:

```bash
cargo run -p adk-studio-core --example contract_inspect -- project.json
cargo run -p adk-studio-core --example import_preview -- v1 old-project.json
```

## Features

| Feature | Default | Adds |
|---------|---------|------|
| `typescript` | no | TypeScript definitions of the authoring types, for the Studio editor |

## License

Apache-2.0
