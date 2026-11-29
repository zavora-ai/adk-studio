//! Canonical project aggregate and settings.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Canonical executable project document with no infrastructure bindings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StudioProjectDocument {
    pub schema_version: SchemaVersion,
    pub project_id: Uuid,
    pub name: String,
    pub description: String,
    pub agents: BTreeMap<Uuid, AgentDefinition>,
    pub workflows: BTreeMap<Uuid, WorkflowDefinition>,
    pub teams: BTreeMap<Uuid, TeamDefinition>,
    pub tools: BTreeMap<Uuid, ToolDefinition>,
    pub toolsets: BTreeMap<Uuid, ToolsetDefinition>,
    pub skills: BTreeMap<Uuid, SkillRequirement>,
    pub guardrails: BTreeMap<Uuid, GuardrailDefinition>,
    pub retrieval_pipelines: BTreeMap<Uuid, RetrievalPipelineDefinition>,
    pub extensions: BTreeMap<Uuid, ExtensionRequirement>,
    pub service_requirements: BTreeMap<StableKey, ServiceRequirement>,
    pub credential_requirements: BTreeMap<StableKey, CredentialRequirement>,
    pub entrypoints: BTreeMap<Uuid, EntrypointDefinition>,
    pub evaluation_suites: Vec<EvaluationSuite>,
    pub settings: ProjectSettings,
    /// Namespaced forward-compatible project data. Unknown major versions are
    /// still rejected; extensions cannot redefine canonical fields.
    pub vendor_extensions: BTreeMap<String, JsonValue>,
}

impl StudioProjectDocument {
    /// Create an empty canonical project with durable identity.
    pub fn new(project_id: Uuid, name: impl Into<String>) -> Self {
        Self {
            schema_version: SchemaVersion::CURRENT,
            project_id,
            name: name.into(),
            description: String::new(),
            agents: BTreeMap::new(),
            workflows: BTreeMap::new(),
            teams: BTreeMap::new(),
            tools: BTreeMap::new(),
            toolsets: BTreeMap::new(),
            skills: BTreeMap::new(),
            guardrails: BTreeMap::new(),
            retrieval_pipelines: BTreeMap::new(),
            extensions: BTreeMap::new(),
            service_requirements: BTreeMap::new(),
            credential_requirements: BTreeMap::new(),
            entrypoints: BTreeMap::new(),
            evaluation_suites: Vec::new(),
            settings: ProjectSettings::default(),
            vendor_extensions: BTreeMap::new(),
        }
    }
}

/// Authoring defaults that affect execution and therefore the checksum.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectSettings {
    pub default_model: Option<ModelRequirement>,
    pub default_runtime_target: StableKey,
    pub strict_validation: bool,
    pub annotations: BTreeMap<String, String>,
}

impl Default for ProjectSettings {
    fn default() -> Self {
        Self {
            default_model: None,
            default_runtime_target: StableKey::new("native").expect("static key"),
            strict_validation: true,
            annotations: BTreeMap::new(),
        }
    }
}

/// File-level envelope keeping executable and presentation documents together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StudioProjectBundle {
    pub project: StudioProjectDocument,
    pub layout: ProjectLayoutDocument,
}

impl StudioProjectBundle {
    /// Give the bundle a new durable project identity.
    ///
    /// Hosts assign project ids themselves, so a client can neither choose an id
    /// another workspace already holds nor reserve one another workspace will
    /// import later. The id is replaced wherever the bundle uses it as the
    /// project's identity: both documents' `project_id`, the project canvas the
    /// editor keys by it, and editor selection. Component ids are unchanged.
    pub fn with_project_id(mut self, project_id: Uuid) -> Self {
        let previous = self.project.project_id;
        if previous == project_id {
            return self;
        }
        let rekey = |id: &mut Uuid| {
            if *id == previous {
                *id = project_id;
            }
        };
        self.project.project_id = project_id;
        rekey(&mut self.layout.project_id);
        if let Some(canvas) = self.layout.canvases.remove(&previous) {
            self.layout.canvases.insert(project_id, canvas);
        }
        for canvas in self.layout.canvases.values_mut() {
            for group in canvas.groups.values_mut() {
                group.members.iter_mut().for_each(rekey);
            }
        }
        if let Some(active) = self.layout.editor.active_canvas.as_mut() {
            rekey(active);
        }
        self.layout
            .editor
            .selected_entities
            .iter_mut()
            .for_each(rekey);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_project_identity_follows_the_project_canvas() {
        let old = Uuid::from_u128(1);
        let new = Uuid::from_u128(2);
        let agent = Uuid::from_u128(3);
        let mut bundle = crate::CanonicalAuthoringProject::blank(old, "identity");
        bundle.layout.canvases.entry(old).or_default().nodes.insert(
            agent,
            NodeLayout {
                x: 1.0,
                y: 2.0,
                width: None,
                height: None,
                collapsed: false,
            },
        );
        bundle.layout.editor.active_canvas = Some(old);
        bundle.layout.editor.selected_entities = vec![agent, old];

        let moved = bundle.clone().with_project_id(new);
        assert_eq!(moved.project.project_id, new);
        assert_eq!(moved.layout.project_id, new);
        assert!(moved.layout.canvases[&new].nodes.contains_key(&agent));
        assert!(!moved.layout.canvases.contains_key(&old));
        assert_eq!(moved.layout.editor.active_canvas, Some(new));
        assert_eq!(moved.layout.editor.selected_entities, vec![agent, new]);
        assert!(crate::validate_bundle(&moved).is_empty());
        assert_eq!(bundle.clone().with_project_id(old), bundle);
    }
}
