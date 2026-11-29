//! Design-time checks.
//!
//! The governing rule: nothing decidable from the schema is allowed to fail
//! first at run time. Every function here is pure over `ProjectSchema`, so the
//! same findings drive the node marker, the inspector section and the counted
//! chip from one source.
//!
//! Design §4.

use crate::runtime::plan_managed;
use crate::schema::*;

/// Where a finding attaches, so the UI can mark the right thing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Anchor {
    Project,
    /// A node inside a named workflow.
    Node {
        workflow: String,
        node: String,
    },
    /// A team member.
    Member(String),
    /// A team edge, by index.
    Edge(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Will fail at run time if left.
    Error,
    /// Costs something or misleads, but runs.
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub code: &'static str,
    pub severity: Severity,
    pub anchor: Anchor,
    /// Written to be read by the person who has to fix it: what is wrong, and
    /// why the runtime cannot cope with it.
    pub message: String,
}

/// Every finding for a project, most severe first.
pub fn check(p: &ProjectSchema) -> Vec<Finding> {
    let mut out = Vec::new();
    channel_mismatch(p, &mut out);
    service_unmet(p, &mut out);
    member_unreachable(p, &mut out);
    handoff_escape(p, &mut out);
    runtime_obstacle(p, &mut out);
    orphan_workflow(p, &mut out);
    out.sort_by_key(|f| f.severity);
    out
}

/// A subgraph port naming a channel the child does not declare.
///
/// `adk-graph` reports `SubgraphChannelMismatch` when the parent compiles,
/// naming the channel and the side. Both schemas are known before anything
/// runs, so Studio can say the same thing while the user is still wiring.
fn channel_mismatch(p: &ProjectSchema, out: &mut Vec<Finding>) {
    for (wf_key, wf) in &p.workflows {
        for node in &wf.nodes {
            let NodeKind::Subgraph { workflow } = &node.kind else {
                continue;
            };
            let Some(child) = p.workflows.get(workflow) else {
                out.push(Finding {
                    code: "channel_mismatch",
                    severity: Severity::Error,
                    anchor: Anchor::Node {
                        workflow: wf_key.clone(),
                        node: node.id.clone(),
                    },
                    message: format!(
                        "`{workflow}` does not exist, so its channels cannot be checked"
                    ),
                });
                continue;
            };
            for port in &node.ports {
                if !child.channels.contains(&port.child) {
                    let side = match port.side {
                        PortSide::In => "input",
                        PortSide::Out => "output",
                    };
                    out.push(Finding {
                        code: "channel_mismatch",
                        severity: Severity::Error,
                        anchor: Anchor::Node {
                            workflow: wf_key.clone(),
                            node: node.id.clone(),
                        },
                        message: format!(
                            "the {side} mapping names channel `{}`, which `{}` does not declare. \
                             Declared: {}",
                            port.child,
                            child.label,
                            if child.channels.is_empty() {
                                "none".to_string()
                            } else {
                                child.channels.join(", ")
                            }
                        ),
                    });
                }
            }
        }
    }
}

/// A tool whose project service is not configured.
///
/// This is the shape of the inherited `adk-artifact` defect: the project
/// compiles and then errors on the first tool call with "ArtifactService not
/// available". Decidable here.
fn service_unmet(p: &ProjectSchema, out: &mut Vec<Finding>) {
    for (wf_key, wf) in &p.workflows {
        for node in &wf.nodes {
            let NodeKind::Agent { tools, .. } = &node.kind else {
                continue;
            };
            for tool in tools {
                let Some(kind) = tool.requires() else {
                    continue;
                };
                if !p.services.satisfies(kind) {
                    out.push(Finding {
                        code: "service_unmet",
                        severity: Severity::Error,
                        anchor: Anchor::Node {
                            workflow: wf_key.clone(),
                            node: node.id.clone(),
                        },
                        message: format!(
                            "`{}` needs the {} to be configured. Without it this compiles and \
                             then fails on the first call.",
                            tool.name,
                            kind.label()
                        ),
                    });
                }
            }
        }
    }
}

/// A member nothing delegates to. It still costs its caller a tool schema.
fn member_unreachable(p: &ProjectSchema, out: &mut Vec<Finding>) {
    // A team of one has nothing to delegate; that is not a fault.
    if p.team.is_trivial() {
        return;
    }
    // The entry member is the root of the tree; nothing delegates *to* an entry
    // point, and a member that delegates outward is itself a caller. Neither is
    // unreachable.
    let entry = p.team.members.first().map(|m| m.id.clone());
    for member in &p.team.members {
        if entry.as_deref() == Some(member.id.as_str()) {
            continue;
        }
        if p.team.is_coordinator(&member.id) {
            continue;
        }
        let in_swarm = p.team.swarms.iter().any(|s| s.members.contains(&member.id));
        if p.team.edges_into(&member.id).next().is_none() && !in_swarm {
            out.push(Finding {
                code: "member_unreachable",
                severity: Severity::Warning,
                anchor: Anchor::Member(member.id.clone()),
                message: format!(
                    "nothing delegates to `{}`, so it never runs — but it still costs its \
                     caller a tool schema.",
                    member.label
                ),
            });
        }
    }
}

/// A member reached for a return value that hands off onward.
///
/// After `transfer_to_agent` the callee owns the turn, so the caller that was
/// waiting for a reply never receives one. The two modes are individually
/// sound; the composition is not.
fn handoff_escape(p: &ProjectSchema, out: &mut Vec<Finding>) {
    for (i, edge) in p.team.edges.iter().enumerate() {
        if edge.mode != Reach::Handoff {
            continue;
        }
        let delegated_into = p
            .team
            .edges_into(&edge.from)
            .any(|e| e.mode == Reach::Delegate);
        if !delegated_into {
            continue;
        }
        let label = |id: &str| {
            p.team
                .members
                .iter()
                .find(|m| m.id == id)
                .map(|m| m.label.clone())
                .unwrap_or_else(|| id.to_string())
        };
        out.push(Finding {
            code: "handoff_escape",
            severity: Severity::Error,
            anchor: Anchor::Edge(i),
            message: format!(
                "`{}` is delegated to for a return value, then hands off to `{}`. After \
                 transfer_to_agent the callee owns the turn, so the caller never receives a reply.",
                label(&edge.from),
                label(&edge.to)
            ),
        });
    }
}

/// A construct the chosen runtime cannot express.
fn runtime_obstacle(p: &ProjectSchema, out: &mut Vec<Finding>) {
    if p.runtime != RuntimeTarget::Managed {
        return;
    }
    if let Err(obstacles) = plan_managed(p) {
        for o in obstacles {
            out.push(Finding {
                code: "runtime_obstacle",
                severity: Severity::Error,
                anchor: match &o.at {
                    Some(id) => Anchor::Member(id.clone()),
                    None => Anchor::Project,
                },
                message: format!(
                    "{} cannot run on the managed runtime: {}",
                    o.construct, o.reason
                ),
            });
        }
    }
}

/// A workflow defined but not reachable from the team.
fn orphan_workflow(p: &ProjectSchema, out: &mut Vec<Finding>) {
    for key in p.orphan_workflows() {
        out.push(Finding {
            code: "orphan_workflow",
            severity: Severity::Warning,
            anchor: Anchor::Project,
            message: format!(
                "workflow `{key}` is not reached by any member or subgraph, so nothing runs it."
            ),
        });
    }
}
