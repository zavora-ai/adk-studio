//! A project as a short readable document.
//!
//! This is a view for people and for agents that want the gist before they
//! open the JSON. It is generated from the project file and never read back.

use crate::store::LoadedProject;
use adk_studio_core::CanonicalAuthoringProject;

/// Front matter, then one section per component.
pub fn render(loaded: &LoadedProject) -> String {
    let document = &loaded.revision.bundle.project;
    let mut out = format!(
        "---\nproject: {}\nid: {}\nrevision: {}\nschema: {}\nchecksum: {}\n---\n\n# {}\n",
        yaml_scalar(&document.name),
        document.project_id,
        loaded.metadata.current_revision,
        document.schema_version,
        loaded.revision.executable_checksum.as_str(),
        document.name,
    );
    if !document.description.trim().is_empty() {
        out.push_str(&format!("\n{}\n", document.description.trim()));
    }

    match CanonicalAuthoringProject::from_bundle(&loaded.revision.bundle) {
        Ok(authoring) => {
            for agent in &authoring.agents {
                out.push_str(&format!("\n## {} · agent\n", agent.name));
                out.push_str(&format!("kind: {}\n", plain(&agent.kind)));
                if let Some(provider) = &agent.provider {
                    out.push_str(&format!("provider: {provider}\n"));
                }
                if let Some(model) = &agent.model {
                    out.push_str(&format!("model: {model}\n"));
                }
                let attached: Vec<&adk_studio_core::AuthoringToolset> = agent
                    .toolsets
                    .iter()
                    .filter_map(|id| authoring.toolsets.iter().find(|toolset| toolset.id == *id))
                    .collect();
                let servers: Vec<&str> = attached
                    .iter()
                    .filter(|toolset| toolset.builtin.is_none())
                    .map(|toolset| toolset.name.as_str())
                    .collect();
                if !servers.is_empty() {
                    out.push_str(&format!("tools: {}\n", servers.join(", ")));
                }
                if attached.iter().any(|toolset| toolset.builtin.as_deref() == Some(adk_studio_core::INSIGHT_ADAPTER)) {
                    out.push_str("draws: charts, metrics, forms and cards (A2UI, adk-ui insight)\n");
                } else if attached.iter().any(|toolset| toolset.builtin.as_deref() == Some(adk_studio_core::GENUI_FORMS_ADAPTER)) {
                    out.push_str("draws: forms and cards (A2UI)\n");
                }
                if attached.iter().any(|toolset| toolset.builtin.as_deref() == Some(adk_studio_core::WEB_SEARCH_ADAPTER)) {
                    out.push_str("searches the web: yes (the model provider's own search)\n");
                }
                if agent.ask_before_tools {
                    out.push_str("asks before using tools: yes\n");
                } else {
                    let asking: Vec<String> = agent
                        .ask_toolsets
                        .iter()
                        .filter_map(|approval| {
                            let server = authoring
                                .toolsets
                                .iter()
                                .find(|toolset| toolset.id == approval.toolset_id)?;
                            Some(if approval.tools.is_empty() {
                                server.name.clone()
                            } else {
                                format!("{} ({})", server.name, approval.tools.join(", "))
                            })
                        })
                        .collect();
                    if !asking.is_empty() {
                        out.push_str(&format!("asks before using: {}\n", asking.join("; ")));
                    }
                }
                if let Some(instruction) = &agent.instruction {
                    for line in instruction.trim().lines() {
                        out.push_str(&format!("> {line}\n"));
                    }
                }
            }
            for toolset in &authoring.toolsets {
                if let Some(adapter) = &toolset.builtin {
                    out.push_str(&format!(
                        "\n## {} · built in\nkey: {}\nadapter: {adapter}\n",
                        toolset.name, toolset.key
                    ));
                } else {
                match toolset.url.as_deref() {
                    Some(url) => {
                        out.push_str(&format!(
                            "\n## {} · remote tool server\nkey: {}\nurl: {url}\n",
                            toolset.name, toolset.key
                        ));
                        for header in &toolset.headers {
                            out.push_str(&format!(
                                "header: {}: {}<{}>\n",
                                header.name, header.prefix, header.credential
                            ));
                        }
                    }
                    None => out.push_str(&format!(
                        "\n## {} · tool server\nkey: {}\ncommand: {}\n",
                        toolset.name,
                        toolset.key,
                        std::iter::once(toolset.command.as_str())
                            .chain(toolset.arguments.iter().map(String::as_str))
                            .collect::<Vec<_>>()
                            .join(" ")
                    )),
                }
                }
                if !toolset.credentials.is_empty() {
                    out.push_str(&format!(
                        "credentials: {}\n",
                        toolset.credentials.join(", ")
                    ));
                }
                let users: Vec<&str> = authoring
                    .agents
                    .iter()
                    .filter(|agent| agent.toolsets.contains(&toolset.id))
                    .map(|agent| agent.name.as_str())
                    .collect();
                out.push_str(&format!(
                    "used by: {}\n",
                    if users.is_empty() {
                        "no agent".to_string()
                    } else {
                        users.join(", ")
                    }
                ));
            }
            for workflow in &authoring.workflows {
                describe_workflow(&mut out, &authoring, workflow);
            }
            for team in &authoring.teams {
                describe_team(&mut out, &authoring, team);
            }
            for entrypoint in &authoring.entrypoints {
                out.push_str(&format!(
                    "\n## {} · entrypoint\nkey: {}\nmode: {}\n",
                    entrypoint.name,
                    entrypoint.key,
                    plain(&entrypoint.mode)
                ));
                let runs = match (entrypoint.agent_id, entrypoint.workflow_id) {
                    (Some(id), _) => authoring
                        .agents
                        .iter()
                        .find(|agent| agent.id == id)
                        .map(|agent| format!("agent {}", agent.name)),
                    (None, Some(id)) => authoring
                        .workflows
                        .iter()
                        .find(|workflow| workflow.id == id)
                        .map(|workflow| format!("workflow {}", workflow.name)),
                    (None, None) => entrypoint.team_id.and_then(|id| {
                        authoring
                            .teams
                            .iter()
                            .find(|team| team.id == id)
                            .map(|team| format!("team {}", team.name))
                    }),
                };
                if let Some(runs) = runs {
                    out.push_str(&format!("runs: {runs}\n"));
                }
            }
        }
        // The editor's projection does not cover every component kind yet;
        // say what the project holds rather than nothing.
        Err(_) => {
            out.push_str("\n## Contents\n");
            for (label, count) in [
                ("agents", document.agents.len()),
                ("workflows", document.workflows.len()),
                ("teams", document.teams.len()),
                ("tools", document.tools.len()),
                ("toolsets", document.toolsets.len()),
                ("skills", document.skills.len()),
                ("guardrails", document.guardrails.len()),
                ("retrieval pipelines", document.retrieval_pipelines.len()),
                ("entrypoints", document.entrypoints.len()),
                ("evaluation suites", document.evaluation_suites.len()),
            ] {
                if count > 0 {
                    out.push_str(&format!("{label}: {count}\n"));
                }
            }
            for agent in document.agents.values() {
                out.push_str(&format!("\n## {} · agent\n", agent.name));
            }
            for workflow in document.workflows.values() {
                out.push_str(&format!("\n## {} · workflow\n", workflow.name));
            }
            for team in document.teams.values() {
                out.push_str(&format!("\n## {} · team\n", team.name));
            }
        }
    }
    out
}

/// A supervisor team as its coordinator and members, each with how the
/// coordinator reaches it.
fn describe_team(
    out: &mut String,
    authoring: &adk_studio_core::CanonicalAuthoringProject,
    team: &adk_studio_core::AuthoringTeam,
) {
    out.push_str(&format!("\n## {} · team\n", team.name));
    if !team.description.trim().is_empty() {
        out.push_str(&format!("{}\n", team.description.trim()));
    }
    let member_name = |id: &uuid::Uuid| {
        team.members
            .iter()
            .find(|member| member.id == *id)
            .map_or_else(|| id.to_string(), |member| member.name.clone())
    };
    out.push_str(&format!(
        "supervisor ({}), coordinator: {}\n",
        plain(&team.mode),
        member_name(&team.coordinator)
    ));
    for member in &team.members {
        let agent = authoring
            .agents
            .iter()
            .find(|agent| agent.id == member.agent_id)
            .map_or("(missing)", |agent| agent.name.as_str());
        let reached: Vec<String> = team
            .relationships
            .iter()
            .filter(|relationship| relationship.to == member.id)
            .map(|relationship| {
                format!(
                    "{} {}",
                    member_name(&relationship.from),
                    match relationship.interaction {
                        adk_studio_core::AuthoringTeamInteraction::Delegate => "delegates",
                        adk_studio_core::AuthoringTeamInteraction::Handoff => "hands off",
                    }
                )
            })
            .collect();
        out.push_str(&format!(
            "- {} ({}) runs agent {agent}{}\n",
            member.name,
            member.role,
            if reached.is_empty() { String::new() } else { format!("; {}", reached.join(", ")) }
        ));
    }
}

/// A workflow as its steps in order, each with where it goes next.
fn describe_workflow(
    out: &mut String,
    authoring: &adk_studio_core::CanonicalAuthoringProject,
    workflow: &adk_studio_core::AuthoringWorkflow,
) {
    use adk_studio_core::{AuthoringWorkflowEdge, AuthoringWorkflowNodeKind, AuthoringWorkflowRouter};
    out.push_str(&format!("\n## {} · workflow\n", workflow.name));
    if !workflow.description.trim().is_empty() {
        out.push_str(&format!("{}\n", workflow.description.trim()));
    }
    let key = |id: &uuid::Uuid| {
        workflow
            .nodes
            .iter()
            .find(|node| node.id == *id)
            .map_or_else(|| id.to_string(), |node| node.key.clone())
    };
    let target = |id: &Option<uuid::Uuid>| id.as_ref().map_or_else(|| "end".to_string(), key);
    let starts: Vec<String> = workflow
        .edges
        .iter()
        .filter_map(|edge| match edge {
            AuthoringWorkflowEdge::Entry { targets } => Some(targets.iter().map(key)),
            _ => None,
        })
        .flatten()
        .collect();
    out.push_str(&format!(
        "start: {}\n",
        if starts.is_empty() { "none".to_string() } else { starts.join(", ") }
    ));
    for node in &workflow.nodes {
        let what = match node.kind {
            AuthoringWorkflowNodeKind::Agent => format!(
                "agent {}",
                node.agent_id
                    .and_then(|id| authoring.agents.iter().find(|agent| agent.id == id))
                    .map_or("(missing)", |agent| agent.name.as_str())
            ),
            AuthoringWorkflowNodeKind::Passthrough => "pass".to_string(),
            kind => plain(&kind),
        };
        let mut next = Vec::new();
        for edge in &workflow.edges {
            match edge {
                AuthoringWorkflowEdge::Direct { source, target: to } if *source == node.id => {
                    next.push(target(to));
                }
                AuthoringWorkflowEdge::Conditional {
                    source,
                    router,
                    routes,
                } if *source == node.id => {
                    let on = match router {
                        AuthoringWorkflowRouter::StateField { field } => format!("text in {field}"),
                        AuthoringWorkflowRouter::BooleanField { field } => format!("{field} true or false"),
                        AuthoringWorkflowRouter::MaximumIterations { maximum } => {
                            format!("up to {maximum} iterations")
                        }
                        AuthoringWorkflowRouter::ErrorPresence => "whether a step failed".to_string(),
                    };
                    let routes: Vec<String> = routes
                        .iter()
                        .map(|route| format!("{} -> {}", route.label, target(&route.target)))
                        .collect();
                    next.push(format!("by {on} ({})", routes.join("; ")));
                }
                _ => {}
            }
        }
        out.push_str(&format!(
            "- {} ({what}) -> {}\n",
            node.key,
            if next.is_empty() { "nothing".to_string() } else { next.join(", ") }
        ));
    }
}

/// A serde enum value as its plain wire name (`llm_conditional`), not Rust's.
fn plain<T: serde::Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => name,
        Ok(other) => other.to_string(),
        Err(_) => String::new(),
    }
}

fn yaml_scalar(value: &str) -> String {
    if value.is_empty() || value.contains([':', '#', '\n', '"', '\'']) || value.trim() != value {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        value.to_string()
    }
}
