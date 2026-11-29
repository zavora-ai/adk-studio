use adk_studio_core::{
    AuthoringAgent, AuthoringAgentKind, AuthoringLlmAgent, AuthoringManualEntrypoint,
    AuthoringManualMode, AuthoringRoute, AuthoringRunnableKind, AuthoringRunnableRef,
    AuthoringSharedStatePolicy, AuthoringTestCase, AuthoringTestSuite, AuthoringToolset,
    AuthoringFanIn, AuthoringTeam, AuthoringTeamInteraction, AuthoringTeamMember, AuthoringTeamMode,
    AuthoringTeamRelationship, AuthoringWorkflow, AuthoringWorkflowEdge, AuthoringWorkflowNode, AuthoringWorkflowNodeKind,
    AuthoringWorkflowRoute, AuthoringWorkflowRouter, CanonicalAuthoringProject,
};
use std::path::PathBuf;
use ts_rs::{Config, TS};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let checking = arguments
        .first()
        .is_some_and(|argument| argument == "--check");
    let destination = arguments
        .get(usize::from(checking))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("ui/src/generated"));
    let output = if checking {
        std::env::temp_dir().join(format!("adk-studio-types-{}", std::process::id()))
    } else {
        destination.clone()
    };
    let config = Config::new().with_out_dir(&output);
    AuthoringLlmAgent::export_all(&config)?;
    AuthoringAgentKind::export_all(&config)?;
    AuthoringRunnableKind::export_all(&config)?;
    AuthoringRunnableRef::export_all(&config)?;
    AuthoringRoute::export_all(&config)?;
    AuthoringSharedStatePolicy::export_all(&config)?;
    AuthoringToolset::export_all(&config)?;
    AuthoringTestCase::export_all(&config)?;
    AuthoringTestSuite::export_all(&config)?;
    AuthoringAgent::export_all(&config)?;
    AuthoringManualMode::export_all(&config)?;
    AuthoringManualEntrypoint::export_all(&config)?;
    AuthoringWorkflowNodeKind::export_all(&config)?;
    AuthoringFanIn::export_all(&config)?;
    AuthoringTeamMode::export_all(&config)?;
    AuthoringTeamInteraction::export_all(&config)?;
    AuthoringTeamMember::export_all(&config)?;
    AuthoringTeamRelationship::export_all(&config)?;
    AuthoringTeam::export_all(&config)?;
    AuthoringWorkflowNode::export_all(&config)?;
    AuthoringWorkflowRouter::export_all(&config)?;
    AuthoringWorkflowRoute::export_all(&config)?;
    AuthoringWorkflowEdge::export_all(&config)?;
    AuthoringWorkflow::export_all(&config)?;
    CanonicalAuthoringProject::export_all(&config)?;
    if checking {
        for file in [
            "AuthoringLlmAgent.ts",
            "AuthoringToolset.ts",
            "AuthoringTestCase.ts",
            "AuthoringTestSuite.ts",
            "AuthoringAgentKind.ts",
            "AuthoringRunnableKind.ts",
            "AuthoringRunnableRef.ts",
            "AuthoringRoute.ts",
            "AuthoringSharedStatePolicy.ts",
            "AuthoringAgent.ts",
            "AuthoringManualMode.ts",
            "AuthoringManualEntrypoint.ts",
            "AuthoringWorkflowNodeKind.ts",
            "AuthoringFanIn.ts",
            "AuthoringTeamMode.ts",
            "AuthoringTeamInteraction.ts",
            "AuthoringTeamMember.ts",
            "AuthoringTeamRelationship.ts",
            "AuthoringTeam.ts",
            "AuthoringWorkflowNode.ts",
            "AuthoringWorkflowRouter.ts",
            "AuthoringWorkflowRoute.ts",
            "AuthoringWorkflowEdge.ts",
            "AuthoringWorkflow.ts",
            "CanonicalAuthoringProject.ts",
        ] {
            let actual = std::fs::read(output.join(file))?;
            let expected = std::fs::read(destination.join(file))?;
            if actual != expected {
                return Err(format!("generated TypeScript is stale: {file}").into());
            }
        }
        std::fs::remove_dir_all(&output)?;
        println!("canonical TypeScript bindings are current");
    } else {
        println!("exported canonical authoring types to {}", output.display());
    }
    Ok(())
}
