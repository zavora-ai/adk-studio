//! Mapping a project onto the managed runtime.
//!
//! `ManagedAgentDef` is flat: name, model, system, description, tools,
//! mcp_servers, skills, permission_policy, metadata. It has no sub-agents and
//! no graph. So a single-agent project maps almost field-for-field, and a
//! graph-shaped one does not map at all.
//!
//! Every obstacle is returned, not the first. A user told "this does not map"
//! and then told again after each fix has been made to do the work twice.
//! Design §2, Requirement 2.4.

use crate::schema::*;

/// One reason a project cannot run on the managed runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Obstacle {
    /// Node or member this concerns, if it is localised.
    pub at: Option<String>,
    /// What in the project causes it.
    pub construct: &'static str,
    /// Why the managed runtime cannot represent it.
    pub reason: String,
}

/// What a managed agent would be built from, once the obstacles are clear.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedPlan {
    pub name: String,
    pub model: String,
    pub system: String,
    pub tools: Vec<String>,
}

/// Control-flow and composition constructs with no managed equivalent.
fn action_obstacle(action: &str) -> Option<&'static str> {
    match action {
        "switch" | "loop" | "merge" | "wait" => {
            Some("the managed runtime runs one agent, so it has no branch, loop, fan-in or delay")
        }
        _ => Some("action nodes are graph nodes; a managed agent reaches the world through tools"),
    }
}

/// Try to map a project onto `ManagedAgentDef`.
///
/// Returns the plan, or every obstacle found.
pub fn plan_managed(p: &ProjectSchema) -> Result<ManagedPlan, Vec<Obstacle>> {
    let mut obstacles = Vec::new();

    // A team that orchestrates is by definition more than one agent.
    if !p.team.is_trivial() {
        obstacles.push(Obstacle {
            at: None,
            construct: "team",
            reason: format!(
                "the team coordinates {} members over {} edge(s); a managed agent has no sub-agents",
                p.team.members.len(),
                p.team.edges.len()
            ),
        });
    }
    for swarm in &p.team.swarms {
        obstacles.push(Obstacle {
            at: Some(swarm.id.clone()),
            construct: "swarm",
            reason: "a swarm is a ParallelAgent over several agents; managed runs one".into(),
        });
    }

    let reachable = p.reachable_workflows();
    if reachable.len() > 1 {
        obstacles.push(Obstacle {
            at: None,
            construct: "workflows",
            reason: format!(
                "{} workflows are reachable; a managed agent is a single definition",
                reachable.len()
            ),
        });
    }

    // Walk the workflow that would become the agent — the primary one, not
    // whichever the traversal happened to reach first.
    let key = p.primary_workflow().unwrap_or("main");
    let Some(wf) = p.workflows.get(key) else {
        return Err(vec![Obstacle {
            at: None,
            construct: "workflow",
            reason: format!("no workflow named `{key}` to build an agent from"),
        }]);
    };

    let mut agents = Vec::new();
    for node in &wf.nodes {
        match &node.kind {
            NodeKind::Start | NodeKind::End | NodeKind::Trigger { .. } => {}
            NodeKind::Agent { .. } => agents.push(node),
            NodeKind::Subgraph { workflow } => obstacles.push(Obstacle {
                at: Some(node.id.clone()),
                construct: "subgraph",
                reason: format!(
                    "`{workflow}` is composed in at compile time; managed has no graph to compose into"
                ),
            }),
            NodeKind::Remote { .. } => obstacles.push(Obstacle {
                at: Some(node.id.clone()),
                construct: "remote agent",
                reason: "a remote call is a graph node; express it as a tool instead".into(),
            }),
            NodeKind::Action { action } => {
                if let Some(why) = action_obstacle(action) {
                    obstacles.push(Obstacle {
                        at: Some(node.id.clone()),
                        construct: "action node",
                        reason: format!("`{action}`: {why}"),
                    });
                }
            }
        }
    }

    match agents.len() {
        0 => obstacles.push(Obstacle {
            at: None,
            construct: "agent",
            reason: "there is no agent to run; add one that calls a model".into(),
        }),
        1 => {}
        n => {
            // Name each one past the first, so the user can see the whole set.
            for extra in agents.iter().skip(1) {
                obstacles.push(Obstacle {
                    at: Some(extra.id.clone()),
                    construct: "extra agent",
                    reason: format!(
                        "{n} agents are present; a managed agent is one, so this is surplus"
                    ),
                });
            }
        }
    }

    if !obstacles.is_empty() {
        return Err(obstacles);
    }

    let agent = agents[0];
    let NodeKind::Agent {
        model,
        instruction,
        tools,
    } = &agent.kind
    else {
        unreachable!("filtered to agents above");
    };
    Ok(ManagedPlan {
        name: p.name.clone(),
        model: model.clone(),
        system: instruction.clone(),
        tools: tools.iter().map(|t| t.name.clone()).collect(),
    })
}

/// Whether the deployment can build this project at all.
///
/// A `Graph` project needs a Cargo toolchain. Production sets
/// `RUNTIME_BUILDS_ENABLED=false` and ships none, so saying this at deploy time
/// is too late — it belongs where the target is chosen.
pub fn buildable_here(target: RuntimeTarget, runtime_builds_enabled: bool) -> Result<(), String> {
    if target.needs_toolchain() && !runtime_builds_enabled {
        return Err(
            "this deployment has no Cargo toolchain, so a graph project cannot be built or run \
             here. A single-agent project can target the managed runtime instead."
                .to_string(),
        );
    }
    Ok(())
}
