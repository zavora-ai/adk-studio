//! Baseline and regression.
//!
//! The difference between "does it pass?" and "did my change make it better?".
//! Shaped after `adk_eval::baseline::{Baseline, Regression}`.
//!
//! Requirements 6.3, 6.4.

use super::CaseOutcome;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Stored scores, per case.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Baseline {
    pub scores: BTreeMap<String, (f64, f64)>,
}

impl Baseline {
    pub fn from(outcomes: &[CaseOutcome]) -> Self {
        Self {
            scores: outcomes
                .iter()
                .map(|o| (o.id.clone(), (o.trajectory, o.similarity)))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Regression {
    pub metric_name: &'static str,
    pub case_id: String,
    pub baseline_value: f64,
    pub current_value: f64,
    pub delta: f64,
}

/// What a run says about a change.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub passed: usize,
    pub total: usize,
    pub regressions: Vec<Regression>,
    /// Cases that can no longer be judged at all.
    pub unrunnable: Vec<String>,
}

impl Verdict {
    /// A one-line summary that never claims more than it knows.
    ///
    /// A case that stopped being judgeable has not "not regressed" — its score
    /// did not move because nothing scored it. Reporting that as "no
    /// regressions" is the misleading case this method exists to avoid.
    pub fn summary(&self) -> String {
        let mut s = format!("{} of {} passing", self.passed, self.total);
        if !self.unrunnable.is_empty() {
            s.push_str(&format!("; {} unrunnable", self.unrunnable.len()));
        }
        if !self.regressions.is_empty() {
            s.push_str(&format!("; {} regression(s)", self.regressions.len()));
        } else if !self.unrunnable.is_empty() {
            s.push_str("; no score change, but some cases stopped being judgeable");
        } else if self.passed == self.total {
            s.push_str("; no regressions");
        }
        s
    }
}

/// Compare a run against a baseline.
pub fn compare(outcomes: &[CaseOutcome], baseline: Option<&Baseline>) -> Verdict {
    let mut regressions = Vec::new();
    if let Some(b) = baseline {
        for o in outcomes {
            let Some((traj, sim)) = b.scores.get(&o.id) else {
                continue;
            };
            for (name, was, now) in [
                ("tool_trajectory_score", *traj, o.trajectory),
                ("response_similarity", *sim, o.similarity),
            ] {
                let delta = was - now;
                if delta > f64::EPSILON {
                    regressions.push(Regression {
                        metric_name: name,
                        case_id: o.id.clone(),
                        baseline_value: was,
                        current_value: now,
                        delta,
                    });
                }
            }
        }
    }
    Verdict {
        passed: outcomes.iter().filter(|o| o.passed).count(),
        total: outcomes.len(),
        regressions,
        unrunnable: outcomes
            .iter()
            .filter(|o| o.unrunnable())
            .map(|o| o.id.clone())
            .collect(),
    }
}

/// A JUnit report, for a CI gate. Requirement 6.5.
pub fn junit(outcomes: &[CaseOutcome]) -> String {
    let failures = outcomes.iter().filter(|o| !o.passed).count();
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <testsuite name=\"studio-next\" tests=\"{}\" failures=\"{failures}\">\n",
        outcomes.len()
    );
    for o in outcomes {
        out.push_str(&format!("  <testcase name=\"{}\">", xml(&o.id)));
        if o.unrunnable() {
            out.push_str(&format!(
                "\n    <error message=\"unrunnable: no agent can reach {}\"/>\n  ",
                xml(&o.unreachable_tools.join(", "))
            ));
        } else if !o.passed {
            out.push_str(&format!(
                "\n    <failure message=\"trajectory {:.2}, similarity {:.2}\"/>\n  ",
                o.trajectory, o.similarity
            ));
        }
        out.push_str("</testcase>\n");
    }
    out.push_str("</testsuite>\n");
    out
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
