//! Project services.
//!
//! Both `adk-artifact` and `adk-rag` fail the same way: the agent asks for a
//! service the project never configured. v2's `generate_runner_builder`
//! documents Requirement 1.2 (`.artifact_service()`) and never emits it, so a
//! project with `LoadArtifactsTool` compiles and then fails at the first call
//! with "ArtifactService not available". One concept fixes both, plus memory
//! and telemetry.

use serde::{Deserialize, Serialize};

/// Where artifacts live. `adk-artifact` ships only file and in-memory
/// implementations — reaching the platform's S3-backed store needs an
/// `ArtifactService` the crate does not provide, which is why that variant is
/// distinguished rather than assumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactBackend {
    #[default]
    None,
    /// `InMemoryArtifactService`. Lives for the process; honest for a preview.
    InMemory,
    /// `FileArtifactService` over a directory in the generated project.
    File,
    /// The workspace store behind `/artifacts`. Requires an implementation.
    Platform,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MemoryBackend {
    #[default]
    None,
    /// Per-process and non-durable, matching the managed runtime's default.
    InMemory,
    Postgres,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RagStore {
    /// `InMemoryVectorStore`. No infrastructure; reindexed every run.
    InMemory,
    /// Shares the platform Postgres — but needs `CREATE EXTENSION vector`,
    /// which no migration performs yet.
    PgVector,
}

impl RagStore {
    /// Infrastructure this store needs that the deployment may not have.
    /// Surfaced at the point of choice, not at run time.
    pub fn missing_prerequisite(self) -> Option<&'static str> {
        match self {
            RagStore::InMemory => None,
            RagStore::PgVector => Some("the `vector` Postgres extension is not enabled"),
        }
    }
}

/// Mirrors `adk_rag::RagConfig` — four fields, all with defaults. The whole UI
/// cost of retrieval.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RagConfig {
    pub chunk_size: usize,
    pub chunk_overlap: usize,
    pub top_k: usize,
    pub similarity_threshold: f32,
}

impl Default for RagConfig {
    fn default() -> Self {
        Self {
            chunk_size: 512,
            chunk_overlap: 100,
            top_k: 10,
            similarity_threshold: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Embedder {
    #[default]
    Gemini,
    OpenAi,
}

/// Retrieval is two things. Ingestion is a project resource; querying is an
/// agent attachment (`RagTool`). Modelling it as one retriever node produces
/// graphs that query an index nothing populated.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RagService {
    pub store: RagStore,
    pub config: RagConfig,
    pub embedder: Embedder,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelemetryConfig {
    /// OTLP endpoint. `adk-telemetry` is declared in the workspace and consumed
    /// by no crate today; configuring this is what changes that.
    pub otlp_endpoint: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ProjectServices {
    #[serde(default)]
    pub artifact: ArtifactBackend,
    #[serde(default)]
    pub rag: Option<RagService>,
    #[serde(default)]
    pub memory: MemoryBackend,
    #[serde(default)]
    pub telemetry: Option<TelemetryConfig>,
}

/// A service a node can require. Kept separate from the backends so a check can
/// ask "is this satisfied?" without knowing which backend was chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceKind {
    Artifact,
    Rag,
    Memory,
}

impl ServiceKind {
    pub fn label(self) -> &'static str {
        match self {
            ServiceKind::Artifact => "artifact store",
            ServiceKind::Rag => "retrieval index",
            ServiceKind::Memory => "memory service",
        }
    }
}

impl ProjectServices {
    /// Whether a required service is configured.
    pub fn satisfies(&self, kind: ServiceKind) -> bool {
        match kind {
            ServiceKind::Artifact => self.artifact != ArtifactBackend::None,
            ServiceKind::Rag => self.rag.is_some(),
            ServiceKind::Memory => self.memory != MemoryBackend::None,
        }
    }
}
