//! Machine-readable facts for the generated native target.

use adk_studio_core::{CapabilityResolution, SnapshotTarget, resolve_target_capability};
use serde::Serialize;

/// Version of the native emitter and its immutable build-cache namespace.
pub const NATIVE_EMITTER_VERSION: &str = "native-action-core-v28";

/// Schema version for capability-report consumers.
pub const TARGET_CAPABILITY_REPORT_VERSION: &str = "1.0";

/// Availability of one exact target sub-mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetSubModeStatus {
    Supported,
    Blocked,
}

/// Executable evidence behind a target capability claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TargetCapabilityEvidence {
    pub path: &'static str,
    pub test: &'static str,
}

/// One target capability at sub-mode granularity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TargetSubModeCapability {
    pub capability: &'static str,
    pub sub_mode: &'static str,
    pub status: TargetSubModeStatus,
    pub binding_slots: &'static [&'static str],
    pub blocker_code: Option<&'static str>,
    pub evidence: &'static [TargetCapabilityEvidence],
}

/// Complete capability report for one generated-target emitter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TargetCapabilityReport {
    pub schema_version: &'static str,
    pub target: SnapshotTarget,
    pub emitter_version: &'static str,
    pub capabilities: Vec<TargetSubModeCapability>,
}

const COMPOSITION_EVIDENCE: &[TargetCapabilityEvidence] = &[
    TargetCapabilityEvidence {
        path: "crates/adk-studio/tests/protocol.rs",
        test: "all_composition_kinds_execute_through_the_generated_protocol",
    },
    TargetCapabilityEvidence {
        path: "adk-studio-core/tests/contract.rs",
        test: "canonical_authoring_round_trips_every_sprint_seven_agent_kind",
    },
];

const PROVIDER_EVIDENCE: &[TargetCapabilityEvidence] = &[TargetCapabilityEvidence {
    path: "crates/adk-studio/tests/protocol.rs",
    test: "generated_target_compiles_for_each_supported_model_provider",
}];

const ACTION_EVIDENCE: &[TargetCapabilityEvidence] = &[TargetCapabilityEvidence {
    path: "crates/adk-studio/src/native_target.rs",
    test: "canonical_action_sub_modes_are_supported_or_blocked_explicitly",
}];

const STEER_EVIDENCE: &[TargetCapabilityEvidence] = &[TargetCapabilityEvidence {
    path: "crates/adk-studio/tests/protocol.rs",
    test: "a_steered_message_reaches_a_running_scripted_turn",
}];

const USAGE_EVIDENCE: &[TargetCapabilityEvidence] = &[TargetCapabilityEvidence {
    path: "crates/adk-studio/tests/protocol.rs",
    test: "a_run_stops_itself_when_it_passes_its_token_ceiling",
}];
const MCP_TOOLS_EVIDENCE: &[TargetCapabilityEvidence] = &[
    TargetCapabilityEvidence {
        path: "crates/adk-studio/tests/protocol.rs",
        test: "generated_target_calls_a_real_tool_on_an_mcp_server",
    },
    TargetCapabilityEvidence {
        path: "crates/adk-studio/tests/protocol.rs",
        test: "a_tool_server_that_cannot_start_fails_the_turn_by_name",
    },
];

const MCP_REMOTE_EVIDENCE: &[TargetCapabilityEvidence] = &[TargetCapabilityEvidence {
    path: "crates/adk-studio/tests/protocol.rs",
    test: "generated_target_calls_a_tool_on_a_remote_mcp_server",
}];

const GENUI_FORMS_EVIDENCE: &[TargetCapabilityEvidence] = &[TargetCapabilityEvidence {
    path: "crates/adk-studio/tests/protocol.rs",
    test: "generated_target_draws_a_form_and_the_send_reaches_the_agent",
}];

const INSIGHT_EVIDENCE: &[TargetCapabilityEvidence] = &[TargetCapabilityEvidence {
    path: "crates/adk-studio/tests/protocol.rs",
    test: "generated_target_draws_a_chart",
}];

const WEB_SEARCH_EVIDENCE: &[TargetCapabilityEvidence] = &[TargetCapabilityEvidence {
    path: "crates/adk-studio/tests/protocol.rs",
    test: "generated_target_with_web_search_builds_and_answers",
}];

const TOOLSET_CONFIRMATION_EVIDENCE: &[TargetCapabilityEvidence] = &[TargetCapabilityEvidence {
    path: "crates/adk-studio/tests/protocol.rs",
    test: "only_the_tool_server_that_asks_holds_its_calls",
}];

const TEAM_EVIDENCE: &[TargetCapabilityEvidence] = &[
    TargetCapabilityEvidence {
        path: "crates/adk-studio/tests/protocol.rs",
        test: "authored_supervisor_team_executes_through_the_generated_protocol",
    },
    TargetCapabilityEvidence {
        path: "adk-studio-core/tests/contract.rs",
        test: "canonical_authoring_round_trips_supervisor_teams_and_team_entrypoints",
    },
];

const BLOCKER_EVIDENCE: &[TargetCapabilityEvidence] = &[TargetCapabilityEvidence {
    path: "crates/adk-studio/src/native_target.rs",
    test: "native_target_capability_report_matches_emitter_blockers",
}];

fn supported(
    capability: &'static str,
    sub_mode: &'static str,
    binding_slots: &'static [&'static str],
    evidence: &'static [TargetCapabilityEvidence],
) -> TargetSubModeCapability {
    TargetSubModeCapability {
        capability,
        sub_mode,
        status: TargetSubModeStatus::Supported,
        binding_slots,
        blocker_code: None,
        evidence,
    }
}

fn blocked(
    capability: &'static str,
    sub_mode: &'static str,
    blocker_code: &'static str,
) -> TargetSubModeCapability {
    TargetSubModeCapability {
        capability,
        sub_mode,
        status: TargetSubModeStatus::Blocked,
        binding_slots: &[],
        blocker_code: Some(blocker_code),
        evidence: BLOCKER_EVIDENCE,
    }
}

/// Whether the native emitter has a live adapter for this provider key.
pub fn native_provider_supported(provider: &str) -> bool {
    matches!(provider, "openai" | "gemini" | "anthropic")
}

/// Generate the report from the exact support and blocker tables consumed by
/// native emission. Rows describe exact sub-modes; a broad feature name alone
/// is never treated as evidence of support.
pub fn native_target_capability_report() -> TargetCapabilityReport {
    let mut capabilities = [
        "llm",
        "code_act",
        "sequential",
        "parallel",
        "loop",
        "conditional",
        "llm_conditional",
    ]
    .into_iter()
    .map(|kind| supported("agent.kind", kind, &[], COMPOSITION_EVIDENCE))
    .collect::<Vec<_>>();
    capabilities.extend([
        supported(
            "model.provider",
            "openai",
            &["OPENAI_API_KEY"],
            PROVIDER_EVIDENCE,
        ),
        supported(
            "model.provider",
            "gemini",
            &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
            PROVIDER_EVIDENCE,
        ),
        supported(
            "model.provider",
            "anthropic",
            &["ANTHROPIC_API_KEY"],
            PROVIDER_EVIDENCE,
        ),
        supported("prompt.instruction", "static", &[], COMPOSITION_EVIDENCE),
        supported("codeact.runtime", "python_monty", &[], COMPOSITION_EVIDENCE),
        supported(
            "workflow.kind",
            "declarative_graph_core",
            &[],
            &[TargetCapabilityEvidence {
                path: "crates/adk-studio/tests/protocol.rs",
                test: "canonical_workflow_executes_through_the_generated_protocol",
            }],
        ),
        supported("workflow.action", "trigger", &[], ACTION_EVIDENCE),
        supported("workflow.action", "set", &[], ACTION_EVIDENCE),
        supported("workflow.action", "transform", &[], ACTION_EVIDENCE),
        supported("workflow.action", "switch", &[], ACTION_EVIDENCE),
        supported("workflow.action", "loop", &[], ACTION_EVIDENCE),
        supported("workflow.action", "merge", &[], ACTION_EVIDENCE),
        supported("workflow.action", "wait", &[], ACTION_EVIDENCE),
        supported("workflow.router", "state_field", &[], ACTION_EVIDENCE),
        supported("workflow.router", "boolean_field", &[], ACTION_EVIDENCE),
        supported(
            "workflow.router",
            "tool_call_presence",
            &[],
            ACTION_EVIDENCE,
        ),
        supported(
            "workflow.router",
            "maximum_iterations",
            &[],
            ACTION_EVIDENCE,
        ),
        supported("workflow.router", "error_presence", &[], ACTION_EVIDENCE),
        // Steering is delivered where ADK-Rust takes it: after a tool or
        // script step, before the next model call. An agent with no tool
        // server answers in one call and a message sent to it comes back
        // unused; that is reported, not hidden.
        supported(
            "run.steer",
            "after_tool_or_script_step",
            &[],
            STEER_EVIDENCE,
        ),
        blocked(
            "run.steer",
            "single_model_call_turn",
            "steer_returned_no_safe_point",
        ),
        supported("run.usage", "tokens_per_model_call", &[], USAGE_EVIDENCE),
        blocked(
            "workflow.router",
            "expression",
            "workflow_router_expression_unsupported",
        ),
        blocked(
            "workflow.router",
            "extension",
            "workflow_router_extension_unsupported",
        ),
        blocked(
            "prompt.instruction",
            "versioned_extension",
            "instruction_binding_unsupported",
        ),
        blocked(
            "agent.integration",
            "tools",
            "agent_integrations_unsupported",
        ),
        supported("agent.integration", "mcp_toolsets", &[], MCP_TOOLS_EVIDENCE),
        blocked(
            "agent.integration",
            "delegates",
            "agent_integrations_unsupported",
        ),
        blocked(
            "agent.integration",
            "plugins_hooks",
            "agent_integrations_unsupported",
        ),
        blocked(
            "agent.integration",
            "guardrails",
            "agent_integrations_unsupported",
        ),
        blocked(
            "agent.integration",
            "skills",
            "snapshot_package_resolution_unavailable",
        ),
        blocked("agent.kind", "realtime", "agent_kind_unsupported"),
        blocked("agent.kind", "custom", "agent_kind_unsupported"),
        blocked("agent.kind", "remote", "agent_kind_unsupported"),
        supported("team.topology", "supervisor", &[], TEAM_EVIDENCE),
        blocked("team.topology", "sequential", "team_topology_unsupported"),
        blocked("team.topology", "parallel", "team_topology_unsupported"),
        blocked("team.topology", "router", "team_topology_unsupported"),
        blocked("team.topology", "graph", "team_topology_unsupported"),
        blocked("team.integration", "guardrails", "team_guardrails_unsupported"),
        blocked("workflow.node", "team", "workflow_team_node_unsupported"),
        supported("toolset", "mcp_stdio", &[], MCP_TOOLS_EVIDENCE),
        supported("toolset", "mcp_streamable_http", &[], MCP_REMOTE_EVIDENCE),
        supported("toolset", "builtin_genui_forms", &[], GENUI_FORMS_EVIDENCE),
        supported("toolset", "builtin_web_search", &[], WEB_SEARCH_EVIDENCE),
        supported("toolset", "builtin_adk_ui_insight", &[], INSIGHT_EVIDENCE),
        supported(
            "agent.tool_confirmation",
            "per_toolset",
            &[],
            TOOLSET_CONFIRMATION_EVIDENCE,
        ),
        blocked("toolset", "static", "toolset_kind_unsupported"),
        blocked(
            "toolset",
            "extension",
            "snapshot_package_resolution_unavailable",
        ),
        blocked(
            "service",
            "retrieval_memory_artifact",
            "agent_integrations_unsupported",
        ),
        blocked(
            "workflow.action",
            "http_email_notification_rss",
            "workflow_action_network_policy_required",
        ),
        blocked(
            "workflow.action",
            "code",
            "workflow_action_sandbox_required",
        ),
        blocked(
            "workflow.action",
            "database",
            "workflow_action_database_binding_required",
        ),
        blocked(
            "workflow.action",
            "file",
            "workflow_action_filesystem_policy_required",
        ),
    ]);
    TargetCapabilityReport {
        schema_version: TARGET_CAPABILITY_REPORT_VERSION,
        target: SnapshotTarget::Native,
        emitter_version: NATIVE_EMITTER_VERSION,
        capabilities,
    }
}

/// Assert that every broad supported native agent/model capability reported by
/// the snapshot resolver remains represented by the detailed target report.
pub fn report_covers_resolver_support() -> bool {
    let report = native_target_capability_report();
    let agent_rows = report
        .capabilities
        .iter()
        .filter(|row| {
            row.capability == "agent.kind" && row.status == TargetSubModeStatus::Supported
        })
        .map(|row| format!("agent.{}", row.sub_mode));
    let model_rows = report
        .capabilities
        .iter()
        .filter(|row| {
            row.capability == "model.provider" && row.status == TargetSubModeStatus::Supported
        })
        .map(|row| format!("model.{}", row.sub_mode));
    let workflow_rows = report
        .capabilities
        .iter()
        .filter(|row| {
            row.capability == "workflow.kind" && row.status == TargetSubModeStatus::Supported
        })
        .map(|_| "workflow.declarative".to_string());
    let action_rows = report
        .capabilities
        .iter()
        .filter(|row| {
            row.capability == "workflow.action" && row.status == TargetSubModeStatus::Supported
        })
        .map(|row| format!("workflow.action.{}", row.sub_mode));
    let team_rows = report
        .capabilities
        .iter()
        .filter(|row| {
            row.capability == "team.topology" && row.status == TargetSubModeStatus::Supported
        })
        .flat_map(|row| ["team.execution".to_string(), format!("team.topology.{}", row.sub_mode)]);
    agent_rows
        .chain(model_rows)
        .chain(workflow_rows)
        .chain(action_rows)
        .chain(team_rows)
        .all(|capability| {
            matches!(
                resolve_target_capability(SnapshotTarget::Native, &capability),
                CapabilityResolution::Supported
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_is_sub_mode_specific_and_matches_resolver_support() {
        let report = native_target_capability_report();
        assert_eq!(report.schema_version, "1.0");
        assert!(report_covers_resolver_support());
        assert!(report.capabilities.iter().any(|row| {
            row.capability == "model.provider"
                && row.sub_mode == "gemini"
                && row.binding_slots.contains(&"GEMINI_API_KEY")
        }));
        assert!(report.capabilities.iter().any(|row| {
            row.capability == "agent.kind"
                && row.sub_mode == "realtime"
                && row.blocker_code == Some("agent_kind_unsupported")
        }));
        assert!(
            report
                .capabilities
                .iter()
                .all(|row| !row.evidence.is_empty())
        );
    }
}
