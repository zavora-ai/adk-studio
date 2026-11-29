//! One template format.
//!
//! v2 had three disjoint systems: a TypeScript catalog of 26 with real graphs
//! and no metadata, two JSON files on disk, and a 197-row database catalog with
//! rich metadata and *no graph at all* — so the catalog people browsed could not
//! produce a working agent, and the one that could was invisible.
//!
//! A template here carries both. `project: None` marks a catalog entry that has
//! metadata but no graph yet: browsable, honestly not deployable, and labelled
//! so rather than failing after it is chosen.
//!
//! Requirement 1.4.

use crate::schema::ProjectSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Maturity {
    Experimental,
    Standard,
    Advanced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    Low,
    Medium,
    High,
}

/// What a template needs before it can run. Declared, so the catalog can filter
/// honestly instead of letting someone open a template their plan cannot build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Needs {
    /// Plan capabilities, e.g. `custom_code`.
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// Credential names the project expects in the vault.
    #[serde(default)]
    pub credentials: Vec<String>,
    /// Project services that must be configured.
    #[serde(default)]
    pub services: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Template {
    pub id: String,
    pub name: String,
    pub description: String,
    pub vertical: String,
    pub category: String,
    pub maturity: Maturity,
    pub risk: Risk,
    #[serde(default)]
    pub needs: Needs,
    /// The graph. `None` is a catalog entry awaiting one — browsable, not
    /// deployable, and reported as such.
    #[serde(default)]
    pub project: Option<ProjectSchema>,
}

impl Template {
    /// Whether choosing this template produces a working project.
    pub fn deployable(&self) -> bool {
        self.project
            .as_ref()
            .is_some_and(|project| crate::codegen::generate(project).is_ok())
    }

    /// A runtime-specific reason the preserved graph cannot currently be
    /// produced. Keeping the graph is useful migration evidence; advertising
    /// it as runnable would be silent degradation.
    fn runtime_blocker(&self) -> Option<String> {
        self.project
            .as_ref()
            .and_then(|project| crate::codegen::generate(project).err())
            .map(|error| format!("this template is preserved but not runnable yet: {error}"))
    }

    /// Capabilities this template needs that the plan does not grant.
    pub fn missing_capabilities(&self, granted: &[String]) -> Vec<String> {
        self.needs
            .capabilities
            .iter()
            .filter(|c| !granted.contains(c))
            .cloned()
            .collect()
    }

    /// Why this template cannot be used here, if it cannot. Reported before it
    /// is opened, not after.
    pub fn unavailable(&self, granted: &[String]) -> Option<String> {
        if self.project.is_none() {
            return Some(
                "this catalog entry has no workflow yet, so it can be read but not deployed".into(),
            );
        }
        let missing = self.missing_capabilities(granted);
        if !missing.is_empty() {
            return Some(format!(
                "your plan does not include: {}",
                missing.join(", ")
            ));
        }
        self.runtime_blocker()
    }
}

/// The built-in catalog. Small and real: each entry either carries a graph or
/// says it does not.
pub fn builtin() -> Vec<Template> {
    vec![
        Template {
            id: "lead_intake".into(),
            name: "Lead intake and routing".into(),
            description:
                "Classifies an inbound lead, enriches it, and routes qualified leads to sales."
                    .into(),
            vertical: "sales-marketing".into(),
            category: "Triage".into(),
            maturity: Maturity::Standard,
            risk: Risk::Low,
            needs: Needs {
                credentials: vec!["GEMINI_API_KEY".into()],
                ..Default::default()
            },
            project: Some(lead_intake()),
        },
        Template {
            id: "guardrailed_intake".into(),
            name: "Guardrailed intake".into(),
            description: "Redacts PII inbound and validates the shape of what goes out.".into(),
            vertical: "customer-service".into(),
            category: "Compliance".into(),
            maturity: Maturity::Advanced,
            risk: Risk::Medium,
            needs: Needs {
                credentials: vec!["GEMINI_API_KEY".into()],
                ..Default::default()
            },
            project: Some(guardrailed()),
        },
        Template {
            id: "retrieval_assistant".into(),
            name: "Retrieval assistant".into(),
            description: "Answers from an indexed corpus rather than from the model alone.".into(),
            vertical: "engineering".into(),
            category: "Knowledge".into(),
            maturity: Maturity::Standard,
            risk: Risk::Low,
            needs: Needs {
                credentials: vec!["GEMINI_API_KEY".into()],
                services: vec!["rag".into()],
                ..Default::default()
            },
            project: Some(retrieval()),
        },
        Template {
            id: "pcb_defect_triage".into(),
            name: "PCB defect triage".into(),
            description: "Classifies PCB defects from inspection records and routes for review."
                .into(),
            vertical: "electronics".into(),
            category: "Manufacturing quality".into(),
            maturity: Maturity::Advanced,
            risk: Risk::High,
            needs: Needs {
                capabilities: vec!["custom_code".into()],
                credentials: vec!["AOI_API_KEY".into()],
                ..Default::default()
            },
            // A catalog entry from the vertical list that has no graph yet. It
            // is browsable and says so rather than failing once chosen.
            project: None,
        },
    ]
}

fn agent(id: &str, label: &str, instruction: &str, tools: Vec<&str>) -> crate::schema::NodeSchema {
    use crate::schema::*;
    NodeSchema {
        id: id.into(),
        label: label.into(),
        kind: NodeKind::Agent {
            model: "gemini-2.5-flash".into(),
            instruction: instruction.into(),
            tools: tools
                .into_iter()
                .map(|t| ToolRef {
                    key: t.into(),
                    name: t.into(),
                })
                .collect(),
        },
        ports: Vec::new(),
        config: Default::default(),
        position: (360.0, 180.0),
    }
}

fn lead_intake() -> ProjectSchema {
    let mut p = ProjectSchema::new("Lead intake");
    p.description = "Classifies an inbound lead and routes it.".into();
    let wf = p.workflows.get_mut("main").expect("main");
    wf.channels = vec!["lead".into()];
    wf.nodes.push(agent(
        "intake",
        "Intake",
        "Classify the lead. Extract company, domain and intent. Return nothing you were not given.",
        vec!["t_url"],
    ));
    wf.edges.push(crate::schema::EdgeSchema {
        from: "entry".into(),
        to: "intake".into(),
        channel: "payload".into(),
    });
    p.cases = vec![crate::eval::CaseSchema {
        id: "qualified".into(),
        description: "A named company with a domain is qualified".into(),
        input: "Acme Corp, acme.com, wants a demo".into(),
        scripted_response: "Qualified: Acme Corp, acme.com, demo.".into(),
        scripted_calls: vec!["t_url".into()],
        expect_text: "qualified acme corp acme.com demo".into(),
        expect_calls: vec!["t_url".into()],
        criteria: Default::default(),
        tags: vec![],
    }];
    p
}

fn guardrailed() -> ProjectSchema {
    let mut p = ProjectSchema::new("Guardrailed intake");
    p.description = "Redacts PII inbound and validates output shape.".into();
    let wf = p.workflows.get_mut("main").expect("main");
    wf.channels = vec!["clean".into()];
    wf.nodes.push(agent(
        "intake",
        "Intake",
        "Summarise the request. Do not repeat any personal data you were given.",
        vec![],
    ));
    wf.edges.push(crate::schema::EdgeSchema {
        from: "entry".into(),
        to: "intake".into(),
        channel: "raw".into(),
    });
    p.cases = vec![crate::eval::CaseSchema {
        id: "no_pii_echo".into(),
        description: "It does not echo an email address back".into(),
        input: "I am ada@example.com and I need help".into(),
        scripted_response: "A customer needs help with their account.".into(),
        scripted_calls: vec![],
        expect_text: "customer needs help".into(),
        expect_calls: vec![],
        criteria: Default::default(),
        tags: vec![],
    }];
    p
}

fn retrieval() -> ProjectSchema {
    use crate::schema::*;
    let mut p = ProjectSchema::new("Retrieval assistant");
    p.description = "Answers from an indexed corpus.".into();
    // The template declares the service it needs, so the project arrives
    // configured rather than failing on the retriever's first call.
    p.services.rag = Some(RagService {
        store: RagStore::InMemory,
        config: RagConfig::default(),
        embedder: Embedder::default(),
    });
    let wf = p.workflows.get_mut("main").expect("main");
    wf.channels = vec!["answer".into()];
    wf.nodes.push(agent(
        "answer",
        "Answer",
        "Answer only from the retrieved passages. If they do not cover it, say so.",
        vec!["mem_rag"],
    ));
    wf.edges.push(EdgeSchema {
        from: "entry".into(),
        to: "answer".into(),
        channel: "question".into(),
    });
    p
}
