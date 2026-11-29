//! What each way of starting a project produces.
//!
//! Creation used to be three screens: a runtime question, a path question, then
//! a template page. It is one, because the runtime question was redundant —
//! `plan_managed` already rejects a team, a second reachable workflow, and every
//! branch, loop, fan-in and delay. So "one agent with tools" *is* the managed
//! runtime and the rest *are* graph, and asking separately only invited a
//! contradiction between the two answers.
//!
//! Each start fixes three things — runtime, shape, and the plane it opens on.
//! That is what keeps six choices distinct rather than two of them building the
//! same project: `Agent` and `Workflow` differ by runtime, `Workflow` and
//! `BlankTeam` by plane and by whether a coordinator exists.
//!
//! Design §12, requirements 1.2, 1.3, 1.6, 1.8.

use crate::schema::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Start {
    /// One agent that reaches for tools. Managed: runs with no toolchain.
    Agent,
    /// Several steps, with branches, loops or a fan-out.
    Workflow,
    /// Describe it and correct the draft.
    Describe,
    /// A team of one, opened on the team plane with a coordinator, ready for
    /// members.
    BlankTeam,
    /// A team assembled from workflows already saved in this workspace.
    TeamFrom,
}

/// The plane the new project opens on. The UI's `Scope`, named here because the
/// choice belongs to the start rather than to the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "plane", content = "workflow")]
pub enum Opens {
    Team,
    Workflow(String),
}

/// One workflow in a saved project, as the picker returns it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowRef {
    pub project: uuid::Uuid,
    pub key: String,
}

/// A source workflow already resolved from storage, so `for_start` stays pure.
#[derive(Debug, Clone)]
pub struct SourceWorkflow {
    /// The project it came from, for the member label.
    pub project_name: String,
    pub key: String,
    pub workflow: WorkflowSchema,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum StartError {
    #[error("a project needs a name")]
    Unnamed,
    #[error("choose at least one workflow to build the team from")]
    NoSources,
}

/// Turn a slug into a workflow key that is a valid Rust identifier stem, because
/// codegen derives `build_{key}` from it.
fn key_from(label: &str) -> String {
    let s: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let s = s.trim_matches('_').to_string();
    // A key must not start with a digit, for the same reason.
    if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) {
        format!("wf_{s}")
    } else {
        s
    }
}

/// Make `key` unique against what the project already holds.
fn unique_key(taken: &std::collections::HashMap<String, WorkflowSchema>, key: &str) -> String {
    if !taken.contains_key(key) {
        return key.to_string();
    }
    (2..)
        .map(|n| format!("{key}_{n}"))
        .find(|k| !taken.contains_key(k))
        .expect("a free key")
}

impl Start {
    /// The runtime this start implies. Requirement 1.3: never asked separately.
    pub fn runtime(self) -> RuntimeTarget {
        match self {
            // A managed agent is one definition with tools and no graph.
            Start::Agent => RuntimeTarget::Managed,
            Start::Workflow | Start::Describe | Start::BlankTeam | Start::TeamFrom => {
                RuntimeTarget::Graph
            }
        }
    }

    /// Whether the project arrives with a coordinator. Only the team starts do:
    /// a coordinator with nothing to coordinate is noise on the canvas.
    pub fn coordinated(self) -> bool {
        matches!(self, Start::BlankTeam | Start::TeamFrom)
    }
}

/// The project a start produces, and the plane to open it on.
///
/// `sources` is read only for [`Start::TeamFrom`] and ignored otherwise.
pub fn for_start(
    name: &str,
    start: Start,
    sources: &[SourceWorkflow],
) -> Result<(ProjectSchema, Opens), StartError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(StartError::Unnamed);
    }
    if start == Start::TeamFrom && sources.is_empty() {
        return Err(StartError::NoSources);
    }

    // Every start begins from the connected default — START → trigger → agent →
    // END — so no path lands on a canvas with no way in. Requirement 1.8.
    let mut p = ProjectSchema::new(name);
    p.runtime = start.runtime();

    if start == Start::TeamFrom {
        // Copied, not referenced: a reference across projects is a Remote node,
        // and those do not compile to anything yet.
        p.workflows.clear();
        p.team.members.clear();
        for (i, src) in sources.iter().enumerate() {
            let key = unique_key(&p.workflows, &key_from(&src.key));
            let mut wf = src.workflow.clone();
            // Say where it came from, or two members called `triage` are
            // indistinguishable on the team plane.
            wf.description = if wf.description.is_empty() {
                format!("From {}.", src.project_name)
            } else {
                format!("{} From {}.", wf.description, src.project_name)
            };
            p.workflows.insert(key.clone(), wf);
            p.team.members.push(TeamMember {
                id: format!("m{}", i + 1),
                label: src.workflow.label.clone(),
                workflow: key,
                position: (320.0, 140.0 + 110.0 * i as f32),
            });
        }
        // Members are labelled by their workflow, and default workflows are all
        // called the same thing — two members reading `workflow` on the team
        // plane is worse than a longer label, so collisions take the project
        // name they came from.
        let labels: Vec<String> = p.team.members.iter().map(|m| m.label.clone()).collect();
        for (i, m) in p.team.members.iter_mut().enumerate() {
            if labels.iter().filter(|l| **l == m.label).count() > 1 {
                m.label = format!("{} · {}", m.label, sources[i].project_name);
            }
        }
    }

    if start.coordinated() {
        p.team = p.team.clone().with_coordinator("gemini-2.5-flash");
        // Without an edge from the coordinator, codegen attaches no members —
        // `edges_from(coordinator.id)` is what emits `.tool`/`.sub_agent`.
        let coordinator = p.team.coordinator.as_ref().expect("just set").id.clone();
        let members: Vec<String> = p.team.members.iter().map(|m| m.id.clone()).collect();
        for to in members {
            p.team.edges.push(TeamEdge {
                from: coordinator.clone(),
                to,
                mode: Reach::Delegate,
            });
        }
    }

    // A team start opens where its members are; a single workflow opens on the
    // workflow itself.
    let opens = if start.coordinated() {
        Opens::Team
    } else {
        Opens::Workflow(p.primary_workflow().unwrap_or("main").to_string())
    };
    Ok((p, opens))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(project: &str, key: &str) -> SourceWorkflow {
        SourceWorkflow {
            project_name: project.into(),
            key: key.into(),
            workflow: WorkflowSchema::with_entry(key),
        }
    }

    /// The §12 table, asserted row by row: runtime, coordinator, opening plane.
    #[test]
    fn each_start_yields_its_row_of_the_table() {
        let cases = [
            (Start::Agent, RuntimeTarget::Managed, false, false),
            (Start::Workflow, RuntimeTarget::Graph, false, false),
            (Start::Describe, RuntimeTarget::Graph, false, false),
            (Start::BlankTeam, RuntimeTarget::Graph, true, true),
        ];
        for (start, runtime, coordinated, team_plane) in cases {
            let (p, opens) = for_start("proj", start, &[]).expect("builds");
            assert_eq!(p.runtime, runtime, "{start:?} runtime");
            assert_eq!(
                p.team.coordinator.is_some(),
                coordinated,
                "{start:?} coordinator"
            );
            assert_eq!(
                opens == Opens::Team,
                team_plane,
                "{start:?} opens on {opens:?}"
            );
        }
    }

    #[test]
    fn every_start_arrives_connected_with_a_way_in() {
        for start in [
            Start::Agent,
            Start::Workflow,
            Start::Describe,
            Start::BlankTeam,
        ] {
            let (p, _) = for_start("proj", start, &[]).expect("builds");
            let key = p
                .primary_workflow()
                .expect("a primary workflow")
                .to_string();
            let wf = &p.workflows[&key];
            assert!(
                wf.nodes
                    .iter()
                    .any(|n| matches!(n.kind, NodeKind::Trigger { .. })),
                "{start:?} has no way in"
            );
            assert!(
                wf.nodes
                    .iter()
                    .any(|n| matches!(n.kind, NodeKind::Agent { .. })),
                "{start:?} has no agent"
            );
            assert!(!wf.edges.is_empty(), "{start:?} is unconnected");
        }
    }

    #[test]
    fn a_managed_start_actually_maps_to_the_managed_runtime() {
        // The point of Req 1.3: the runtime the start claims must be one the
        // project can really reach, or the promise breaks at deploy time.
        let (p, _) = for_start("solo", Start::Agent, &[]).expect("builds");
        assert!(
            crate::runtime::plan_managed(&p).is_ok(),
            "{:?}",
            crate::runtime::plan_managed(&p)
        );
    }

    #[test]
    fn a_team_from_workflows_copies_each_one_as_a_member() {
        let sources = [src("acme", "triage"), src("billing", "dunning")];
        let (p, opens) = for_start("pod", Start::TeamFrom, &sources).expect("builds");
        assert_eq!(opens, Opens::Team);
        assert_eq!(p.team.members.len(), 2);
        let mut keys: Vec<&str> = p.workflows.keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, vec!["dunning", "triage"]);
        // Every member is reachable from the coordinator, or codegen drops it.
        let coord = p.team.coordinator.as_ref().unwrap().id.clone();
        for m in &p.team.members {
            assert!(
                p.team.edges.iter().any(|e| e.from == coord && e.to == m.id),
                "member {} unreachable",
                m.id
            );
        }
        // Provenance is on the workflow, so two members named alike are telling.
        assert!(p.workflows["triage"].description.contains("acme"));
        // Distinct labels here, so no disambiguation was needed.
        let labels: Vec<&str> = p.team.members.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(labels, vec!["triage", "dunning"]);
    }

    #[test]
    fn two_sources_with_one_name_get_distinct_keys() {
        let sources = [src("acme", "triage"), src("other", "triage")];
        let (p, _) = for_start("pod", Start::TeamFrom, &sources).expect("builds");
        assert_eq!(
            p.workflows.len(),
            2,
            "keys collided: {:?}",
            p.workflows.keys()
        );
        assert!(p.workflows.contains_key("triage"));
        assert!(p.workflows.contains_key("triage_2"));
        // Both members still resolve to a workflow that exists.
        for m in &p.team.members {
            assert!(
                p.workflows.contains_key(&m.workflow),
                "dangling member {}",
                m.id
            );
        }
        // Two members reading the same name on the team plane is unusable, so a
        // collision takes the project it came from.
        let labels: Vec<&str> = p.team.members.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(
            labels,
            vec!["triage · acme", "triage · other"],
            "labels not disambiguated"
        );
    }

    #[test]
    fn a_key_that_is_not_an_identifier_is_repaired() {
        // codegen derives `build_{key}`, so a key must be a valid stem.
        let sources = [src("acme", "2-triage!")];
        let (p, _) = for_start("pod", Start::TeamFrom, &sources).expect("builds");
        let key = p.workflows.keys().next().unwrap();
        assert!(!key.starts_with(|c: char| c.is_ascii_digit()), "{key}");
        assert!(
            key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
            "{key}"
        );
    }

    #[test]
    fn a_nameless_project_and_an_empty_team_are_refused() {
        assert_eq!(
            for_start("  ", Start::Workflow, &[]).unwrap_err(),
            StartError::Unnamed
        );
        assert_eq!(
            for_start("p", Start::TeamFrom, &[]).unwrap_err(),
            StartError::NoSources
        );
    }

    #[test]
    fn a_composed_team_generates() {
        // Structure is not enough: the composition has to compile.
        let sources = [src("acme", "triage"), src("billing", "dunning")];
        let (p, _) = for_start("pod", Start::TeamFrom, &sources).expect("builds");
        let g = crate::codegen::generate(&p).expect("generates");
        let main = g.get("src/main.rs").expect("main.rs");
        assert!(main.contains("fn build_triage()"), "{main}");
        assert!(main.contains("fn build_dunning()"), "{main}");
        assert!(main.contains("AgentTool::new"), "{main}");
    }
}
