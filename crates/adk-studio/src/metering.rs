//! Token and cost estimation.
//!
//! Two rules, both learned from the inherited implementation:
//!
//! 1. A pre-run figure is a **ceiling**, not a prediction. Input is derived from
//!    the instruction, the tool schemas and per-call overhead; output is bounded
//!    by max tokens rather than multiplied by an invented completion ratio.
//!
//! 2. `price` returns `Option`. `ep-engine`'s `MeteringService` falls back to
//!    $1/$3 per million for any model outside a six-row table, which invents a
//!    rate for most reachable models and bills local Ollama — which is free —
//!    as paid. A dash is more useful than a plausible fiction.
//!
//! Requirement 8.1, design §8.

use crate::schema::{NodeKind, ProjectSchema};
use adk_model::pricing::PricingCatalog;

/// USD per million tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Price {
    pub input: f64,
    pub output: f64,
}

/// Price for a model today, or `None` when there is no published rate for it.
///
/// Rates come from adk-model's price list, so they follow the ADK-Rust version
/// Studio is built with.
pub fn price(model: &str) -> Option<Price> {
    // Local inference is genuinely free; billing it is the sharpest case
    // against a silent fallback.
    if model.starts_with("ollama/") {
        return Some(Price {
            input: 0.0,
            output: 0.0,
        });
    }
    let listed = PricingCatalog::standard().lookup(None, model)?;
    let rates = listed.rates_for(0, chrono::Utc::now().date_naive());
    Some(Price {
        input: rates.input,
        output: rates.output,
    })
}

/// chars/4, the usual rough rule.
fn approx_tokens(text: &str) -> usize {
    text.chars().count().div_ceil(4)
}

const CALL_OVERHEAD: usize = 380;
const TOOL_SCHEMA: usize = 120;
/// Bound used when an agent declares no max — mirrors the ADK default.
const DEFAULT_MAX_OUTPUT: usize = 2048;

#[derive(Debug, Clone, PartialEq)]
pub struct AgentCeiling {
    pub node: String,
    pub model: String,
    pub input: usize,
    /// A ceiling: what the model may emit, not what it will.
    pub output: usize,
    /// `None` when the model has no published rate.
    pub cost: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Estimate {
    pub agents: Vec<AgentCeiling>,
    pub input: usize,
    pub output: usize,
    /// `None` when *any* agent is unpriced — a partial total reads as complete.
    pub cost: Option<f64>,
    /// Models with no published rate.
    pub unpriced: Vec<String>,
    /// Remote calls, excluded because the callee owns its model and instruction
    /// so this project cannot bound them.
    pub remote_calls: Vec<String>,
}

impl Estimate {
    /// Rendered cost. A dash where a number would be invented.
    pub fn cost_label(&self) -> String {
        match self.cost {
            Some(c) if c < 0.01 => format!("≤ ${c:.4}"),
            Some(c) => format!("≤ ${c:.3}"),
            None => "—".to_string(),
        }
    }
}

/// Bound one run of the project.
pub fn estimate(p: &ProjectSchema) -> Estimate {
    let mut agents = Vec::new();
    let mut remote_calls = Vec::new();
    let mut unpriced = Vec::new();

    for key in p.reachable_workflows() {
        let Some(wf) = p.workflows.get(key) else {
            continue;
        };
        for node in &wf.nodes {
            match &node.kind {
                NodeKind::Agent {
                    model,
                    instruction,
                    tools,
                } => {
                    let input =
                        approx_tokens(instruction) + CALL_OVERHEAD + tools.len() * TOOL_SCHEMA;
                    let output = DEFAULT_MAX_OUTPUT;
                    let cost = price(model)
                        .map(|pr| input as f64 / 1e6 * pr.input + output as f64 / 1e6 * pr.output);
                    if cost.is_none() && !unpriced.contains(model) {
                        unpriced.push(model.clone());
                    }
                    agents.push(AgentCeiling {
                        node: node.id.clone(),
                        model: model.clone(),
                        input,
                        output,
                        cost,
                    });
                }
                NodeKind::Remote { agent, .. } => remote_calls.push(agent.clone()),
                _ => {}
            }
        }
    }

    let input = agents.iter().map(|a| a.input).sum();
    let output = agents.iter().map(|a| a.output).sum();
    // A total that silently omits an unpriced agent reads as complete when it
    // is not, so the whole figure is withheld.
    let cost = if unpriced.is_empty() {
        Some(agents.iter().filter_map(|a| a.cost).sum())
    } else {
        None
    };

    Estimate {
        agents,
        input,
        output,
        cost,
        unpriced,
        remote_calls,
    }
}
