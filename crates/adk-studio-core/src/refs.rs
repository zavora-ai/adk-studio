//! Authored component and extension references.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Exact local or released-package source for a component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ComponentSourceRef {
    /// A component in the containing project revision.
    Local { component_id: Uuid },
    /// An exact immutable component package export.
    Package {
        package_id: Uuid,
        version: semver::Version,
        export_id: Uuid,
    },
}

/// A runnable reference whose tag makes its expected component kind explicit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "source", rename_all = "snake_case")]
pub enum RunnableRef {
    /// Agent component.
    Agent(ComponentSourceRef),
    /// Workflow component.
    Workflow(ComponentSourceRef),
    /// Team component.
    Team(ComponentSourceRef),
}

impl RunnableRef {
    /// Return the local component ID when this reference is project-local.
    pub fn local_id(&self) -> Option<Uuid> {
        match self {
            Self::Agent(ComponentSourceRef::Local { component_id })
            | Self::Workflow(ComponentSourceRef::Local { component_id })
            | Self::Team(ComponentSourceRef::Local { component_id }) => Some(*component_id),
            _ => None,
        }
    }
}

/// Exact reference to a released extension export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionRef {
    pub package_id: Uuid,
    pub version: semver::Version,
    pub export: String,
}

/// Executable instruction supplied statically, as a template, or by extension.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum InstructionBinding {
    /// Literal instruction text.
    Static(String),
    /// Deterministic template text interpreted by the selected target.
    Template(String),
    /// Version-pinned instruction provider.
    Extension(ExtensionRef),
}

/// Deterministic or extension-provided condition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum ConditionSpec {
    /// Declarative expression over named state.
    Expression { expression: String },
    /// Version-pinned condition function.
    Extension { extension: ExtensionRef },
}

/// Version-pinned source bundle and checksum for authored native behavior.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRef {
    pub artifact_id: Uuid,
    pub checksum: crate::Sha256Digest,
}

/// Millisecond duration that is deterministic across platforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DurationSpec {
    pub millis: u64,
}

/// Retry behavior shared by remote and extension calls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetryPolicy {
    pub max_attempts: u32,
    pub initial_delay: DurationSpec,
    pub max_delay: DurationSpec,
    pub exponential_backoff: bool,
    pub jitter: bool,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 1,
            initial_delay: DurationSpec { millis: 0 },
            max_delay: DurationSpec { millis: 0 },
            exponential_backoff: false,
            jitter: false,
        }
    }
}
