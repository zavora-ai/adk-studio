//! Read-only legacy import preview; prints canonical output and report as JSON.

use adk_studio_core::{ImportOptions, preview_studio_next, preview_v1};
use std::{env, fs};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut arguments = env::args();
    let _binary = arguments.next();
    let kind = arguments
        .next()
        .ok_or("usage: import_preview <v1|studio-next> <project.json>")?;
    let path = arguments
        .next()
        .ok_or("usage: import_preview <v1|studio-next> <project.json>")?;
    if arguments.next().is_some() {
        return Err("usage: import_preview <v1|studio-next> <project.json>".into());
    }
    let source = fs::read_to_string(path)?;
    let options = ImportOptions {
        archive_source: false,
    };
    let preview = match kind.as_str() {
        "v1" => preview_v1(&source, &options)?,
        "studio-next" => preview_studio_next(&source, &options)?,
        _ => return Err("source kind must be `v1` or `studio-next`".into()),
    };
    println!("{}", serde_json::to_string_pretty(&preview)?);
    if preview.report.can_commit() {
        Ok(())
    } else {
        Err(format!(
            "preview contains {} blocker(s); no data was written",
            preview.report.blockers.len()
        )
        .into())
    }
}
