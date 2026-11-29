//! Machine-readable production cutover gates.
//!
//! A route flag is not proof that Studio is ready to replace both historical
//! implementations. This module keeps the eighteen architecture gates explicit
//! and fails the overall decision closed while prerequisite evidence is absent.

use serde::{Deserialize, Serialize};

/// Evidence state for one cutover gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CutoverGateStatus {
    /// Checked-in executable evidence satisfies the gate.
    Passed,
    /// A named product or test prerequisite is still missing.
    Blocked,
}

/// One numbered gate from target architecture section 14.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CutoverGate {
    pub number: u8,
    pub title: String,
    pub status: CutoverGateStatus,
    pub evidence: Vec<String>,
    pub blockers: Vec<String>,
}

/// Complete, fail-closed cutover decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CutoverReadiness {
    pub schema_version: u32,
    pub ready: bool,
    pub passed: usize,
    pub blocked: usize,
    pub gates: Vec<CutoverGate>,
}

fn gate(
    number: u8,
    title: &str,
    status: CutoverGateStatus,
    evidence: &[&str],
    blockers: &[&str],
) -> CutoverGate {
    CutoverGate {
        number,
        title: title.into(),
        status,
        evidence: evidence.iter().map(|value| (*value).into()).collect(),
        blockers: blockers.iter().map(|value| (*value).into()).collect(),
    }
}

/// Return the reviewed state of all eighteen canonical Studio cutover gates.
///
/// Passed entries name executable evidence. Blocked entries name the unfinished
/// sprint capability; they must not be promoted to `Passed` from UI presence or
/// documentation alone.
pub fn cutover_readiness() -> CutoverReadiness {
    use CutoverGateStatus::{Blocked, Passed};
    let gates = vec![
        gate(
            1,
            "semantic migration",
            Passed,
            &["adk-studio-core/tests/contract.rs"],
            &[],
        ),
        gate(
            2,
            "visible capability completeness",
            Blocked,
            &["crates/adk-studio/src/target_capabilities.rs"],
            &["Sprint 8 integrations and Sprint 10 workflow durability remain incomplete"],
        ),
        gate(
            3,
            "live agent workflow and team inference",
            Blocked,
            &["crates/adk-studio/tests/protocol.rs"],
            &["portable ADK-Rust TeamSpec is not available in the selected adk-agent release"],
        ),
        gate(
            4,
            "native protocol and preview",
            Passed,
            &[
                "crates/adk-studio/tests/protocol.rs",
                "crates/adk-studio/tests/api.rs",
            ],
            &[],
        ),
        gate(
            5,
            "managed and native environment deployment",
            Blocked,
            &["crates/adk-studio/tests/api.rs"],
            &["managed target and Enterprise session E2E evidence is incomplete"],
        ),
        gate(
            6,
            "run preview deployment identity",
            Passed,
            &[
                "crates/adk-studio/src/release.rs",
                "crates/ep-api/tests/studio_revision_integration.rs",
            ],
            &[],
        ),
        gate(
            7,
            "promotion and rollback",
            Passed,
            &[
                "crates/adk-studio/src/server/mod.rs",
                "crates/adk-studio/tests/api.rs",
            ],
            &[],
        ),
        gate(
            8,
            "two-workspace persistence isolation",
            Passed,
            &[
                "crates/ep-api/tests/studio_revision_integration.rs",
                "crates/adk-studio/tests/api.rs",
            ],
            &[],
        ),
        gate(
            9,
            "audit and secret redaction",
            Passed,
            &[
                "crates/ep-api/src/middleware/audit.rs",
                "crates/adk-studio/src/pipeline.rs",
            ],
            &[],
        ),
        gate(
            10,
            "production container contents",
            Passed,
            &["Dockerfile", "scripts/verify-studio-production-image.sh"],
            &[],
        ),
        gate(
            11,
            "complete declarative graph",
            Blocked,
            &["crates/adk-studio/tests/codegen.rs"],
            &["dynamic goto, durable graph control, and full sub-mode execution remain incomplete"],
        ),
        gate(
            12,
            "all actions and sub-modes",
            Blocked,
            &["crates/adk-studio/tests/action.rs"],
            &["unsupported action sub-modes are blocked accurately but not implemented"],
        ),
        gate(
            13,
            "portable team semantics",
            Blocked,
            &[],
            &["published adk-agent 2.0.0 does not expose TeamSpec"],
        ),
        gate(
            14,
            "locked offline references",
            Passed,
            &[
                "adk-studio-core/src/snapshot.rs",
                "adk-studio-core/tests/contract.rs",
            ],
            &[],
        ),
        gate(
            15,
            "entrypoints and activations",
            Passed,
            &[
                "crates/adk-studio/src/release.rs",
                "crates/adk-studio/tests/api.rs",
            ],
            &[],
        ),
        gate(
            16,
            "binding ingress promotion rollback validation",
            Passed,
            &[
                "crates/adk-studio/src/release.rs",
                "crates/adk-studio/tests/api.rs",
                "crates/ep-api/tests/studio_revision_integration.rs",
            ],
            &[],
        ),
        gate(
            17,
            "zero-configuration Simple Run",
            Passed,
            &[
                "crates/adk-studio/src/local_run.rs",
                "crates/adk-studio/tests/api.rs",
            ],
            &[],
        ),
        gate(
            18,
            "pipeline equivalence and governance",
            Passed,
            &[
                "crates/adk-studio/src/pipeline.rs",
                "crates/adk-studio/tests/api.rs",
            ],
            &[],
        ),
    ];
    let passed = gates.iter().filter(|gate| gate.status == Passed).count();
    let blocked = gates.len() - passed;
    CutoverReadiness {
        schema_version: 1,
        ready: blocked == 0,
        passed,
        blocked,
        gates,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_eighteen_gates_are_numbered_and_fail_closed() {
        let readiness = cutover_readiness();
        assert_eq!(readiness.gates.len(), 18);
        assert_eq!(
            readiness
                .gates
                .iter()
                .map(|gate| gate.number)
                .collect::<Vec<_>>(),
            (1..=18).collect::<Vec<_>>()
        );
        assert_eq!(readiness.passed + readiness.blocked, 18);
        assert!(!readiness.ready);
        assert!(
            readiness
                .gates
                .iter()
                .filter(|gate| gate.status == CutoverGateStatus::Blocked)
                .all(|gate| !gate.blockers.is_empty())
        );
    }
}
