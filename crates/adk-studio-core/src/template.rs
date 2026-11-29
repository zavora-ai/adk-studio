//! Immutable project-template packages and clone semantics.

use crate::{
    BindingKind, MigrationReport, Sha256Digest, StableKey, StudioProjectBundle, normalized_json,
    validate_bundle,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Current immutable template package format.
pub const PROJECT_TEMPLATE_FORMAT_VERSION: semver::Version = semver::Version::new(1, 0, 0);

/// Where an immutable template package came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateProvenance {
    pub publisher: String,
    pub source_project_id: Option<Uuid>,
    pub source_project_revision: Option<u64>,
    pub source_checksum: Option<Sha256Digest>,
    pub created_at: String,
}

/// One runtime slot a cloned project must bind before execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateBindingRequirement {
    pub kind: BindingKind,
    pub key: StableKey,
    pub required: bool,
}

/// Catalog filtering and preflight requirements carried with the package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TemplateRequirements {
    pub capabilities: BTreeSet<StableKey>,
    pub minimum_plan: Option<StableKey>,
    pub bindings: Vec<TemplateBindingRequirement>,
}

/// Honest catalog availability. Unavailable packages may retain source content
/// for inspection and migration, but cannot be cloned as runnable projects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "reason", rename_all = "snake_case")]
pub enum TemplateAvailability {
    Available,
    Unavailable(String),
}

/// One immutable template format for catalog metadata and executable content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectTemplatePackage {
    pub format_version: semver::Version,
    pub id: Uuid,
    pub version: semver::Version,
    pub name: String,
    pub description: String,
    pub vertical: String,
    pub category: String,
    pub tags: BTreeSet<String>,
    pub provenance: TemplateProvenance,
    pub requirements: TemplateRequirements,
    pub availability: TemplateAvailability,
    pub content: Option<StudioProjectBundle>,
    pub content_checksum: Option<Sha256Digest>,
    pub migration: Option<MigrationReport>,
}

/// Stable template verification and cloning failures.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TemplatePackageError {
    #[error("template_format_unsupported: expected major version 1, received {0}")]
    UnsupportedFormat(semver::Version),
    #[error("template_content_missing: available template has no project content")]
    ContentMissing,
    #[error("template_content_unexpected_checksum: template without content has a checksum")]
    UnexpectedChecksum,
    #[error("template_checksum_mismatch: expected {expected}, calculated {actual}")]
    ChecksumMismatch {
        expected: Sha256Digest,
        actual: Sha256Digest,
    },
    #[error("template_content_invalid: {0}")]
    InvalidContent(String),
    #[error("template_unavailable: {0}")]
    Unavailable(String),
    #[error("template_serialization_failed: {0}")]
    Serialization(String),
}

impl ProjectTemplatePackage {
    /// Verify format, content checksum, availability, and canonical invariants.
    pub fn verify(&self) -> Result<(), TemplatePackageError> {
        if self.format_version.major != PROJECT_TEMPLATE_FORMAT_VERSION.major {
            return Err(TemplatePackageError::UnsupportedFormat(
                self.format_version.clone(),
            ));
        }
        let Some(content) = &self.content else {
            if self.content_checksum.is_some() {
                return Err(TemplatePackageError::UnexpectedChecksum);
            }
            return if matches!(self.availability, TemplateAvailability::Available) {
                Err(TemplatePackageError::ContentMissing)
            } else {
                Ok(())
            };
        };
        let findings = validate_bundle(content);
        if !findings.is_empty() {
            return Err(TemplatePackageError::InvalidContent(
                findings
                    .into_iter()
                    .map(|finding| format!("{} at {}", finding.code, finding.path))
                    .collect::<Vec<_>>()
                    .join("; "),
            ));
        }
        let actual = template_content_checksum(content)?;
        let expected = self
            .content_checksum
            .clone()
            .ok_or(TemplatePackageError::ContentMissing)?;
        if actual != expected {
            return Err(TemplatePackageError::ChecksumMismatch { expected, actual });
        }
        Ok(())
    }

    /// Clone immutable content into a disconnected editable project. Every
    /// project-owned UUID is remapped; package/source references remain pinned.
    pub fn instantiate(
        &self,
        project_id: Uuid,
        name: impl Into<String>,
    ) -> Result<StudioProjectBundle, TemplatePackageError> {
        self.verify()?;
        if let TemplateAvailability::Unavailable(reason) = &self.availability {
            return Err(TemplatePackageError::Unavailable(reason.clone()));
        }
        let source = self
            .content
            .as_ref()
            .ok_or(TemplatePackageError::ContentMissing)?;
        let mut replacements = owned_ids(source)
            .into_iter()
            .map(|id| (id, Uuid::now_v7()))
            .collect::<BTreeMap<_, _>>();
        replacements.insert(source.project.project_id, project_id);
        let mut value = serde_json::to_value(source)
            .map_err(|error| TemplatePackageError::Serialization(error.to_string()))?;
        replace_owned_ids(&mut value, &replacements);
        let mut cloned: StudioProjectBundle = serde_json::from_value(value)
            .map_err(|error| TemplatePackageError::Serialization(error.to_string()))?;
        cloned.project.name = name.into();
        cloned.project.project_id = project_id;
        cloned.layout.project_id = project_id;
        let findings = validate_bundle(&cloned);
        if !findings.is_empty() {
            return Err(TemplatePackageError::InvalidContent(
                findings
                    .into_iter()
                    .map(|finding| format!("{} at {}", finding.code, finding.path))
                    .collect::<Vec<_>>()
                    .join("; "),
            ));
        }
        Ok(cloned)
    }
}

/// Canonical checksum for template content, independent of catalog metadata.
pub fn template_content_checksum(
    content: &StudioProjectBundle,
) -> Result<Sha256Digest, TemplatePackageError> {
    let bytes = normalized_json(content)
        .map_err(|error| TemplatePackageError::Serialization(error.to_string()))?;
    Sha256Digest::new(hex::encode(Sha256::digest(bytes)))
        .map_err(|error| TemplatePackageError::Serialization(error.to_string()))
}

fn owned_ids(bundle: &StudioProjectBundle) -> BTreeSet<Uuid> {
    let project = &bundle.project;
    let mut ids = BTreeSet::from([project.project_id]);
    ids.extend(project.agents.keys().copied());
    ids.extend(project.workflows.keys().copied());
    ids.extend(project.teams.keys().copied());
    ids.extend(project.tools.keys().copied());
    ids.extend(project.toolsets.keys().copied());
    ids.extend(project.skills.keys().copied());
    ids.extend(project.guardrails.keys().copied());
    ids.extend(project.retrieval_pipelines.keys().copied());
    ids.extend(project.extensions.keys().copied());
    ids.extend(project.entrypoints.keys().copied());
    for workflow in project.workflows.values() {
        if let crate::WorkflowSpec::Declarative(graph) = &workflow.spec {
            ids.extend(graph.nodes.keys().copied());
        }
    }
    for team in project.teams.values() {
        ids.extend(team.members.keys().copied());
    }
    for entrypoint in project.entrypoints.values() {
        ids.extend(
            entrypoint
                .activations
                .iter()
                .map(|activation| activation.id),
        );
    }
    for suite in &project.evaluation_suites {
        ids.insert(suite.id);
        ids.extend(suite.cases.iter().map(|case| case.id));
    }
    for canvas in bundle.layout.canvases.values() {
        ids.extend(canvas.groups.keys().copied());
    }
    ids
}

fn replace_owned_ids(value: &mut serde_json::Value, replacements: &BTreeMap<Uuid, Uuid>) {
    match value {
        serde_json::Value::String(text) => {
            if let Ok(id) = Uuid::parse_str(text)
                && let Some(replacement) = replacements.get(&id)
            {
                *text = replacement.to_string();
            }
        }
        serde_json::Value::Array(values) => {
            for value in values {
                replace_owned_ids(value, replacements);
            }
        }
        serde_json::Value::Object(values) => {
            let old = std::mem::take(values);
            for (mut key, mut value) in old {
                if let Ok(id) = Uuid::parse_str(&key)
                    && let Some(replacement) = replacements.get(&id)
                {
                    key = replacement.to_string();
                }
                replace_owned_ids(&mut value, replacements);
                values.insert(key, value);
            }
        }
        serde_json::Value::Null | serde_json::Value::Bool(_) | serde_json::Value::Number(_) => {}
    }
}
