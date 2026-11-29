//! Inspect a canonical project bundle without any Studio or Enterprise host.

use adk_studio_core::{
    StudioProjectBundle, executable_checksum, layout_checksum, validate_document,
};
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = env::args_os().nth(1).map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/contract-v1.json")
    });
    let bundle: StudioProjectBundle = serde_json::from_slice(&fs::read(&path)?)?;
    let findings = validate_document(&bundle.project);

    println!("schema_version={}", bundle.project.schema_version);
    println!("project_id={}", bundle.project.project_id);
    println!("agents={}", bundle.project.agents.len());
    println!("workflows={}", bundle.project.workflows.len());
    println!("teams={}", bundle.project.teams.len());
    println!("entrypoints={}", bundle.project.entrypoints.len());
    println!(
        "executable_checksum={}",
        executable_checksum(&bundle.project)?
    );
    println!("layout_checksum={}", layout_checksum(&bundle.layout)?);
    println!("validation_findings={}", findings.len());

    if findings.is_empty() {
        Ok(())
    } else {
        Err(format!("canonical document has validation findings: {findings:#?}").into())
    }
}
