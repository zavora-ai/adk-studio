//! Agent Markup Language — the project as a readable document.
//!
//! YAML frontmatter plus Markdown body, the shape `adk-skill` uses for
//! `.skill.md`. Generated in Rust rather than the UI so there is one
//! serialisation, and so the frontmatter can be asserted to actually parse.
//!
//! The verbs are load-bearing: a subgraph `uses` a workflow (containment); a
//! team member is `calls`ed (an RPC-shaped delegation); those are different
//! relationships and the document says which.

use crate::schema::*;

/// Render one scope: the team, or a single workflow.
pub fn render(p: &ProjectSchema, scope: Option<&str>) -> String {
    match scope {
        None => team(p),
        Some(key) => workflow(p, key),
    }
}

fn yaml_escape(s: &str) -> String {
    // A plain scalar cannot contain these safely; quote and escape instead.
    if s.is_empty() || s.contains([':', '#', '\n', '"', '\'']) || s.trim() != s {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        s.to_string()
    }
}

fn services_block(p: &ProjectSchema) -> String {
    let mut out = String::new();
    let mut any = false;
    let mut push = |line: String| {
        out.push_str(&line);
    };
    if p.services.artifact != ArtifactBackend::None {
        any = true;
        push(format!(
            "  artifact: {}\n",
            serde_plain(&p.services.artifact)
        ));
    }
    if let Some(rag) = &p.services.rag {
        any = true;
        // A scalar cannot carry an indented block, so retrieval nests.
        push(format!(
            "  rag:\n    store: {}\n    chunk: {}\n    overlap: {}\n    top_k: {}\n    \
             min_score: {}\n    embedder: {}\n",
            serde_plain(&rag.store),
            rag.config.chunk_size,
            rag.config.chunk_overlap,
            rag.config.top_k,
            rag.config.similarity_threshold,
            serde_plain(&rag.embedder),
        ));
    }
    if p.services.memory != MemoryBackend::None {
        any = true;
        push(format!("  memory: {}\n", serde_plain(&p.services.memory)));
    }
    if let Some(t) = &p.services.telemetry {
        any = true;
        push(format!("  telemetry: {}\n", yaml_escape(&t.otlp_endpoint)));
    }
    if any {
        format!("services:\n{out}")
    } else {
        String::new()
    }
}

/// Serialise a snake_case serde enum to its wire spelling.
fn serde_plain<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|j| j.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn team(p: &ProjectSchema) -> String {
    let mut o = String::from("---\n");
    o.push_str(&format!("name: {}\n", yaml_escape(&p.team.label)));
    o.push_str("kind: team\n");
    o.push_str(&format!("runtime: {}\n", serde_plain(&p.runtime)));
    if !p.description.is_empty() {
        o.push_str(&format!("description: {}\n", yaml_escape(&p.description)));
    }
    o.push_str(&format!("execution: {}\n", serde_plain(&p.team.execution)));
    o.push_str(&format!("max_depth: {}\n", p.team.max_depth));
    o.push_str(&format!(
        "shared_guardrails: {}\n",
        p.team.shared_guardrails
    ));
    o.push_str(&services_block(p));
    o.push_str("---\n\n");

    if let Some(c) = &p.team.coordinator {
        o.push_str(&format!("## {} · coordinator\n", c.label));
        o.push_str(&format!("model: {}\n\n> {}\n\n", c.model, c.instruction));
    }

    for m in &p.team.members {
        let wf = p.workflows.get(&m.workflow);
        o.push_str(&format!("## {} · member\n", m.label));
        // `contains` rather than `calls`: a member *is* a workflow.
        o.push_str(&format!(
            "contains: ./{}.agent.md\nnodes: {}\n",
            wf.map(|w| w.label.as_str()).unwrap_or(&m.workflow),
            wf.map(|w| w
                .nodes
                .iter()
                .filter(|n| !matches!(n.kind, NodeKind::Start | NodeKind::End))
                .count())
                .unwrap_or(0)
        ));
        let reached: Vec<String> = p
            .team
            .edges_into(&m.id)
            .map(|e| format!("{} {}", serde_plain(&e.mode), e.from))
            .collect();
        if reached.is_empty() {
            o.push_str("reached_by: nothing\n");
        } else {
            o.push_str(&format!("reached_by: {}\n", reached.join(", ")));
        }
        o.push('\n');
    }

    for s in &p.team.swarms {
        o.push_str(&format!("## {} · swarm\n", s.label));
        o.push_str(&format!(
            "parallel: {}\nshared_state: {}\n\n",
            s.members.join(", "),
            s.shared_state
        ));
    }

    if !p.team.edges.is_empty() {
        o.push_str("## delegation\n");
        for e in &p.team.edges {
            o.push_str(&format!("{} —{}→ {}\n", e.from, serde_plain(&e.mode), e.to));
        }
    }
    o
}

fn workflow(p: &ProjectSchema, key: &str) -> String {
    let Some(w) = p.workflows.get(key) else {
        return format!("---\nname: {key}\nkind: workflow\nerror: not found\n---\n");
    };
    let mut o = String::from("---\n");
    o.push_str(&format!("name: {}\n", yaml_escape(&w.label)));
    o.push_str("kind: workflow\n");
    if !w.description.is_empty() {
        o.push_str(&format!("description: {}\n", yaml_escape(&w.description)));
    }
    if !w.channels.is_empty() {
        o.push_str(&format!("channels: [{}]\n", w.channels.join(", ")));
    }
    o.push_str(&services_block(p));
    o.push_str("---\n\n");

    for n in &w.nodes {
        match &n.kind {
            NodeKind::Start | NodeKind::End => continue,
            NodeKind::Agent {
                model,
                instruction,
                tools,
            } => {
                o.push_str(&format!("## {} · agent\nmodel: {model}\n", n.label));
                if !tools.is_empty() {
                    o.push_str(&format!(
                        "tools: {}\n",
                        tools
                            .iter()
                            .map(|t| t.name.clone())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                // An empty instruction must not draw an empty quote: the
                // default agent has none yet, and a blank styled bar reads as a
                // rendering fault rather than an absence.
                if instruction.trim().is_empty() {
                    o.push('\n');
                } else {
                    o.push_str(&format!("\n> {instruction}\n\n"));
                }
            }
            NodeKind::Subgraph { workflow } => {
                o.push_str(&format!("## {} · subgraph\n", n.label));
                // `uses` is containment, checked when the parent compiles.
                o.push_str(&format!(
                    "uses: ./{}.agent.md\n",
                    p.workflows
                        .get(workflow)
                        .map(|c| c.label.as_str())
                        .unwrap_or(workflow)
                ));
                for port in &n.ports {
                    match port.side {
                        PortSide::In => {
                            o.push_str(&format!("in:  {} → {}\n", port.parent, port.child))
                        }
                        PortSide::Out => {
                            o.push_str(&format!("out: {} ← {}\n", port.child, port.parent))
                        }
                    }
                }
                o.push('\n');
            }
            NodeKind::Remote { agent, environment } => {
                o.push_str(&format!("## {} · remote\n", n.label));
                // `calls` is an RPC: the callee owns its own tools and vault.
                o.push_str(&format!("calls: managed://{agent}\nenv: {environment}\n\n"));
            }
            NodeKind::Action { action } => {
                o.push_str(&format!("## {} · {action}\n", n.label));
                for (k, v) in &n.config {
                    if !v.is_empty() {
                        o.push_str(&format!("{k}: {}\n", yaml_escape(v)));
                    }
                }
                o.push('\n');
            }
            NodeKind::Trigger { mode } => {
                o.push_str(&format!("## {} · trigger\nmode: {mode}\n\n", n.label));
            }
        }
    }

    if !w.edges.is_empty() {
        o.push_str("## flow\n");
        let label = |id: &str| {
            w.nodes
                .iter()
                .find(|n| n.id == id)
                .map(|n| n.label.clone())
                .unwrap_or_else(|| id.to_string())
        };
        for e in &w.edges {
            o.push_str(&format!(
                "{} → {}{}\n",
                label(&e.from),
                label(&e.to),
                if e.channel.is_empty() {
                    String::new()
                } else {
                    format!("  ({})", e.channel)
                }
            ));
        }
    }
    o
}
