//! Scoring a case.
//!
//! Two of `adk_eval::EvaluationCriteria`'s four thresholds are computable
//! locally: trajectory is a set comparison and similarity is a string metric.
//! `semantic_match` and `rubric_quality` need a judge, so they are reported as
//! needing a model rather than given a number nobody measured.
//!
//! Requirement 6.2.

use super::{CaseOutcome, CaseSchema};
use crate::schema::{NodeKind, ProjectSchema};

/// Words, keeping internal dots so `acme.com` stays one token while a
/// sentence-final `archiving.` does not become a different word from
/// `archiving`.
fn tokens(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = lower.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_alphanumeric() {
            cur.push(c);
        } else if c == '.' && cur.chars().next().is_some() {
            // A dot is part of the token only when a word character follows.
            if chars.peek().is_some_and(|n| n.is_alphanumeric()) {
                cur.push(c);
            } else if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Share of the expectation's tokens present in the reply. The same family as
/// `adk_eval::ResponseMatchConfig`.
pub fn similarity(reply: &str, expected: &str) -> f64 {
    let want = tokens(expected);
    if want.is_empty() {
        return 1.0;
    }
    let have = tokens(reply);
    let hit = want.iter().filter(|t| have.contains(t)).count();
    hit as f64 / want.len() as f64
}

/// Ordered comparison of the calls the run *made* against the calls expected.
///
/// Deliberately not a comparison against the tools an agent *has*: capability
/// and trajectory are different questions, and conflating them fails every
/// "expect nothing called" case on an agent that merely has a tool attached.
pub fn trajectory(called: &[String], expected: &[String]) -> f64 {
    if expected.is_empty() {
        return if called.is_empty() { 1.0 } else { 0.0 };
    }
    let hit = expected
        .iter()
        .zip(called.iter())
        .filter(|(a, b)| a == b)
        .count();
    hit as f64 / expected.len().max(called.len()) as f64
}

/// Expected tools no agent in the project can reach.
fn unreachable(p: &ProjectSchema, expected: &[String]) -> Vec<String> {
    let available: Vec<&str> = p
        .workflows
        .values()
        .flat_map(|w| w.nodes.iter())
        .filter_map(|n| match &n.kind {
            NodeKind::Agent { tools, .. } => Some(tools),
            _ => None,
        })
        .flatten()
        .map(|t| t.name.as_str())
        .collect();
    expected
        .iter()
        .filter(|t| !available.contains(&t.as_str()))
        .cloned()
        .collect()
}

/// Score one case against the project.
pub fn score(p: &ProjectSchema, c: &CaseSchema) -> CaseOutcome {
    let sim = similarity(&c.scripted_response, &c.expect_text);
    let traj = trajectory(&c.scripted_calls, &c.expect_calls);
    let missing = unreachable(p, &c.expect_calls);
    CaseOutcome {
        id: c.id.clone(),
        trajectory: traj,
        similarity: sim,
        passed: missing.is_empty()
            && traj >= c.criteria.tool_trajectory
            && sim >= c.criteria.response_similarity,
        unreachable_tools: missing,
    }
}

/// Score every case in a project.
pub fn score_all(p: &ProjectSchema) -> Vec<CaseOutcome> {
    p.cases.iter().map(|c| score(p, c)).collect()
}
