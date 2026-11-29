//! The team → agent composition.
//!
//! Three primitives, chosen per edge rather than per member:
//!   Delegate → `AgentTool` wrapping the member's `GraphAgent`
//!   Handoff  → a sub-agent, reached through the auto-injected
//!              `transfer_to_agent`
//!   Swarm    → `ParallelAgent` over the members it holds
//!
//! The root is the coordinator when there is one, and otherwise the entry
//! member's own `GraphAgent`. Those are different things: tools and sub-agents
//! attach to an `LlmAgent`, and a `GraphAgent` cannot carry them — so treating
//! the first member as the coordinator emitted its workflow and never called
//! it.

use super::{CodegenError, escape::escape_rust_string, ident};
use crate::schema::*;

/// `GraphAgent::from_graph("key", build_key()?)` — one per use, because
/// `CompiledGraph` is not `Clone`.
fn graph_agent(key: &str) -> Result<String, CodegenError> {
    let id = ident(key, "workflow key")?;
    Ok(format!(
        "Arc::new(GraphAgent::from_graph(\"{}\", build_{id}()?)) as Arc<dyn Agent>",
        escape_rust_string(key)
    ))
}

pub fn emit(p: &ProjectSchema) -> Result<String, CodegenError> {
    let Some(entry) = p.team.members.first() else {
        return Err(CodegenError::Unresolved("the team has no members".into()));
    };

    // A team of one adds no wrapper: the member's workflow is the root. This is
    // what makes opening on the team plane safe.
    if p.team.is_trivial() {
        return Ok(format!(
            "    let root = {};\n\n",
            graph_agent(&entry.workflow)?
        ));
    }

    let mut out = String::new();
    let member_wf = |id: &str| -> Option<&str> {
        p.team
            .members
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.workflow.as_str())
    };

    for swarm in &p.team.swarms {
        let sw_ident = ident(&swarm.id, "swarm id")?;
        let mut parts = Vec::new();
        for m in &swarm.members {
            let wf = member_wf(m).ok_or_else(|| {
                CodegenError::Unresolved(format!("swarm names unknown member `{m}`"))
            })?;
            parts.push(graph_agent(wf)?);
        }
        out.push_str(&format!(
            "    let {sw_ident}: Arc<dyn Agent> = Arc::new(ParallelAgent::new(\n\
             \x20       \"{}\",\n\
             \x20       vec![{}],\n\
             \x20   ));\n",
            escape_rust_string(&swarm.label),
            parts.join(", ")
        ));
        if swarm.shared_state {
            out.push_str(
                "    // shared_state_enabled: members see each other's writes. Concurrent\n\
                 \x20   // writers to one key need a reducer, or the last write wins.\n",
            );
        }
    }

    // With no coordinator the entry member is still the root, and any edges it
    // has are between members rather than from a wrapper.
    let Some(coord) = &p.team.coordinator else {
        out.push_str(&format!(
            "    let root = {};\n\n",
            graph_agent(&entry.workflow)?
        ));
        return Ok(out);
    };

    let outgoing: Vec<&TeamEdge> = p.team.edges_from(&coord.id).collect();
    out.push_str(&super::provider::read_key(p.provider));
    out.push_str(&format!(
        "    let coordinator = LlmAgentBuilder::new(\"{}\")\n\
         \x20       .instruction(\"{}\")\n",
        escape_rust_string(&coord.label),
        escape_rust_string(&coord.instruction),
    ));
    out.push_str(&format!(
        "        // tool execution: {}\n",
        match p.team.execution {
            ToolExecutionStrategy::Sequential => "sequential",
            ToolExecutionStrategy::Parallel => "parallel — every delegate runs at once",
            ToolExecutionStrategy::Auto => "auto — read-only concurrency-safe tools run together",
        }
    ));

    for edge in &outgoing {
        let wf = member_wf(&edge.to).ok_or_else(|| {
            CodegenError::Unresolved(format!("edge names unknown member `{}`", edge.to))
        })?;
        match edge.mode {
            // Call and return: the caller keeps the turn.
            Reach::Delegate => out.push_str(&format!(
                "        .tool(Arc::new(AgentTool::new({})))\n",
                graph_agent(wf)?
            )),
            // Transfer: the member owns the rest of the turn. adk derives
            // transfer_targets from the sub-agents given here.
            Reach::Handoff => out.push_str(&format!("        .sub_agent({})\n", graph_agent(wf)?)),
        }
    }
    // Swarms the coordinator can call.
    for swarm in &p.team.swarms {
        let sw_ident = ident(&swarm.id, "swarm id")?;
        out.push_str(&format!(
            "        .tool(Arc::new(AgentTool::new({sw_ident}.clone())))\n"
        ));
    }
    out.push_str(&format!(
        "        .model({})\n        .build()?;\n",
        super::provider::model_expr(p.provider, &escape_rust_string(&coord.model))
    ));
    out.push_str("    let root: Arc<dyn Agent> = Arc::new(coordinator);\n\n");
    Ok(out)
}
