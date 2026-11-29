//! One workflow → one builder function returning a `CompiledGraph`.
//!
//! A function rather than an inline `let`, because `CompiledGraph` is not
//! `Clone` and the two consumers want it differently: `GraphAgent::from_graph`
//! takes it **by value**, while `SubgraphNode::new` takes an
//! `Arc<CompiledGraph>`. A workflow used as both a team member and a subgraph
//! therefore needs two compilations, and a function makes that possible without
//! pretending the graph can be shared.

use super::{CodegenError, escape::escape_rust_string, ident};
use crate::schema::*;

/// A node kind that becomes a node in the compiled graph.
///
/// START and END are the graph's own terminals rather than steps, and a trigger
/// says how a run *begins* rather than doing work — so `start → trigger → agent
/// → end` is two graph edges, `START → agent` and `agent → END`, not four.
fn is_step(kind: &NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Agent { .. } | NodeKind::Subgraph { .. } | NodeKind::Action { .. }
    )
}

/// Where an edge lands once the non-step nodes are contracted away.
#[derive(PartialEq, Eq)]
enum Landing {
    Step(String),
    End,
}

/// Steps reachable from `from`, passing through the nodes that are not steps.
///
/// `seen` guards a cycle among non-step nodes, which would otherwise recurse
/// forever on a graph the author is free to draw.
fn landings(wf: &WorkflowSchema, from: &str, seen: &mut Vec<String>) -> Vec<Landing> {
    if seen.iter().any(|s| s == from) {
        return Vec::new();
    }
    seen.push(from.to_string());
    let mut out = Vec::new();
    for e in wf.edges.iter().filter(|e| e.from == from) {
        match wf.nodes.iter().find(|n| n.id == e.to) {
            Some(n) if matches!(n.kind, NodeKind::End) => out.push(Landing::End),
            Some(n) if is_step(&n.kind) => out.push(Landing::Step(e.to.clone())),
            // A trigger is a pass-through: the step after it is where the graph
            // really starts.
            Some(_) => out.extend(landings(wf, &e.to, seen)),
            None => {}
        }
    }
    out
}

/// Emit `fn build_<key>() -> anyhow::Result<CompiledGraph>`.
pub fn emit(key: &str, wf: &WorkflowSchema, p: &ProjectSchema) -> Result<String, CodegenError> {
    let wf_ident = ident(key, "workflow key")?;
    let mut out = String::new();

    out.push_str(&format!(
        "/// Workflow `{}`.\nfn build_{wf_ident}() -> anyhow::Result<CompiledGraph> {{\n",
        super::escape::escape_rust_comment(&wf.label)
    ));

    // The provider key every agent here needs. Read once per builder so the
    // function is self-contained.
    if wf.agents().next().is_some() {
        out.push_str(&super::provider::read_key(p.provider));
    }

    for node in &wf.nodes {
        let NodeKind::Agent {
            model,
            instruction,
            tools,
        } = &node.kind
        else {
            continue;
        };
        let node_ident = ident(&node.id, "node id")?;
        out.push_str(&format!(
            "    let {node_ident} = LlmAgentBuilder::new(\"{}\")\n\
             \x20       .instruction(\"{}\")\n",
            escape_rust_string(&node.id),
            escape_rust_string(instruction),
        ));
        for tool in tools {
            let constructor = tool_ctor(&tool.key, &tool.name)?;
            out.push_str(&format!("        .tool(Arc::new({constructor}))\n"));
        }
        out.push_str(&format!(
            "        .model({})\n        .build()?;\n",
            super::provider::model_expr(p.provider, &escape_rust_string(model))
        ));
    }

    // Subgraph children are compiled here, since each parent needs its own Arc.
    for node in &wf.nodes {
        let NodeKind::Subgraph { workflow } = &node.kind else {
            continue;
        };
        if !p.workflows.contains_key(workflow) {
            return Err(CodegenError::MissingWorkflow(workflow.clone()));
        }
        let node_ident = ident(&node.id, "node id")?;
        let child = ident(workflow, "workflow key")?;
        out.push_str(&format!(
            "    let {node_ident}_child = Arc::new(build_{child}()?);\n"
        ));
    }

    // Action configuration, validated against adk_action::ActionNodeConfig
    // before it is written. An action whose shape the runtime would reject
    // fails here, where it can still be fixed.
    for node in &wf.nodes {
        let NodeKind::Action { action } = &node.kind else {
            continue;
        };
        let node_ident = ident(&node.id, "node id")?;
        let doc = super::action::validate(node, action)
            .map_err(|p| CodegenError::Unresolved(format!("`{}`: {}", p.node, p.reason)))?;
        out.push_str(&format!(
            "    let {node_ident}_config: ActionNodeConfig =\n        serde_json::from_str({})?;\n",
            super::escape::raw_string_literal(&doc)
        ));
    }

    out.push_str("    let graph = StateGraph::new(StateSchema::new())\n");
    for node in &wf.nodes {
        match &node.kind {
            NodeKind::Agent { .. } => {
                let node_ident = ident(&node.id, "node id")?;
                out.push_str(&format!(
                    "        .add_node(AgentNode::new(Arc::new({node_ident}) as Arc<dyn Agent>))\n"
                ));
            }
            NodeKind::Subgraph { .. } => {
                let node_ident = ident(&node.id, "node id")?;
                out.push_str(&format!(
                    "        .add_node(SubgraphNode::new(\"{}\", {node_ident}_child)",
                    escape_rust_string(&node.id)
                ));
                // Channel mappings are checked when the parent compiles, which
                // is what turns a wiring mistake into a build error.
                for port in &node.ports {
                    match port.side {
                        PortSide::In => out.push_str(&format!(
                            "\n            .with_input(\"{}\", \"{}\")",
                            escape_rust_string(&port.parent),
                            escape_rust_string(&port.child)
                        )),
                        PortSide::Out => out.push_str(&format!(
                            "\n            .with_output(\"{}\", \"{}\")",
                            escape_rust_string(&port.child),
                            escape_rust_string(&port.parent)
                        )),
                    }
                }
                out.push_str(")\n");
            }
            NodeKind::Action { action } => {
                // The configuration a user set has to survive into the project,
                // or the panel was theatre. ActionNodeExecutor takes it as a
                // declarative map, so it is emitted rather than hand-unrolled.
                let node_ident = ident(&node.id, "node id")?;
                let _ = action;
                out.push_str(&format!(
                    "        .add_node(ActionNodeExecutor::new({node_ident}_config))\n"
                ));
            }
            NodeKind::Remote { agent, .. } => {
                // A comment is not a node. Emitting one and then wiring edges to
                // it produced a graph that referenced a node never added, so
                // this refuses instead of generating something unrunnable.
                return Err(CodegenError::Unresolved(format!(
                    "`{}` is a remote agent, and calling one from generated code is \
                     not implemented yet — remove it or run this workflow as a \
                     managed agent",
                    agent
                )));
            }
            NodeKind::Start | NodeKind::End | NodeKind::Trigger { .. } => {}
        }
    }
    // Edges, with the non-step nodes contracted away. The previous version
    // skipped every edge touching `start`, `end` or `entry`, which meant nothing
    // ever declared an entry point: the graph compiled and then refused to run
    // with "No entry point defined (missing edge from START)". `add_edge(START,
    // node)` *is* how an entry is declared.
    let mut lines: Vec<String> = Vec::new();
    for n in wf
        .nodes
        .iter()
        .filter(|n| matches!(n.kind, NodeKind::Start))
    {
        for landing in landings(wf, &n.id, &mut Vec::new()) {
            if let Landing::Step(to) = landing {
                lines.push(format!(
                    "        .add_edge(START, \"{}\")\n",
                    escape_rust_string(&to)
                ));
            }
        }
    }
    // A graph with no entry cannot run, and that is decidable here rather than
    // at the first turn.
    if lines.is_empty() && wf.nodes.iter().any(|n| is_step(&n.kind)) {
        return Err(CodegenError::Unresolved(format!(
            "`{key}` has no way in: nothing connects START to a step, so the graph \
             would compile and then refuse to run"
        )));
    }
    for n in wf.nodes.iter().filter(|n| is_step(&n.kind)) {
        let from = escape_rust_string(&n.id);
        for landing in landings(wf, &n.id, &mut Vec::new()) {
            let line = match landing {
                Landing::Step(to) => {
                    format!(
                        "        .add_edge(\"{from}\", \"{}\")\n",
                        escape_rust_string(&to)
                    )
                }
                Landing::End => format!("        .add_edge(\"{from}\", END)\n"),
            };
            // Two paths can contract onto one edge; the graph wants it once.
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
    }
    for line in lines {
        out.push_str(&line);
    }
    out.push_str("        .compile()?;\n    Ok(graph)\n}\n");
    Ok(out)
}

/// Constructor for a tool, by palette key.
fn tool_ctor(key: &str, name: &str) -> Result<String, CodegenError> {
    match key {
        // `google_search` is the stable key used by the checked-in v1
        // templates; `t_gsearch` is the studio-next palette key.
        "google_search" | "t_gsearch" => Ok("GoogleSearchTool::new()".to_string()),
        "art_load" => Ok("LoadArtifactsTool::new()".to_string()),
        _ => Err(CodegenError::Unresolved(format!(
            "tool `{name}` (`{key}`) has no native Rust emitter; remove it or select a target that supports it"
        ))),
    }
}
