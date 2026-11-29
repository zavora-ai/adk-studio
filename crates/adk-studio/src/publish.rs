//! Publishing.
//!
//! v2 had one dialog with a single URL field. These are four destinations with
//! different lifecycles and different prerequisites, and the platform already
//! exposes the last one properly — `/deployments` with promote, rollback and
//! history across environments.
//!
//! Requirements 8.2–8.4.

use crate::{check, codegen, runtime, schema::ProjectSchema};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Destination {
    /// Download the generated project. No platform involved.
    Export,
    /// Publish to the workspace registry as a versioned skill, usable in any
    /// project's palette.
    ReusableNode,
    /// Add to the workspace template catalog.
    Template,
    /// Run it in an environment, with promote and rollback.
    Deploy,
}

impl Destination {
    pub fn label(self) -> &'static str {
        match self {
            Destination::Export => "Export code",
            Destination::ReusableNode => "Reusable node",
            Destination::Template => "Template",
            Destination::Deploy => "Deploy",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Destination::Export => "Download the generated Cargo project. Nothing is published.",
            Destination::ReusableNode => {
                "Versioned in the workspace registry, so every project's palette picks it up."
            }
            Destination::Template => "A starting point for new projects, with its metadata.",
            Destination::Deploy => "Run it in an environment. Promote and roll back from history.",
        }
    }
}

/// Why a destination is unavailable. Reported before the attempt, so nobody
/// discovers it after filling in a form. Requirement 8.4.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Blocker {
    pub reason: String,
}

/// What a destination needs, and whether this project has it.
pub fn preflight(
    p: &ProjectSchema,
    dest: Destination,
    runtime_builds_enabled: bool,
) -> Vec<Blocker> {
    let mut out = Vec::new();

    // Every destination needs the design-time errors cleared: a project that
    // would fail on its first tool call is not ready for any of them.
    for f in check::check(p) {
        if f.severity == check::Severity::Error {
            out.push(Blocker { reason: f.message });
        }
    }

    match dest {
        Destination::Export => {}
        Destination::ReusableNode => {
            // A registry entry is reached by name from another project's
            // palette, so it needs a stable interface.
            if p.team.members.len() != 1 {
                out.push(Blocker {
                    reason: "a reusable node publishes one workflow; this team has several members"
                        .into(),
                });
            }
            let key = p.primary_workflow().unwrap_or("main");
            if p.workflows.get(key).is_some_and(|w| w.channels.is_empty()) {
                out.push(Blocker {
                    reason: format!(
                        "`{key}` declares no channels, so nothing could map into or out of it"
                    ),
                });
            }
        }
        Destination::Template => {
            if p.name.trim().is_empty() || p.name == "untitled" {
                out.push(Blocker {
                    reason: "a template needs a name people can search for".into(),
                });
            }
            if p.description.trim().is_empty() {
                out.push(Blocker {
                    reason: "a template needs a description, or the catalog cannot describe it"
                        .into(),
                });
            }
        }
        Destination::Deploy => {
            if let Err(why) = runtime::buildable_here(p.runtime, runtime_builds_enabled) {
                out.push(Blocker { reason: why });
            }
            if p.cases.is_empty() {
                out.push(Blocker {
                    reason: "no verification cases, so a deploy cannot tell you whether this \
                             still works"
                        .into(),
                });
            }
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Artifact {
    pub path: String,
    pub contents: String,
}

/// Produce what the destination needs. Refuses if preflight found anything.
pub fn produce(
    p: &ProjectSchema,
    dest: Destination,
    runtime_builds_enabled: bool,
) -> Result<Vec<Artifact>, Vec<Blocker>> {
    let blockers = preflight(p, dest, runtime_builds_enabled);
    if !blockers.is_empty() {
        return Err(blockers);
    }
    match dest {
        Destination::Export | Destination::Deploy => {
            let g = codegen::generate(p).map_err(|e| {
                vec![Blocker {
                    reason: e.to_string(),
                }]
            })?;
            Ok(g.files
                .into_iter()
                .map(|(path, contents)| Artifact { path, contents })
                .collect())
        }
        Destination::ReusableNode => {
            let key = p.primary_workflow().unwrap_or("main").to_string();
            Ok(vec![Artifact {
                path: format!("{}.skill.md", slugify(&p.name)),
                contents: crate::aml::render(p, Some(&key)),
            }])
        }
        Destination::Template => Ok(vec![
            Artifact {
                path: "template.agent.md".into(),
                contents: crate::aml::render(p, None),
            },
            Artifact {
                path: "template.json".into(),
                contents: serde_json::to_string_pretty(p).expect("project serialises"),
            },
        ]),
    }
}

fn slugify(name: &str) -> String {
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
    if s.is_empty() { "project".into() } else { s }
}

/// A deployment record, as `/deployments` history returns them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deployment {
    pub id: String,
    pub environment: String,
    pub version: String,
    pub status: String,
    pub active: bool,
}

/// Promote the active deployment of one environment into another.
pub fn promote(history: &[Deployment], from: &str, to: &str) -> Result<Deployment, String> {
    let source = history
        .iter()
        .find(|d| d.environment == from && d.active)
        .ok_or_else(|| format!("`{from}` has no active deployment to promote"))?;
    if from == to {
        return Err("an environment cannot be promoted into itself".into());
    }
    Ok(Deployment {
        id: format!("{}-{to}", source.version),
        environment: to.to_string(),
        version: source.version.clone(),
        status: "pending".into(),
        active: false,
    })
}

/// Roll an environment back to its previous version.
pub fn rollback<'h>(
    history: &'h [Deployment],
    environment: &str,
) -> Result<&'h Deployment, String> {
    let mut in_env: Vec<&Deployment> = history
        .iter()
        .filter(|d| d.environment == environment)
        .collect();
    if in_env.is_empty() {
        return Err(format!("`{environment}` has never been deployed to"));
    }
    // History is newest-first; the previous version is the one after the active.
    let active_at = in_env.iter().position(|d| d.active);
    match active_at {
        Some(i) if i + 1 < in_env.len() => Ok(in_env.remove(i + 1)),
        Some(_) => Err(format!(
            "`{environment}` has no earlier version to roll back to"
        )),
        None => Err(format!("`{environment}` has no active deployment")),
    }
}
