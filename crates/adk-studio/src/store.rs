//! Where a project lives.
//!
//! studio-next depends on no database. It defines the shape of storage and one
//! in-memory implementation; the platform supplies a Postgres one over the
//! `studio_projects` table. That is what lets the same API serve the standalone
//! developer binary and a multi-tenant deployment without branching.
//!
//! Design §13, requirements 10.1–10.5.

use crate::evaluation_evidence::{
    CompleteEvaluationRun, CreateEvaluationRun, StoredEvaluationBaseline, StoredEvaluationRun,
    StoredEvaluationSuiteVersion,
};
use crate::pipeline::PipelineStrategy;
use crate::schema::{NodeKind, ProjectSchema};
use adk_studio_core::{
    ComponentPackage, ComponentPackageAccess, EvaluationSuite, ExecutionSnapshotContent,
    MigrationReport, ResolvedComponentPackage, Sha256Digest, SnapshotOptions, StudioProjectBundle,
    executable_checksum, layout_checksum, validate_bundle,
};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::sync::RwLock;
use uuid::Uuid;

/// The workspace a request may see, and nothing else.
///
/// Mirrors `adk_studio::WorkspaceScope` so the two Studios scope identically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WorkspaceScope(Uuid);

impl WorkspaceScope {
    pub fn new(workspace_id: Uuid) -> Self {
        Self(workspace_id)
    }

    /// The scope the standalone developer binary runs in, which has no tenant.
    pub fn local() -> Self {
        Self(Uuid::nil())
    }

    pub fn id(self) -> Uuid {
        self.0
    }
}

/// Authenticated author attached by the hosting surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ActorId(Uuid);

impl ActorId {
    pub fn new(user_id: Uuid) -> Self {
        Self(user_id)
    }

    pub fn local() -> Self {
        Self(Uuid::nil())
    }

    pub fn id(self) -> Uuid {
        self.0
    }
}

/// What storage failed at, in terms the UI can render.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("no project with that id in this workspace")]
    NotFound,
    /// The workspace already has a project of that name. Reported before
    /// anything is created, per requirement 1.4.
    #[error("this workspace already has a project called `{0}`")]
    NameTaken(String),
    #[error("expected revision {expected}, but the current revision is {current}")]
    RevisionConflict { expected: u64, current: u64 },
    #[error("canonical document is invalid: {0}")]
    InvalidDocument(String),
    #[error("idempotency key was already used for different snapshot content")]
    IdempotencyConflict,
    #[error("component package `{package_id}` version `{version}` already exists")]
    PackageVersionTaken {
        package_id: Uuid,
        version: semver::Version,
    },
    /// A list request carried a cursor this store did not issue.
    #[error("invalid pagination cursor")]
    InvalidCursor,
    /// A legacy project cannot be represented canonically yet. The codes name
    /// what blocks it; the project stays editable through the legacy alias.
    #[error("this legacy project needs repairs before it can be saved canonically: {}", .codes.join(", "))]
    LegacyMigrationBlocked { codes: Vec<String> },
    /// A legacy-alias write targeted a project that already has canonical
    /// revisions; only the revisioned API may change it.
    #[error("this project has canonical revisions; save it through the canonical Studio API")]
    CanonicalApiRequired,
    /// Releases, deployments, previews, evaluation evidence, or published
    /// component packages still reference the project, and that history is
    /// immutable.
    #[error(
        "this project has releases, deployments, previews, evaluation evidence, or published \
         component packages that must be kept, so it cannot be deleted"
    )]
    HasImmutableHistory,
    #[error("{0}")]
    Backend(String),
}

/// Page size used when a list request does not ask for one.
pub const DEFAULT_PAGE_SIZE: u32 = 50;

/// Largest page any Studio list returns.
pub const MAX_PAGE_SIZE: u32 = 100;

/// Cursor and size for one page of a list. `cursor` is the previous page's
/// `next_cursor`; absent, the list starts from the beginning.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageRequest {
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

impl PageRequest {
    /// Requested page size clamped into `1..=MAX_PAGE_SIZE`.
    pub fn limit(&self) -> u32 {
        self.limit
            .unwrap_or(DEFAULT_PAGE_SIZE)
            .clamp(1, MAX_PAGE_SIZE)
    }

    /// The cursor, treating an empty one as the first page.
    pub fn cursor(&self) -> Option<&str> {
        self.cursor
            .as_deref()
            .map(str::trim)
            .filter(|cursor| !cursor.is_empty())
    }
}

/// One page of a keyset-paginated list, matching the platform's
/// `{items, next_cursor, has_more}` contract.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// Pass back as `cursor` to fetch the next page; absent on the last page.
    pub next_cursor: Option<String>,
    pub has_more: bool,
}

impl<T> Page<T> {
    /// Turn rows fetched with `LIMIT limit + 1` into a page: the extra row only
    /// signals `has_more`, and `next_cursor` points at the last returned row.
    pub fn from_rows(mut items: Vec<T>, limit: u32, cursor_of: impl Fn(&T) -> String) -> Self {
        let has_more = items.len() > limit as usize;
        items.truncate(limit as usize);
        let next_cursor = if has_more {
            items.last().map(cursor_of)
        } else {
            None
        };
        Self {
            items,
            next_cursor,
            has_more,
        }
    }

    /// Transform every item while keeping the page position.
    pub fn map<U>(self, transform: impl FnMut(T) -> U) -> Page<U> {
        Page {
            items: self.items.into_iter().map(transform).collect(),
            next_cursor: self.next_cursor,
            has_more: self.has_more,
        }
    }
}

/// Snapshot lifetime. Durable snapshots are release candidates; ephemeral
/// snapshots may be collected after their expiry boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotRetention {
    Ephemeral,
    Durable,
}

/// Mutation inputs not derived from canonical executable content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateExecutionSnapshot {
    pub actor_id: Uuid,
    pub retention: SnapshotRetention,
    pub expires_at: Option<String>,
    pub idempotency_key: Option<String>,
}

/// Immutable snapshot metadata plus its self-contained source artifact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredExecutionSnapshot {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub project_id: Uuid,
    pub project_revision: u64,
    pub target: adk_studio_core::SnapshotTarget,
    pub options: SnapshotOptions,
    pub snapshot_checksum: Sha256Digest,
    pub source_checksum: Sha256Digest,
    pub dependency_lock_checksum: Sha256Digest,
    pub artifact_id: Uuid,
    pub retention: SnapshotRetention,
    pub expires_at: Option<String>,
    pub promoted: bool,
    pub active_session_count: u64,
    pub idempotency_key: Option<String>,
    pub created_by: Uuid,
    pub created_at: String,
    pub content: ExecutionSnapshotContent,
}

/// Snapshot list representation that does not load or return the source blob.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionSnapshotSummary {
    pub id: Uuid,
    pub project_id: Uuid,
    pub project_revision: u64,
    pub target: adk_studio_core::SnapshotTarget,
    pub snapshot_checksum: Sha256Digest,
    pub source_checksum: Sha256Digest,
    pub dependency_lock_checksum: Sha256Digest,
    pub artifact_id: Uuid,
    pub retention: SnapshotRetention,
    pub expires_at: Option<String>,
    pub promoted: bool,
    pub active_session_count: u64,
    pub created_at: String,
}

impl From<&StoredExecutionSnapshot> for ExecutionSnapshotSummary {
    fn from(value: &StoredExecutionSnapshot) -> Self {
        Self {
            id: value.id,
            project_id: value.project_id,
            project_revision: value.project_revision,
            target: value.target,
            snapshot_checksum: value.snapshot_checksum.clone(),
            source_checksum: value.source_checksum.clone(),
            dependency_lock_checksum: value.dependency_lock_checksum.clone(),
            artifact_id: value.artifact_id,
            retention: value.retention,
            expires_at: value.expires_at.clone(),
            promoted: value.promoted,
            active_session_count: value.active_session_count,
            created_at: value.created_at.clone(),
        }
    }
}

/// Immutable snapshot persistence shared by standalone and Enterprise hosts.
#[async_trait]
pub trait ExecutionSnapshotStore: Send + Sync {
    async fn create_snapshot(
        &self,
        ws: WorkspaceScope,
        request: CreateExecutionSnapshot,
        content: ExecutionSnapshotContent,
    ) -> Result<StoredExecutionSnapshot, StoreError>;
    async fn list_snapshots(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
    ) -> Result<Vec<StoredExecutionSnapshot>, StoreError>;
    async fn get_snapshot(
        &self,
        ws: WorkspaceScope,
        snapshot_id: Uuid,
    ) -> Result<StoredExecutionSnapshot, StoreError>;
    /// Adjust the number of live sessions pinning a snapshot. Negative updates
    /// fail instead of underflowing so cleanup can never become unsafe.
    async fn change_active_snapshot_sessions(
        &self,
        ws: WorkspaceScope,
        snapshot_id: Uuid,
        delta: i64,
    ) -> Result<u64, StoreError>;
    /// Delete only snapshots satisfying every safe-cleanup predicate.
    async fn cleanup_expired_snapshots(
        &self,
        ws: WorkspaceScope,
        now: &str,
    ) -> Result<Vec<Uuid>, StoreError>;
}

/// Immutable evaluation evidence persistence shared by standalone and
/// Enterprise hosts.
#[async_trait]
pub trait EvaluationEvidenceStore: Send + Sync {
    /// Read the latest baseline used by the temporary legacy evaluation API.
    /// The canonical API stores richer run-linked baselines below; this method
    /// keeps the compatibility route durable until that route is removed.
    async fn legacy_evaluation_baseline(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
    ) -> Result<Option<crate::eval::Baseline>, StoreError>;
    /// Append a baseline for the temporary legacy evaluation API.
    async fn append_legacy_evaluation_baseline(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
        baseline: &crate::eval::Baseline,
        actor_id: Uuid,
    ) -> Result<(), StoreError>;
    async fn persist_suite_version(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
        project_revision: u64,
        suite: &EvaluationSuite,
        checksum: Sha256Digest,
        actor_id: Uuid,
    ) -> Result<StoredEvaluationSuiteVersion, StoreError>;
    async fn create_evaluation_run(
        &self,
        ws: WorkspaceScope,
        request: CreateEvaluationRun,
    ) -> Result<StoredEvaluationRun, StoreError>;
    async fn complete_evaluation_run(
        &self,
        ws: WorkspaceScope,
        run_id: Uuid,
        completion: CompleteEvaluationRun,
    ) -> Result<StoredEvaluationRun, StoreError>;
    async fn list_evaluation_runs(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
        suite_id: Option<Uuid>,
    ) -> Result<Vec<StoredEvaluationRun>, StoreError>;
    async fn latest_evaluation_baseline(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
        suite_id: Uuid,
    ) -> Result<Option<StoredEvaluationBaseline>, StoreError>;
    async fn set_evaluation_baseline(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
        suite_id: Uuid,
        run_id: Uuid,
        actor_id: Uuid,
    ) -> Result<StoredEvaluationBaseline, StoreError>;
}

/// Immutable, workspace-scoped component package registry shared by local and
/// Enterprise hosts.
#[async_trait]
pub trait ComponentPackageStore: Send + Sync {
    async fn publish_component_package(
        &self,
        ws: WorkspaceScope,
        package: ComponentPackage,
    ) -> Result<ComponentPackage, StoreError>;
    async fn list_component_packages(
        &self,
        ws: WorkspaceScope,
    ) -> Result<Vec<ComponentPackage>, StoreError>;
    async fn get_component_package(
        &self,
        ws: WorkspaceScope,
        package_id: Uuid,
        version: &semver::Version,
    ) -> Result<ComponentPackage, StoreError>;
    /// Return exact releases together with their current registry policy.
    async fn list_resolved_component_packages(
        &self,
        ws: WorkspaceScope,
    ) -> Result<Vec<ResolvedComponentPackage>, StoreError>;
    /// Mutate registry policy without changing the immutable package record.
    async fn set_component_package_access(
        &self,
        ws: WorkspaceScope,
        package_id: Uuid,
        version: &semver::Version,
        access: ComponentPackageAccess,
    ) -> Result<ResolvedComponentPackage, StoreError>;
}

/// One workflow inside a saved project — enough for the picker in requirement
/// 1.6 without loading every project in full.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkflowSummary {
    pub key: String,
    pub label: String,
    /// Nodes excluding the graph terminals, which are structural.
    pub nodes: usize,
}

/// A saved project as the New project screen lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectSummary {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub updated_at: String,
    pub workflows: Vec<WorkflowSummary>,
}

impl ProjectSummary {
    /// Summarise without cloning the whole project into the response.
    pub fn of(id: Uuid, updated_at: String, p: &ProjectSchema) -> Self {
        let mut workflows: Vec<WorkflowSummary> = p
            .workflows
            .iter()
            .map(|(key, w)| WorkflowSummary {
                key: key.clone(),
                label: w.label.clone(),
                nodes: w
                    .nodes
                    .iter()
                    .filter(|n| !matches!(n.kind, NodeKind::Start | NodeKind::End))
                    .count(),
            })
            .collect();
        // `workflows` is a HashMap, so an order has to be imposed or the picker
        // reshuffles between requests.
        workflows.sort_by(|a, b| a.key.cmp(&b.key));
        Self {
            id,
            name: p.name.clone(),
            description: p.description.clone(),
            updated_at,
            workflows,
        }
    }
}

#[async_trait]
pub trait ProjectStore: Send + Sync {
    /// Legacy (unrevisioned) projects, most-recently-updated first, per
    /// requirement 10.2, one page at a time.
    async fn list(
        &self,
        ws: WorkspaceScope,
        page: &PageRequest,
    ) -> Result<Page<ProjectSummary>, StoreError>;
    /// Load a legacy project. A project that already has canonical revisions
    /// is refused with [`StoreError::CanonicalApiRequired`].
    async fn load(&self, ws: WorkspaceScope, id: Uuid) -> Result<ProjectSchema, StoreError>;
    async fn create(
        &self,
        ws: WorkspaceScope,
        by: Uuid,
        p: &ProjectSchema,
    ) -> Result<Uuid, StoreError>;
    /// Overwrite a legacy project. Refused with
    /// [`StoreError::CanonicalApiRequired`] once the project is revisioned, so
    /// the compatibility alias can never bypass optimistic concurrency.
    async fn save(&self, ws: WorkspaceScope, id: Uuid, p: &ProjectSchema)
    -> Result<(), StoreError>;
    async fn delete(&self, ws: WorkspaceScope, id: Uuid) -> Result<(), StoreError>;
}

/// Metadata returned without loading the immutable project document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanonicalProjectSummary {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub current_revision: u64,
    /// Pipeline strategy revisions are intentionally independent from document
    /// revisions so changing build policy never mutates executable semantics.
    pub current_pipeline_revision: Option<u64>,
    pub updated_at: String,
}

/// One immutable canonical project revision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectRevision {
    pub project_id: Uuid,
    pub revision: u64,
    pub author_id: Uuid,
    pub bundle: StudioProjectBundle,
    pub executable_checksum: Sha256Digest,
    pub layout_checksum: Sha256Digest,
    pub restored_from_revision: Option<u64>,
    pub created_at: String,
}

/// Revision metadata listed without decoding the stored documents, so one
/// unreadable revision cannot hide the rest of a project's history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRevisionSummary {
    pub project_id: Uuid,
    pub revision: u64,
    pub author_id: Uuid,
    pub executable_checksum: Sha256Digest,
    pub layout_checksum: Sha256Digest,
    pub restored_from_revision: Option<u64>,
    pub created_at: String,
}

impl From<&ProjectRevision> for ProjectRevisionSummary {
    fn from(revision: &ProjectRevision) -> Self {
        Self {
            project_id: revision.project_id,
            revision: revision.revision,
            author_id: revision.author_id,
            executable_checksum: revision.executable_checksum.clone(),
            layout_checksum: revision.layout_checksum.clone(),
            restored_from_revision: revision.restored_from_revision,
            created_at: revision.created_at.clone(),
        }
    }
}

/// Current metadata and immutable revision loaded together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadedProject {
    pub metadata: CanonicalProjectSummary,
    pub revision: ProjectRevision,
    /// Present only for a lazily adapted legacy row. Blockers keep the preview
    /// readable while making required repairs explicit before revision 1.
    pub migration_report: Option<MigrationReport>,
}

/// Request to append one canonical revision if the caller is still current.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveProjectRevision {
    pub expected_revision: u64,
    pub author_id: Uuid,
    pub bundle: StudioProjectBundle,
}

/// Request to restore an immutable historical revision as a new revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreProjectRevision {
    pub expected_revision: u64,
    pub target_revision: u64,
    pub author_id: Uuid,
}

/// Operational pipeline metadata, revisioned independently from the project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PipelineStrategyState {
    pub project_id: Uuid,
    pub revision: u64,
    pub strategy: PipelineStrategy,
    pub updated_by: Uuid,
    pub updated_at: String,
}

/// Optimistic update for operational pipeline metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavePipelineStrategy {
    pub expected_revision: u64,
    pub author_id: Uuid,
    pub strategy: PipelineStrategy,
}

/// Canonical persistence contract shared by standalone and Enterprise hosts.
#[async_trait]
pub trait RevisionedProjectStore: Send + Sync {
    /// Project metadata, most-recently-updated first, one page at a time.
    async fn list_revisioned(
        &self,
        ws: WorkspaceScope,
        page: &PageRequest,
    ) -> Result<Page<CanonicalProjectSummary>, StoreError>;
    async fn load_revisioned(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
    ) -> Result<LoadedProject, StoreError>;
    /// Create revision 1. The store assigns the project id: the bundle's own
    /// `project_id` is replaced, so a client can never choose, or collide
    /// with, an identity held by another workspace.
    async fn create_revisioned(
        &self,
        ws: WorkspaceScope,
        author_id: Uuid,
        bundle: &StudioProjectBundle,
    ) -> Result<LoadedProject, StoreError>;
    /// Append a revision if `expected_revision` is still current. For a lazily
    /// adapted legacy project (`expected_revision` 0), a host with legacy rows
    /// first materialises the reviewed migration as revision 1 under the same
    /// lock, then appends the save as revision 2.
    async fn save_revisioned(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        request: SaveProjectRevision,
    ) -> Result<LoadedProject, StoreError>;
    /// Revision metadata, newest first, one page at a time. Documents are not
    /// decoded; use [`RevisionedProjectStore::get_revision`] for one.
    async fn revision_history(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        page: &PageRequest,
    ) -> Result<Page<ProjectRevisionSummary>, StoreError>;
    /// One immutable revision with its documents.
    async fn get_revision(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        revision: u64,
    ) -> Result<ProjectRevision, StoreError>;
    async fn restore_revisioned(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        request: RestoreProjectRevision,
    ) -> Result<LoadedProject, StoreError>;
    async fn load_pipeline_strategy(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
    ) -> Result<PipelineStrategyState, StoreError>;
    async fn save_pipeline_strategy(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        request: SavePipelineStrategy,
    ) -> Result<PipelineStrategyState, StoreError>;
    async fn delete_revisioned(&self, ws: WorkspaceScope, id: Uuid) -> Result<(), StoreError>;
}

/// Storage for the standalone binary and for tests: correct, scoped, and gone on
/// restart. The API behaves identically over this and over Postgres.
type MemoryProjectRows = HashMap<WorkspaceScope, Vec<(Uuid, u64, ProjectSchema)>>;

#[derive(Debug, Clone)]
struct MemoryCanonicalProject {
    metadata: CanonicalProjectSummary,
    revisions: Vec<ProjectRevision>,
    pipeline: PipelineStrategyState,
}

type MemoryCanonicalRows = HashMap<WorkspaceScope, Vec<MemoryCanonicalProject>>;
type MemorySnapshotRows = HashMap<WorkspaceScope, Vec<StoredExecutionSnapshot>>;
type MemorySnapshotIdempotency = HashMap<WorkspaceScope, HashMap<String, (Uuid, Sha256Digest)>>;
type MemoryEvaluationSuiteRows = HashMap<WorkspaceScope, Vec<StoredEvaluationSuiteVersion>>;
type MemoryEvaluationRunRows = HashMap<WorkspaceScope, Vec<StoredEvaluationRun>>;
type MemoryEvaluationBaselineRows = HashMap<WorkspaceScope, Vec<StoredEvaluationBaseline>>;
type MemoryLegacyEvaluationBaselineRows =
    HashMap<WorkspaceScope, HashMap<Uuid, Vec<crate::eval::Baseline>>>;
type MemoryComponentPackageRows = HashMap<WorkspaceScope, Vec<ResolvedComponentPackage>>;

#[derive(Default)]
pub struct MemoryStore {
    /// Keyed by workspace so the scoping rule is exercised even here — a bug
    /// that only appears under a real tenant is a bug found too late.
    projects: RwLock<MemoryProjectRows>,
    canonical_projects: RwLock<MemoryCanonicalRows>,
    snapshots: RwLock<MemorySnapshotRows>,
    snapshot_idempotency: RwLock<MemorySnapshotIdempotency>,
    evaluation_suites: RwLock<MemoryEvaluationSuiteRows>,
    evaluation_runs: RwLock<MemoryEvaluationRunRows>,
    evaluation_baselines: RwLock<MemoryEvaluationBaselineRows>,
    legacy_evaluation_baselines: RwLock<MemoryLegacyEvaluationBaselineRows>,
    component_packages: RwLock<MemoryComponentPackageRows>,
    /// Monotonic stand-in for `updated_at`: a clock would make tests flaky.
    tick: RwLock<u64>,
}

#[async_trait]
impl ExecutionSnapshotStore for MemoryStore {
    async fn create_snapshot(
        &self,
        ws: WorkspaceScope,
        request: CreateExecutionSnapshot,
        content: ExecutionSnapshotContent,
    ) -> Result<StoredExecutionSnapshot, StoreError> {
        let mut all = self.snapshots.write().expect("snapshots lock");
        let snapshots = all.entry(ws).or_default();
        let mut idempotency = self
            .snapshot_idempotency
            .write()
            .expect("snapshot idempotency lock");
        let claims = idempotency.entry(ws).or_default();
        if let Some(key) = request.idempotency_key.as_deref()
            && let Some((snapshot_id, checksum)) = claims.get(key)
        {
            if checksum != &content.snapshot_checksum {
                return Err(StoreError::IdempotencyConflict);
            }
            return snapshots
                .iter()
                .find(|snapshot| snapshot.id == *snapshot_id)
                .cloned()
                .ok_or_else(|| StoreError::Backend("idempotency claim has no snapshot".into()));
        }
        if let Some(existing) = snapshots.iter().find(|snapshot| {
            snapshot.snapshot_checksum == content.snapshot_checksum
                && snapshot.project_id == content.project_id
        }) {
            if let Some(key) = request.idempotency_key {
                claims.insert(key, (existing.id, existing.snapshot_checksum.clone()));
            }
            return Ok(existing.clone());
        }
        let id = Uuid::now_v7();
        let stored = StoredExecutionSnapshot {
            id,
            workspace_id: ws.id(),
            project_id: content.project_id,
            project_revision: content.project_revision,
            target: content.target,
            options: content.options.clone(),
            snapshot_checksum: content.snapshot_checksum.clone(),
            source_checksum: content.source_checksum.clone(),
            dependency_lock_checksum: content.dependency_lock.checksum.clone(),
            artifact_id: Uuid::now_v7(),
            retention: request.retention,
            expires_at: request.expires_at,
            promoted: false,
            active_session_count: 0,
            idempotency_key: request.idempotency_key,
            created_by: request.actor_id,
            created_at: chrono::Utc::now().to_rfc3339(),
            content,
        };
        snapshots.push(stored.clone());
        if let Some(key) = &stored.idempotency_key {
            claims.insert(key.clone(), (stored.id, stored.snapshot_checksum.clone()));
        }
        Ok(stored)
    }

    async fn list_snapshots(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
    ) -> Result<Vec<StoredExecutionSnapshot>, StoreError> {
        let mut rows: Vec<StoredExecutionSnapshot> = self
            .snapshots
            .read()
            .expect("snapshots lock")
            .get(&ws)
            .map(|rows| {
                rows.iter()
                    .filter(|row| row.project_id == project_id)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        rows.sort_by(|left: &StoredExecutionSnapshot, right| {
            right.created_at.cmp(&left.created_at)
        });
        Ok(rows)
    }

    async fn get_snapshot(
        &self,
        ws: WorkspaceScope,
        snapshot_id: Uuid,
    ) -> Result<StoredExecutionSnapshot, StoreError> {
        self.snapshots
            .read()
            .expect("snapshots lock")
            .get(&ws)
            .and_then(|rows| rows.iter().find(|row| row.id == snapshot_id))
            .cloned()
            .ok_or(StoreError::NotFound)
    }

    async fn change_active_snapshot_sessions(
        &self,
        ws: WorkspaceScope,
        snapshot_id: Uuid,
        delta: i64,
    ) -> Result<u64, StoreError> {
        let mut all = self.snapshots.write().expect("snapshots lock");
        let snapshot = all
            .get_mut(&ws)
            .and_then(|rows| rows.iter_mut().find(|row| row.id == snapshot_id))
            .ok_or(StoreError::NotFound)?;
        let next = i128::from(snapshot.active_session_count) + i128::from(delta);
        if next < 0 || next > i128::from(u64::MAX) {
            return Err(StoreError::Backend(
                "active snapshot session count would be invalid".into(),
            ));
        }
        snapshot.active_session_count = next as u64;
        Ok(snapshot.active_session_count)
    }

    async fn cleanup_expired_snapshots(
        &self,
        ws: WorkspaceScope,
        now: &str,
    ) -> Result<Vec<Uuid>, StoreError> {
        let mut all = self.snapshots.write().expect("snapshots lock");
        let rows = all.entry(ws).or_default();
        let removable: BTreeSet<Uuid> = rows
            .iter()
            .filter(|row| {
                row.retention == SnapshotRetention::Ephemeral
                    && !row.promoted
                    && row.active_session_count == 0
                    && row
                        .expires_at
                        .as_deref()
                        .is_some_and(|expires| expires <= now)
            })
            .map(|row| row.id)
            .collect();
        rows.retain(|row| !removable.contains(&row.id));
        if let Some(claims) = self
            .snapshot_idempotency
            .write()
            .expect("snapshot idempotency lock")
            .get_mut(&ws)
        {
            claims.retain(|_, (snapshot_id, _)| !removable.contains(snapshot_id));
        }
        Ok(removable.into_iter().collect())
    }
}

#[async_trait]
impl EvaluationEvidenceStore for MemoryStore {
    async fn legacy_evaluation_baseline(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
    ) -> Result<Option<crate::eval::Baseline>, StoreError> {
        Ok(self
            .legacy_evaluation_baselines
            .read()
            .expect("legacy evaluation baselines lock")
            .get(&ws)
            .and_then(|projects| projects.get(&project_id))
            .and_then(|history| history.last())
            .cloned())
    }

    async fn append_legacy_evaluation_baseline(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
        baseline: &crate::eval::Baseline,
        _actor_id: Uuid,
    ) -> Result<(), StoreError> {
        self.legacy_evaluation_baselines
            .write()
            .expect("legacy evaluation baselines lock")
            .entry(ws)
            .or_default()
            .entry(project_id)
            .or_default()
            .push(baseline.clone());
        Ok(())
    }

    async fn persist_suite_version(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
        project_revision: u64,
        suite: &EvaluationSuite,
        checksum: Sha256Digest,
        actor_id: Uuid,
    ) -> Result<StoredEvaluationSuiteVersion, StoreError> {
        let mut all = self
            .evaluation_suites
            .write()
            .expect("evaluation suites lock");
        let rows = all.entry(ws).or_default();
        if let Some(existing) = rows.iter().find(|row| {
            row.project_id == project_id && row.suite_id == suite.id && row.checksum == checksum
        }) {
            return Ok(existing.clone());
        }
        let version = rows
            .iter()
            .filter(|row| row.project_id == project_id && row.suite_id == suite.id)
            .map(|row| row.version)
            .max()
            .unwrap_or_default()
            + 1;
        let stored = StoredEvaluationSuiteVersion {
            id: Uuid::now_v7(),
            workspace_id: ws.id(),
            project_id,
            project_revision,
            suite_id: suite.id,
            version,
            checksum,
            suite: suite.clone(),
            created_by: actor_id,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        rows.push(stored.clone());
        Ok(stored)
    }

    async fn create_evaluation_run(
        &self,
        ws: WorkspaceScope,
        request: CreateEvaluationRun,
    ) -> Result<StoredEvaluationRun, StoreError> {
        if request.workspace_id != ws.id() {
            return Err(StoreError::NotFound);
        }
        let suite_exists = self
            .evaluation_suites
            .read()
            .expect("evaluation suites lock")
            .get(&ws)
            .is_some_and(|rows| {
                rows.iter().any(|row| {
                    // A suite version is recorded at the revision that first
                    // held it and stays the same suite while later revisions
                    // change other things, so it may be older than the run.
                    row.id == request.suite_version_id
                        && row.project_id == request.project_id
                        && row.project_revision <= request.project_revision
                })
            });
        if !suite_exists {
            return Err(StoreError::NotFound);
        }
        let snapshot_exists = self
            .snapshots
            .read()
            .expect("snapshots lock")
            .get(&ws)
            .is_some_and(|rows| {
                rows.iter().any(|row| {
                    // Editing only the tests leaves what runs unchanged, so
                    // the snapshot is the one taken at an earlier revision.
                    row.id == request.snapshot_id
                        && row.project_id == request.project_id
                        && row.project_revision <= request.project_revision
                })
            });
        if !snapshot_exists {
            return Err(StoreError::NotFound);
        }
        let stored = StoredEvaluationRun {
            id: Uuid::now_v7(),
            workspace_id: request.workspace_id,
            project_id: request.project_id,
            project_revision: request.project_revision,
            suite_version_id: request.suite_version_id,
            snapshot_id: request.snapshot_id,
            binding_fingerprint: request.binding_fingerprint,
            runner_version: crate::evaluation_evidence::EVALUATION_RUNNER_VERSION.into(),
            mode: request.mode,
            status: crate::evaluation_evidence::EvaluationRunStatus::Running,
            cases: Vec::new(),
            regressions: Vec::new(),
            created_by: request.created_by,
            created_at: chrono::Utc::now().to_rfc3339(),
            completed_at: None,
        };
        self.evaluation_runs
            .write()
            .expect("evaluation runs lock")
            .entry(ws)
            .or_default()
            .push(stored.clone());
        Ok(stored)
    }

    async fn complete_evaluation_run(
        &self,
        ws: WorkspaceScope,
        run_id: Uuid,
        completion: CompleteEvaluationRun,
    ) -> Result<StoredEvaluationRun, StoreError> {
        if completion.status == crate::evaluation_evidence::EvaluationRunStatus::Running {
            return Err(StoreError::Backend(
                "evaluation completion requires a terminal status".into(),
            ));
        }
        let mut all = self.evaluation_runs.write().expect("evaluation runs lock");
        let run = all
            .get_mut(&ws)
            .and_then(|rows| rows.iter_mut().find(|row| row.id == run_id))
            .ok_or(StoreError::NotFound)?;
        if run.status != crate::evaluation_evidence::EvaluationRunStatus::Running {
            return Err(StoreError::Backend(
                "evaluation run is already terminal".into(),
            ));
        }
        run.status = completion.status;
        run.cases = completion.cases;
        run.regressions = completion.regressions;
        run.completed_at = Some(chrono::Utc::now().to_rfc3339());
        Ok(run.clone())
    }

    async fn list_evaluation_runs(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
        suite_id: Option<Uuid>,
    ) -> Result<Vec<StoredEvaluationRun>, StoreError> {
        let suite_versions = self
            .evaluation_suites
            .read()
            .expect("evaluation suites lock");
        let allowed_versions = suite_versions
            .get(&ws)
            .into_iter()
            .flatten()
            .filter(|row| {
                row.project_id == project_id && suite_id.is_none_or(|id| row.suite_id == id)
            })
            .map(|row| row.id)
            .collect::<BTreeSet<_>>();
        let mut rows = self
            .evaluation_runs
            .read()
            .expect("evaluation runs lock")
            .get(&ws)
            .into_iter()
            .flatten()
            .filter(|row| {
                row.project_id == project_id && allowed_versions.contains(&row.suite_version_id)
            })
            .cloned()
            .collect::<Vec<_>>();
        rows.sort_by_key(|row| std::cmp::Reverse(row.id));
        Ok(rows)
    }

    async fn latest_evaluation_baseline(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
        suite_id: Uuid,
    ) -> Result<Option<StoredEvaluationBaseline>, StoreError> {
        Ok(self
            .evaluation_baselines
            .read()
            .expect("evaluation baselines lock")
            .get(&ws)
            .and_then(|rows| {
                rows.iter()
                    .rev()
                    .find(|row| row.project_id == project_id && row.suite_id == suite_id)
            })
            .cloned())
    }

    async fn set_evaluation_baseline(
        &self,
        ws: WorkspaceScope,
        project_id: Uuid,
        suite_id: Uuid,
        run_id: Uuid,
        actor_id: Uuid,
    ) -> Result<StoredEvaluationBaseline, StoreError> {
        let runs = self.evaluation_runs.read().expect("evaluation runs lock");
        let run = runs
            .get(&ws)
            .and_then(|rows| {
                rows.iter().find(|row| {
                    row.id == run_id
                        && row.project_id == project_id
                        && row.status != crate::evaluation_evidence::EvaluationRunStatus::Running
                })
            })
            .ok_or(StoreError::NotFound)?;
        let suite_version_id = run.suite_version_id;
        drop(runs);
        let suite_matches = self
            .evaluation_suites
            .read()
            .expect("evaluation suites lock")
            .get(&ws)
            .is_some_and(|rows| {
                rows.iter()
                    .any(|row| row.id == suite_version_id && row.suite_id == suite_id)
            });
        if !suite_matches {
            return Err(StoreError::NotFound);
        }
        let baseline = StoredEvaluationBaseline {
            id: Uuid::now_v7(),
            workspace_id: ws.id(),
            project_id,
            suite_id,
            suite_version_id,
            run_id,
            created_by: actor_id,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        self.evaluation_baselines
            .write()
            .expect("evaluation baselines lock")
            .entry(ws)
            .or_default()
            .push(baseline.clone());
        Ok(baseline)
    }
}

#[async_trait]
impl ComponentPackageStore for MemoryStore {
    async fn publish_component_package(
        &self,
        ws: WorkspaceScope,
        package: ComponentPackage,
    ) -> Result<ComponentPackage, StoreError> {
        package
            .verify()
            .map_err(|error| StoreError::InvalidDocument(error.to_string()))?;
        let source_exists = self
            .canonical_projects
            .read()
            .expect("canonical projects lock")
            .get(&ws)
            .is_some_and(|projects| {
                projects.iter().any(|project| {
                    project.metadata.id == package.provenance.source_project_id
                        && project.revisions.iter().any(|revision| {
                            revision.revision == package.provenance.source_project_revision
                        })
                })
            });
        if !source_exists {
            return Err(StoreError::NotFound);
        }
        let mut rows = self
            .component_packages
            .write()
            .expect("component packages lock");
        let rows = rows.entry(ws).or_default();
        if rows.iter().any(|row| {
            row.package.package_id == package.package_id && row.package.version == package.version
        }) {
            return Err(StoreError::PackageVersionTaken {
                package_id: package.package_id,
                version: package.version.clone(),
            });
        }
        rows.push(ResolvedComponentPackage {
            package: package.clone(),
            access: ComponentPackageAccess::Allowed,
        });
        Ok(package)
    }

    async fn list_component_packages(
        &self,
        ws: WorkspaceScope,
    ) -> Result<Vec<ComponentPackage>, StoreError> {
        let mut rows = self
            .component_packages
            .read()
            .expect("component packages lock")
            .get(&ws)
            .cloned()
            .unwrap_or_default();
        rows.sort_by(|left, right| {
            left.package
                .name
                .cmp(&right.package.name)
                .then_with(|| right.package.version.cmp(&left.package.version))
        });
        Ok(rows.into_iter().map(|row| row.package).collect())
    }

    async fn get_component_package(
        &self,
        ws: WorkspaceScope,
        package_id: Uuid,
        version: &semver::Version,
    ) -> Result<ComponentPackage, StoreError> {
        self.component_packages
            .read()
            .expect("component packages lock")
            .get(&ws)
            .and_then(|rows| {
                rows.iter()
                    .find(|row| {
                        row.package.package_id == package_id && &row.package.version == version
                    })
                    .map(|row| row.package.clone())
            })
            .ok_or(StoreError::NotFound)
    }

    async fn list_resolved_component_packages(
        &self,
        ws: WorkspaceScope,
    ) -> Result<Vec<ResolvedComponentPackage>, StoreError> {
        let mut rows = self
            .component_packages
            .read()
            .expect("component packages lock")
            .get(&ws)
            .cloned()
            .unwrap_or_default();
        rows.sort_by(|left, right| {
            left.package
                .name
                .cmp(&right.package.name)
                .then_with(|| right.package.version.cmp(&left.package.version))
        });
        Ok(rows)
    }

    async fn set_component_package_access(
        &self,
        ws: WorkspaceScope,
        package_id: Uuid,
        version: &semver::Version,
        access: ComponentPackageAccess,
    ) -> Result<ResolvedComponentPackage, StoreError> {
        let mut rows = self
            .component_packages
            .write()
            .expect("component packages lock");
        let row = rows
            .get_mut(&ws)
            .and_then(|rows| {
                rows.iter_mut().find(|row| {
                    row.package.package_id == package_id && &row.package.version == version
                })
            })
            .ok_or(StoreError::NotFound)?;
        row.access = access;
        Ok(row.clone())
    }
}

/// Opaque memory-store cursor: the `(order key, id)` of a page's last row.
fn memory_cursor((key, id): (u64, Uuid)) -> String {
    format!("{key}.{id}")
}

fn parse_memory_cursor(cursor: &str) -> Result<(u64, Uuid), StoreError> {
    let (key, id) = cursor.split_once('.').ok_or(StoreError::InvalidCursor)?;
    Ok((
        key.parse().map_err(|_| StoreError::InvalidCursor)?,
        Uuid::parse_str(id).map_err(|_| StoreError::InvalidCursor)?,
    ))
}

/// Page rows ordered newest first by a descending `(key, id)`.
fn memory_page<T>(
    mut rows: Vec<T>,
    page: &PageRequest,
    key_of: impl Fn(&T) -> (u64, Uuid),
) -> Result<Page<T>, StoreError> {
    let after = page.cursor().map(parse_memory_cursor).transpose()?;
    let limit = page.limit();
    rows.sort_by_key(|row| std::cmp::Reverse(key_of(row)));
    let rows = rows
        .into_iter()
        .filter(|row| after.is_none_or(|after| key_of(row) < after))
        .take(limit as usize + 1)
        .collect();
    Ok(Page::from_rows(rows, limit, |row| {
        memory_cursor(key_of(row))
    }))
}

/// A workspace's evaluation evidence, as one value: what a host that keeps it
/// on disk saves and loads back.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EvaluationEvidence {
    #[serde(default)]
    pub suites: Vec<StoredEvaluationSuiteVersion>,
    #[serde(default)]
    pub runs: Vec<StoredEvaluationRun>,
    #[serde(default)]
    pub baselines: Vec<StoredEvaluationBaseline>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every suite version, run and baseline the workspace holds.
    pub fn export_evaluation_evidence(&self, ws: WorkspaceScope) -> EvaluationEvidence {
        EvaluationEvidence {
            suites: self
                .evaluation_suites
                .read()
                .expect("evaluation suites lock")
                .get(&ws)
                .cloned()
                .unwrap_or_default(),
            runs: self
                .evaluation_runs
                .read()
                .expect("evaluation runs lock")
                .get(&ws)
                .cloned()
                .unwrap_or_default(),
            baselines: self
                .evaluation_baselines
                .read()
                .expect("evaluation baselines lock")
                .get(&ws)
                .cloned()
                .unwrap_or_default(),
        }
    }

    /// Replace the workspace's evaluation evidence with `evidence`. Rows from
    /// another workspace are dropped rather than adopted.
    pub fn import_evaluation_evidence(&self, ws: WorkspaceScope, evidence: EvaluationEvidence) {
        let ours = ws.id();
        self.evaluation_suites
            .write()
            .expect("evaluation suites lock")
            .insert(ws, evidence.suites.into_iter().filter(|row| row.workspace_id == ours).collect());
        self.evaluation_runs
            .write()
            .expect("evaluation runs lock")
            .insert(ws, evidence.runs.into_iter().filter(|row| row.workspace_id == ours).collect());
        self.evaluation_baselines
            .write()
            .expect("evaluation baselines lock")
            .insert(ws, evidence.baselines.into_iter().filter(|row| row.workspace_id == ours).collect());
    }

    /// Adopt a project that already has a durable identity, as revision 1.
    ///
    /// [`RevisionedProjectStore::create_revisioned`] assigns a fresh id because
    /// a remote client must not choose one. A project read from a file on disk
    /// is different: its id is what ties the file to its history, so a host
    /// that owns the files keeps it. Refused if the id or the name is taken.
    pub fn adopt_revisioned(
        &self,
        ws: WorkspaceScope,
        author_id: Uuid,
        bundle: &StudioProjectBundle,
    ) -> Result<LoadedProject, StoreError> {
        let id = bundle.project.project_id;
        let tick = self.next_tick();
        let revision =
            Self::checked_revision(id, 1, author_id, bundle.clone(), None, tick.to_string())?;
        let metadata = CanonicalProjectSummary {
            id,
            name: bundle.project.name.clone(),
            description: bundle.project.description.clone(),
            current_revision: 1,
            current_pipeline_revision: Some(1),
            updated_at: tick.to_string(),
        };
        let mut all = self
            .canonical_projects
            .write()
            .expect("canonical projects lock");
        let projects = all.entry(ws).or_default();
        if projects.iter().any(|row| row.metadata.id == id) {
            return Err(StoreError::Backend(format!(
                "project {id} is already open in this workspace"
            )));
        }
        if projects
            .iter()
            .any(|row| row.metadata.name == bundle.project.name)
        {
            return Err(StoreError::NameTaken(bundle.project.name.clone()));
        }
        projects.push(MemoryCanonicalProject {
            metadata: metadata.clone(),
            revisions: vec![revision.clone()],
            pipeline: PipelineStrategyState {
                project_id: id,
                revision: 1,
                strategy: PipelineStrategy::default(),
                updated_by: author_id,
                updated_at: tick.to_string(),
            },
        });
        Ok(LoadedProject {
            metadata,
            revision,
            migration_report: None,
        })
    }

    /// Drop a project from the session without the checks a user-initiated
    /// delete makes. For a host whose files are the source of truth: when the
    /// file is gone the project is gone, whatever history referred to it.
    pub fn forget_revisioned(&self, ws: WorkspaceScope, id: Uuid) {
        if let Some(projects) = self
            .canonical_projects
            .write()
            .expect("canonical projects lock")
            .get_mut(&ws)
        {
            projects.retain(|row| row.metadata.id != id);
        }
    }

    fn is_canonical(&self, ws: WorkspaceScope, id: Uuid) -> bool {
        self.canonical_projects
            .read()
            .expect("canonical projects lock")
            .get(&ws)
            .is_some_and(|projects| projects.iter().any(|row| row.metadata.id == id))
    }

    fn next_tick(&self) -> u64 {
        let mut t = self.tick.write().expect("tick lock");
        *t += 1;
        *t
    }

    fn checked_revision(
        project_id: Uuid,
        revision: u64,
        author_id: Uuid,
        bundle: StudioProjectBundle,
        restored_from_revision: Option<u64>,
        created_at: String,
    ) -> Result<ProjectRevision, StoreError> {
        let findings = validate_bundle(&bundle);
        if !findings.is_empty() {
            return Err(StoreError::InvalidDocument(
                findings
                    .into_iter()
                    .map(|finding| format!("{} at {}", finding.code, finding.path))
                    .collect::<Vec<_>>()
                    .join("; "),
            ));
        }
        let executable_checksum = executable_checksum(&bundle.project)
            .map_err(|error| StoreError::InvalidDocument(error.to_string()))?;
        let layout_checksum = layout_checksum(&bundle.layout)
            .map_err(|error| StoreError::InvalidDocument(error.to_string()))?;
        Ok(ProjectRevision {
            project_id,
            revision,
            author_id,
            bundle,
            executable_checksum,
            layout_checksum,
            restored_from_revision,
            created_at,
        })
    }
}

#[async_trait]
impl ProjectStore for MemoryStore {
    async fn list(
        &self,
        ws: WorkspaceScope,
        page: &PageRequest,
    ) -> Result<Page<ProjectSummary>, StoreError> {
        let all = self.projects.read().expect("projects lock");
        let rows: Vec<&(Uuid, u64, ProjectSchema)> =
            all.get(&ws).map(|v| v.iter().collect()).unwrap_or_default();
        Ok(memory_page(rows, page, |row| (row.1, row.0))?
            .map(|(id, tick, p)| ProjectSummary::of(*id, tick.to_string(), p)))
    }

    async fn load(&self, ws: WorkspaceScope, id: Uuid) -> Result<ProjectSchema, StoreError> {
        if self.is_canonical(ws, id) {
            return Err(StoreError::CanonicalApiRequired);
        }
        self.projects
            .read()
            .expect("projects lock")
            .get(&ws)
            .and_then(|v| v.iter().find(|(pid, _, _)| *pid == id))
            .map(|(_, _, p)| p.clone())
            .ok_or(StoreError::NotFound)
    }

    async fn create(
        &self,
        ws: WorkspaceScope,
        _by: Uuid,
        p: &ProjectSchema,
    ) -> Result<Uuid, StoreError> {
        if self
            .canonical_projects
            .read()
            .expect("canonical projects lock")
            .get(&ws)
            .is_some_and(|projects| projects.iter().any(|row| row.metadata.name == p.name))
        {
            return Err(StoreError::NameTaken(p.name.clone()));
        }
        let tick = self.next_tick();
        let mut all = self.projects.write().expect("projects lock");
        let bucket = all.entry(ws).or_default();
        if bucket.iter().any(|(_, _, e)| e.name == p.name) {
            return Err(StoreError::NameTaken(p.name.clone()));
        }
        let id = Uuid::now_v7();
        bucket.push((id, tick, p.clone()));
        Ok(id)
    }

    async fn save(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        p: &ProjectSchema,
    ) -> Result<(), StoreError> {
        if self.is_canonical(ws, id) {
            return Err(StoreError::CanonicalApiRequired);
        }
        if self
            .canonical_projects
            .read()
            .expect("canonical projects lock")
            .get(&ws)
            .is_some_and(|projects| projects.iter().any(|row| row.metadata.name == p.name))
        {
            return Err(StoreError::NameTaken(p.name.clone()));
        }
        let tick = self.next_tick();
        let mut all = self.projects.write().expect("projects lock");
        let bucket = all.get_mut(&ws).ok_or(StoreError::NotFound)?;
        // A rename must not collide with a sibling, matching the unique
        // constraint Postgres enforces.
        if bucket
            .iter()
            .any(|(pid, _, e)| *pid != id && e.name == p.name)
        {
            return Err(StoreError::NameTaken(p.name.clone()));
        }
        let row = bucket
            .iter_mut()
            .find(|(pid, _, _)| *pid == id)
            .ok_or(StoreError::NotFound)?;
        row.1 = tick;
        row.2 = p.clone();
        Ok(())
    }

    async fn delete(&self, ws: WorkspaceScope, id: Uuid) -> Result<(), StoreError> {
        let mut all = self.projects.write().expect("projects lock");
        let bucket = all.get_mut(&ws).ok_or(StoreError::NotFound)?;
        let before = bucket.len();
        bucket.retain(|(pid, _, _)| *pid != id);
        if bucket.len() == before {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }
}

#[async_trait]
impl RevisionedProjectStore for MemoryStore {
    async fn list_revisioned(
        &self,
        ws: WorkspaceScope,
        page: &PageRequest,
    ) -> Result<Page<CanonicalProjectSummary>, StoreError> {
        let all = self
            .canonical_projects
            .read()
            .expect("canonical projects lock");
        let rows = all
            .get(&ws)
            .map(|projects| {
                projects
                    .iter()
                    .map(|row| row.metadata.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        memory_page(rows, page, |row| {
            (row.updated_at.parse::<u64>().unwrap_or_default(), row.id)
        })
    }

    async fn load_revisioned(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
    ) -> Result<LoadedProject, StoreError> {
        let all = self
            .canonical_projects
            .read()
            .expect("canonical projects lock");
        let row = all
            .get(&ws)
            .and_then(|projects| projects.iter().find(|row| row.metadata.id == id))
            .ok_or(StoreError::NotFound)?;
        let revision = row
            .revisions
            .last()
            .cloned()
            .ok_or_else(|| StoreError::Backend("project has no revision".into()))?;
        Ok(LoadedProject {
            metadata: row.metadata.clone(),
            revision,
            migration_report: None,
        })
    }

    async fn create_revisioned(
        &self,
        ws: WorkspaceScope,
        author_id: Uuid,
        bundle: &StudioProjectBundle,
    ) -> Result<LoadedProject, StoreError> {
        if self
            .projects
            .read()
            .expect("projects lock")
            .get(&ws)
            .is_some_and(|projects| {
                projects
                    .iter()
                    .any(|(_, _, p)| p.name == bundle.project.name)
            })
        {
            return Err(StoreError::NameTaken(bundle.project.name.clone()));
        }
        let tick = self.next_tick();
        let id = Uuid::now_v7();
        let bundle = bundle.clone().with_project_id(id);
        let revision =
            Self::checked_revision(id, 1, author_id, bundle.clone(), None, tick.to_string())?;
        let metadata = CanonicalProjectSummary {
            id,
            name: bundle.project.name.clone(),
            description: bundle.project.description.clone(),
            current_revision: 1,
            current_pipeline_revision: Some(1),
            updated_at: tick.to_string(),
        };
        let mut all = self
            .canonical_projects
            .write()
            .expect("canonical projects lock");
        let projects = all.entry(ws).or_default();
        if projects
            .iter()
            .any(|row| row.metadata.name == bundle.project.name)
        {
            return Err(StoreError::NameTaken(bundle.project.name.clone()));
        }
        projects.push(MemoryCanonicalProject {
            metadata: metadata.clone(),
            revisions: vec![revision.clone()],
            pipeline: PipelineStrategyState {
                project_id: id,
                revision: 1,
                strategy: PipelineStrategy::default(),
                updated_by: author_id,
                updated_at: tick.to_string(),
            },
        });
        Ok(LoadedProject {
            metadata,
            revision,
            migration_report: None,
        })
    }

    async fn save_revisioned(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        request: SaveProjectRevision,
    ) -> Result<LoadedProject, StoreError> {
        if self
            .projects
            .read()
            .expect("projects lock")
            .get(&ws)
            .is_some_and(|projects| {
                projects
                    .iter()
                    .any(|(_, _, project)| project.name == request.bundle.project.name)
            })
        {
            return Err(StoreError::NameTaken(request.bundle.project.name.clone()));
        }
        let tick = self.next_tick();
        let mut all = self
            .canonical_projects
            .write()
            .expect("canonical projects lock");
        let projects = all.get_mut(&ws).ok_or(StoreError::NotFound)?;
        let row_index = projects
            .iter()
            .position(|row| row.metadata.id == id)
            .ok_or(StoreError::NotFound)?;
        let current = projects[row_index].metadata.current_revision;
        if request.expected_revision != current {
            return Err(StoreError::RevisionConflict {
                expected: request.expected_revision,
                current,
            });
        }
        if request.bundle.project.project_id != id {
            return Err(StoreError::InvalidDocument(
                "project identity cannot change during save".into(),
            ));
        }
        if projects.iter().enumerate().any(|(index, row)| {
            index != row_index && row.metadata.name == request.bundle.project.name
        }) {
            return Err(StoreError::NameTaken(request.bundle.project.name.clone()));
        }
        let revision = Self::checked_revision(
            id,
            current + 1,
            request.author_id,
            request.bundle,
            None,
            tick.to_string(),
        )?;
        let row = &mut projects[row_index];
        row.metadata.name = revision.bundle.project.name.clone();
        row.metadata.description = revision.bundle.project.description.clone();
        row.metadata.current_revision = revision.revision;
        row.metadata.updated_at = tick.to_string();
        row.revisions.push(revision.clone());
        Ok(LoadedProject {
            metadata: row.metadata.clone(),
            revision,
            migration_report: None,
        })
    }

    async fn revision_history(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        page: &PageRequest,
    ) -> Result<Page<ProjectRevisionSummary>, StoreError> {
        let all = self
            .canonical_projects
            .read()
            .expect("canonical projects lock");
        let revisions = all
            .get(&ws)
            .and_then(|projects| projects.iter().find(|row| row.metadata.id == id))
            .map(|row| {
                row.revisions
                    .iter()
                    .map(ProjectRevisionSummary::from)
                    .collect::<Vec<_>>()
            })
            .ok_or(StoreError::NotFound)?;
        memory_page(revisions, page, |revision| (revision.revision, Uuid::nil()))
    }

    async fn get_revision(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        revision: u64,
    ) -> Result<ProjectRevision, StoreError> {
        self.canonical_projects
            .read()
            .expect("canonical projects lock")
            .get(&ws)
            .and_then(|projects| projects.iter().find(|row| row.metadata.id == id))
            .and_then(|row| {
                row.revisions
                    .iter()
                    .find(|candidate| candidate.revision == revision)
                    .cloned()
            })
            .ok_or(StoreError::NotFound)
    }

    async fn restore_revisioned(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        request: RestoreProjectRevision,
    ) -> Result<LoadedProject, StoreError> {
        let tick = self.next_tick();
        let mut all = self
            .canonical_projects
            .write()
            .expect("canonical projects lock");
        let projects = all.get_mut(&ws).ok_or(StoreError::NotFound)?;
        let row_index = projects
            .iter()
            .position(|row| row.metadata.id == id)
            .ok_or(StoreError::NotFound)?;
        let current = projects[row_index].metadata.current_revision;
        if request.expected_revision != current {
            return Err(StoreError::RevisionConflict {
                expected: request.expected_revision,
                current,
            });
        }
        let target = projects[row_index]
            .revisions
            .iter()
            .find(|revision| revision.revision == request.target_revision)
            .map(|revision| revision.bundle.clone())
            .ok_or(StoreError::NotFound)?;
        if self
            .projects
            .read()
            .expect("projects lock")
            .get(&ws)
            .is_some_and(|legacy| {
                legacy
                    .iter()
                    .any(|(_, _, project)| project.name == target.project.name)
            })
        {
            return Err(StoreError::NameTaken(target.project.name.clone()));
        }
        if projects
            .iter()
            .enumerate()
            .any(|(index, row)| index != row_index && row.metadata.name == target.project.name)
        {
            return Err(StoreError::NameTaken(target.project.name.clone()));
        }
        let revision = Self::checked_revision(
            id,
            current + 1,
            request.author_id,
            target,
            Some(request.target_revision),
            tick.to_string(),
        )?;
        let row = &mut projects[row_index];
        row.metadata.name = revision.bundle.project.name.clone();
        row.metadata.description = revision.bundle.project.description.clone();
        row.metadata.current_revision = revision.revision;
        row.metadata.updated_at = tick.to_string();
        row.revisions.push(revision.clone());
        Ok(LoadedProject {
            metadata: row.metadata.clone(),
            revision,
            migration_report: None,
        })
    }

    async fn delete_revisioned(&self, ws: WorkspaceScope, id: Uuid) -> Result<(), StoreError> {
        let mut all = self
            .canonical_projects
            .write()
            .expect("canonical projects lock");
        let projects = all.get_mut(&ws).ok_or(StoreError::NotFound)?;
        let before = projects.len();
        projects.retain(|row| row.metadata.id != id);
        if before == projects.len() {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }

    async fn load_pipeline_strategy(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
    ) -> Result<PipelineStrategyState, StoreError> {
        self.canonical_projects
            .read()
            .expect("canonical projects lock")
            .get(&ws)
            .and_then(|projects| projects.iter().find(|row| row.metadata.id == id))
            .map(|row| row.pipeline.clone())
            .ok_or(StoreError::NotFound)
    }

    async fn save_pipeline_strategy(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        request: SavePipelineStrategy,
    ) -> Result<PipelineStrategyState, StoreError> {
        request
            .strategy
            .validate()
            .map_err(|error| StoreError::InvalidDocument(error.to_string()))?;
        let tick = self.next_tick();
        let mut all = self
            .canonical_projects
            .write()
            .expect("canonical projects lock");
        let row = all
            .get_mut(&ws)
            .and_then(|projects| projects.iter_mut().find(|row| row.metadata.id == id))
            .ok_or(StoreError::NotFound)?;
        if request.expected_revision != row.pipeline.revision {
            return Err(StoreError::RevisionConflict {
                expected: request.expected_revision,
                current: row.pipeline.revision,
            });
        }
        row.pipeline = PipelineStrategyState {
            project_id: id,
            revision: row.pipeline.revision + 1,
            strategy: request.strategy,
            updated_by: request.author_id,
            updated_at: tick.to_string(),
        };
        row.metadata.current_pipeline_revision = Some(row.pipeline.revision);
        row.metadata.updated_at = tick.to_string();
        Ok(row.pipeline.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use adk_studio_core::{
        AuthoringLlmAgent, AuthoringManualEntrypoint, AuthoringManualMode,
        CanonicalAuthoringProject, ProjectLayoutDocument, SchemaVersion, SnapshotTarget,
        StudioProjectDocument, resolve_execution_snapshot,
    };
    use std::collections::{BTreeMap, BTreeSet};

    fn ws(n: u128) -> WorkspaceScope {
        WorkspaceScope::new(Uuid::from_u128(n))
    }

    fn bundle(id: Uuid, name: &str) -> StudioProjectBundle {
        StudioProjectBundle {
            project: StudioProjectDocument::new(id, name),
            layout: ProjectLayoutDocument {
                schema_version: SchemaVersion::CURRENT,
                project_id: id,
                canvases: BTreeMap::new(),
                editor: Default::default(),
                extensions: BTreeMap::new(),
            },
        }
    }

    fn executable_bundle() -> (StudioProjectBundle, Uuid) {
        let project_id = Uuid::from_u128(501);
        let agent_id = Uuid::from_u128(502);
        let entrypoint_id = Uuid::from_u128(503);
        let mut bundle = CanonicalAuthoringProject::blank(project_id, "snapshot project");
        CanonicalAuthoringProject {
            schema_version: "1.0".into(),
            project_id,
            name: "snapshot project".into(),
            description: String::new(),
            agents: vec![
                AuthoringLlmAgent {
                    id: agent_id,
                    name: "Assistant".into(),
                    description: String::new(),
                    provider: "openai".into(),
                    model: "gpt-5-mini".into(),
                    instruction: "Help.".into(),
                    temperature: None,
                    max_output_tokens: Some(256),
                    x: 40.0,
                    y: 80.0,
                }
                .into(),
            ],
            entrypoints: vec![AuthoringManualEntrypoint {
                id: entrypoint_id,
                activation_id: Uuid::from_u128(504),
                key: "chat".into(),
                name: "Chat".into(),
                mode: AuthoringManualMode::Conversation,
                agent_id: Some(agent_id),
                workflow_id: None,
                team_id: None,
                starters: None,
            }],
            toolsets: vec![],
            tests: None,
            workflows: Vec::new(),
            teams: Vec::new(),
        }
        .apply_to(&mut bundle)
        .unwrap();
        (bundle, entrypoint_id)
    }

    #[tokio::test]
    async fn a_project_is_invisible_from_another_workspace() {
        let s = MemoryStore::new();
        let id = s
            .create(ws(1), Uuid::nil(), &ProjectSchema::new("mine"))
            .await
            .unwrap();
        assert!(s.load(ws(1), id).await.is_ok());
        // Not "forbidden" — from the other workspace it genuinely does not exist.
        assert!(matches!(s.load(ws(2), id).await, Err(StoreError::NotFound)));
        assert!(
            s.list(ws(2), &PageRequest::default())
                .await
                .unwrap()
                .items
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_duplicate_name_is_refused_before_anything_is_created() {
        let s = MemoryStore::new();
        s.create(ws(1), Uuid::nil(), &ProjectSchema::new("triage"))
            .await
            .unwrap();
        match s
            .create(ws(1), Uuid::nil(), &ProjectSchema::new("triage"))
            .await
        {
            Err(StoreError::NameTaken(n)) => assert_eq!(n, "triage"),
            other => panic!("expected NameTaken, got {other:?}"),
        }
        assert_eq!(
            s.list(ws(1), &PageRequest::default())
                .await
                .unwrap()
                .items
                .len(),
            1
        );
        // The same name in a different workspace is fine.
        assert!(
            s.create(ws(2), Uuid::nil(), &ProjectSchema::new("triage"))
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn listing_is_most_recently_updated_first() {
        let s = MemoryStore::new();
        let a = s
            .create(ws(1), Uuid::nil(), &ProjectSchema::new("a"))
            .await
            .unwrap();
        let b = s
            .create(ws(1), Uuid::nil(), &ProjectSchema::new("b"))
            .await
            .unwrap();
        assert_eq!(
            s.list(ws(1), &PageRequest::default())
                .await
                .unwrap()
                .items
                .iter()
                .map(|p| p.id)
                .collect::<Vec<_>>(),
            vec![b, a]
        );
        // Touching `a` moves it to the front.
        s.save(ws(1), a, &ProjectSchema::new("a")).await.unwrap();
        assert_eq!(
            s.list(ws(1), &PageRequest::default()).await.unwrap().items[0].id,
            a
        );
    }

    #[tokio::test]
    async fn a_rename_cannot_collide_with_a_sibling() {
        let s = MemoryStore::new();
        s.create(ws(1), Uuid::nil(), &ProjectSchema::new("taken"))
            .await
            .unwrap();
        let b = s
            .create(ws(1), Uuid::nil(), &ProjectSchema::new("free"))
            .await
            .unwrap();
        assert!(matches!(
            s.save(ws(1), b, &ProjectSchema::new("taken")).await,
            Err(StoreError::NameTaken(_))
        ));
        // Saving under its own name is not a collision with itself.
        assert!(s.save(ws(1), b, &ProjectSchema::new("free")).await.is_ok());
    }

    #[tokio::test]
    async fn a_summary_counts_real_nodes_and_orders_workflows() {
        let mut p = ProjectSchema::new("proj");
        p.workflows.insert(
            "zeta".into(),
            crate::schema::WorkflowSchema::with_entry("zeta"),
        );
        let s = ProjectSummary::of(Uuid::nil(), "1".into(), &p);
        assert_eq!(
            s.workflows
                .iter()
                .map(|w| w.key.as_str())
                .collect::<Vec<_>>(),
            vec!["main", "zeta"]
        );
        // START and END are terminals, not steps someone authored.
        assert!(
            s.workflows.iter().all(|w| w.nodes == 2),
            "{:?}",
            s.workflows
        );
    }

    #[tokio::test]
    async fn deleting_twice_reports_not_found() {
        let s = MemoryStore::new();
        let id = s
            .create(ws(1), Uuid::nil(), &ProjectSchema::new("x"))
            .await
            .unwrap();
        assert!(s.delete(ws(1), id).await.is_ok());
        assert!(matches!(
            s.delete(ws(1), id).await,
            Err(StoreError::NotFound)
        ));
    }

    #[tokio::test]
    async fn canonical_lifecycle_is_scoped_and_revisioned() {
        let s = MemoryStore::new();
        let author = Uuid::from_u128(90);
        let requested_id = Uuid::from_u128(91);
        let created = s
            .create_revisioned(ws(1), author, &bundle(requested_id, "canonical"))
            .await
            .unwrap();
        let project_id = created.metadata.id;
        assert_ne!(project_id, requested_id, "the store assigns identity");
        assert_eq!(created.revision.bundle.project.project_id, project_id);
        assert_eq!(created.revision.bundle.layout.project_id, project_id);
        assert_eq!(created.metadata.current_revision, 1);
        assert_eq!(created.revision.author_id, author);
        assert!(
            s.list_revisioned(ws(2), &PageRequest::default())
                .await
                .unwrap()
                .items
                .is_empty()
        );
        assert!(matches!(
            s.load_revisioned(ws(2), project_id).await,
            Err(StoreError::NotFound)
        ));

        let mut changed = created.revision.bundle.clone();
        changed.project.description = "revision two".into();
        let saved = s
            .save_revisioned(
                ws(1),
                project_id,
                SaveProjectRevision {
                    expected_revision: 1,
                    author_id: Uuid::from_u128(92),
                    bundle: changed,
                },
            )
            .await
            .unwrap();
        assert_eq!(saved.metadata.current_revision, 2);
        assert_eq!(saved.revision.bundle.project.description, "revision two");
        let history = s
            .revision_history(ws(1), project_id, &PageRequest::default())
            .await
            .unwrap();
        assert_eq!(
            history.items.iter().map(|r| r.revision).collect::<Vec<_>>(),
            vec![2, 1]
        );
        assert_eq!(
            s.get_revision(ws(1), project_id, 1)
                .await
                .unwrap()
                .bundle
                .project
                .description,
            ""
        );
        assert!(matches!(
            s.get_revision(ws(2), project_id, 1).await,
            Err(StoreError::NotFound)
        ));
    }

    #[tokio::test]
    async fn two_writers_cannot_overwrite_the_same_revision() {
        let s = MemoryStore::new();
        let created = s
            .create_revisioned(
                ws(1),
                Uuid::from_u128(100),
                &bundle(Uuid::from_u128(101), "writers"),
            )
            .await
            .unwrap();
        let project_id = created.metadata.id;
        let request = |description: &str| {
            let mut next = created.revision.bundle.clone();
            next.project.description = description.into();
            SaveProjectRevision {
                expected_revision: 1,
                author_id: Uuid::from_u128(102),
                bundle: next,
            }
        };
        assert!(
            s.save_revisioned(ws(1), project_id, request("first"))
                .await
                .is_ok()
        );
        assert!(matches!(
            s.save_revisioned(ws(1), project_id, request("second"))
                .await,
            Err(StoreError::RevisionConflict {
                expected: 1,
                current: 2
            })
        ));
        assert_eq!(
            s.load_revisioned(ws(1), project_id)
                .await
                .unwrap()
                .revision
                .bundle
                .project
                .description,
            "first"
        );
    }

    #[tokio::test]
    async fn restore_appends_and_never_rewrites_history() {
        let s = MemoryStore::new();
        let first = s
            .create_revisioned(
                ws(1),
                Uuid::from_u128(110),
                &bundle(Uuid::from_u128(111), "restore"),
            )
            .await
            .unwrap();
        let project_id = first.metadata.id;
        let mut second_bundle = first.revision.bundle.clone();
        second_bundle.project.description = "changed".into();
        s.save_revisioned(
            ws(1),
            project_id,
            SaveProjectRevision {
                expected_revision: 1,
                author_id: Uuid::from_u128(112),
                bundle: second_bundle,
            },
        )
        .await
        .unwrap();
        let restored = s
            .restore_revisioned(
                ws(1),
                project_id,
                RestoreProjectRevision {
                    expected_revision: 2,
                    target_revision: 1,
                    author_id: Uuid::from_u128(113),
                },
            )
            .await
            .unwrap();
        assert_eq!(restored.metadata.current_revision, 3);
        assert_eq!(restored.revision.restored_from_revision, Some(1));
        assert_eq!(restored.revision.bundle.project.description, "");
        let revisions = s
            .revision_history(ws(1), project_id, &PageRequest::default())
            .await
            .unwrap();
        assert_eq!(
            revisions
                .items
                .iter()
                .map(|r| r.revision)
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([1, 2, 3])
        );
    }

    #[tokio::test]
    async fn canonical_delete_is_workspace_scoped() {
        let s = MemoryStore::new();
        let project_id = s
            .create_revisioned(
                ws(1),
                Uuid::from_u128(120),
                &bundle(Uuid::from_u128(121), "delete"),
            )
            .await
            .unwrap()
            .metadata
            .id;
        assert!(matches!(
            s.delete_revisioned(ws(2), project_id).await,
            Err(StoreError::NotFound)
        ));
        assert!(s.load_revisioned(ws(1), project_id).await.is_ok());
        s.delete_revisioned(ws(1), project_id).await.unwrap();
        assert!(matches!(
            s.load_revisioned(ws(1), project_id).await,
            Err(StoreError::NotFound)
        ));
    }

    #[tokio::test]
    async fn pipeline_strategy_revision_does_not_create_a_project_revision() {
        let s = MemoryStore::new();
        let created = s
            .create_revisioned(
                ws(1),
                Uuid::from_u128(130),
                &bundle(Uuid::from_u128(131), "pipeline"),
            )
            .await
            .unwrap();
        let project_id = created.metadata.id;
        let executable = created.revision.executable_checksum.clone();
        let strategy = s
            .save_pipeline_strategy(
                ws(1),
                project_id,
                SavePipelineStrategy {
                    expected_revision: 1,
                    author_id: Uuid::from_u128(132),
                    strategy: crate::pipeline::PipelineStrategy::for_preset(
                        crate::pipeline::PipelinePreset::External,
                    ),
                },
            )
            .await
            .unwrap();
        assert_eq!(strategy.revision, 2);
        let loaded = s.load_revisioned(ws(1), project_id).await.unwrap();
        assert_eq!(loaded.metadata.current_revision, 1);
        assert_eq!(loaded.metadata.current_pipeline_revision, Some(2));
        assert_eq!(loaded.revision.executable_checksum, executable);
        assert_eq!(
            s.revision_history(ws(1), project_id, &PageRequest::default())
                .await
                .unwrap()
                .items
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn legacy_and_canonical_aliases_share_the_workspace_name_boundary() {
        let s = MemoryStore::new();
        s.create(ws(1), Uuid::nil(), &ProjectSchema::new("legacy name"))
            .await
            .unwrap();
        assert!(matches!(
            s.create_revisioned(
                ws(1),
                Uuid::nil(),
                &bundle(Uuid::from_u128(141), "legacy name")
            )
            .await,
            Err(StoreError::NameTaken(_))
        ));
        s.create_revisioned(
            ws(1),
            Uuid::nil(),
            &bundle(Uuid::from_u128(142), "canonical name"),
        )
        .await
        .unwrap();
        assert!(matches!(
            s.create(ws(1), Uuid::nil(), &ProjectSchema::new("canonical name"))
                .await,
            Err(StoreError::NameTaken(_))
        ));
    }

    #[tokio::test]
    async fn snapshots_are_reused_survive_project_deletion_and_remain_scoped() {
        let store = MemoryStore::new();
        let (bundle, entrypoint_id) = executable_bundle();
        let project_id = store
            .create_revisioned(ws(1), Uuid::from_u128(505), &bundle)
            .await
            .unwrap()
            .metadata
            .id;
        let options = SnapshotOptions {
            target: SnapshotTarget::Native,
            entrypoint_ids: BTreeSet::from([entrypoint_id]),
        };
        let content = resolve_execution_snapshot(&bundle.project, 1, options).unwrap();
        let request = CreateExecutionSnapshot {
            actor_id: Uuid::from_u128(505),
            retention: SnapshotRetention::Durable,
            expires_at: None,
            idempotency_key: Some("snapshot-once".into()),
        };
        let first = store
            .create_snapshot(ws(1), request.clone(), content.clone())
            .await
            .unwrap();
        let reused = store
            .create_snapshot(ws(1), request, content)
            .await
            .unwrap();
        assert_eq!(first.id, reused.id);
        let layout_only_revision = resolve_execution_snapshot(
            &bundle.project,
            2,
            SnapshotOptions {
                target: SnapshotTarget::Native,
                entrypoint_ids: BTreeSet::from([entrypoint_id]),
            },
        )
        .unwrap();
        let layout_reused = store
            .create_snapshot(
                ws(1),
                CreateExecutionSnapshot {
                    actor_id: Uuid::from_u128(505),
                    retention: SnapshotRetention::Durable,
                    expires_at: None,
                    idempotency_key: Some("layout-only".into()),
                },
                layout_only_revision,
            )
            .await
            .unwrap();
        assert_eq!(first.id, layout_reused.id);
        let mut changed = bundle.project.clone();
        let agent = changed.agents.get_mut(&Uuid::from_u128(502)).unwrap();
        if let adk_studio_core::AgentSpec::Llm(spec) = &mut agent.spec {
            spec.core.prompt.instruction =
                adk_studio_core::InstructionBinding::Static("Changed.".into());
        }
        let different = resolve_execution_snapshot(
            &changed,
            3,
            SnapshotOptions {
                target: SnapshotTarget::Native,
                entrypoint_ids: BTreeSet::from([entrypoint_id]),
            },
        )
        .unwrap();
        assert!(matches!(
            store
                .create_snapshot(
                    ws(1),
                    CreateExecutionSnapshot {
                        actor_id: Uuid::from_u128(505),
                        retention: SnapshotRetention::Durable,
                        expires_at: None,
                        idempotency_key: Some("layout-only".into()),
                    },
                    different,
                )
                .await,
            Err(StoreError::IdempotencyConflict)
        ));
        assert!(matches!(
            store.get_snapshot(ws(2), first.id).await,
            Err(StoreError::NotFound)
        ));
        store.delete_revisioned(ws(1), project_id).await.unwrap();
        let retained = store.get_snapshot(ws(1), first.id).await.unwrap();
        assert_eq!(
            retained.content.entrypoints[&entrypoint_id]
                .root
                .component_id,
            Uuid::from_u128(502)
        );
    }

    #[tokio::test]
    async fn evaluation_versions_runs_and_baselines_are_durable_and_scoped() {
        use crate::evaluation_evidence::{
            CompleteEvaluationRun, CreateEvaluationRun, EvaluationCaseEvidence, EvaluationRunMode,
            EvaluationRunStatus,
        };
        use sha2::{Digest, Sha256};

        let store = MemoryStore::new();
        let (mut bundle, entrypoint_id) = executable_bundle();
        let project_id = bundle.project.project_id;
        let suite_id = Uuid::from_u128(601);
        let case_id = Uuid::from_u128(602);
        let suite = adk_studio_core::EvaluationSuite {
            id: suite_id,
            name: "Smoke".into(),
            entrypoint_id,
            cases: vec![adk_studio_core::EvaluationCase {
                id: case_id,
                name: "greets".into(),
                input: serde_json::json!({"text": "hello"}),
                scripted: Some(adk_studio_core::ScriptedEvaluationTurn {
                    text: Some("hello".into()),
                    tool_calls: Vec::new(),
                }),
                expected: adk_studio_core::EvaluationExpectation {
                    contains_text: vec!["hello".into()],
                    ..Default::default()
                },
                metadata: BTreeMap::new(),
            }],
            tags: BTreeSet::new(),
        };
        bundle.project.evaluation_suites.push(suite.clone());
        store
            .create_revisioned(ws(1), Uuid::from_u128(603), &bundle)
            .await
            .unwrap();
        let content = resolve_execution_snapshot(
            &bundle.project,
            1,
            SnapshotOptions {
                target: SnapshotTarget::Native,
                entrypoint_ids: BTreeSet::from([entrypoint_id]),
            },
        )
        .unwrap();
        let snapshot = store
            .create_snapshot(
                ws(1),
                CreateExecutionSnapshot {
                    actor_id: Uuid::from_u128(603),
                    retention: SnapshotRetention::Ephemeral,
                    expires_at: Some("2030-01-01T00:00:00Z".into()),
                    idempotency_key: None,
                },
                content,
            )
            .await
            .unwrap();
        let checksum = Sha256Digest::new(hex::encode(Sha256::digest(
            adk_studio_core::normalized_json(&suite).unwrap(),
        )))
        .unwrap();
        let version = store
            .persist_suite_version(
                ws(1),
                project_id,
                1,
                &suite,
                checksum.clone(),
                Uuid::from_u128(603),
            )
            .await
            .unwrap();
        let reused = store
            .persist_suite_version(ws(1), project_id, 1, &suite, checksum, Uuid::from_u128(603))
            .await
            .unwrap();
        assert_eq!(version.id, reused.id);
        assert_eq!(version.version, 1);

        let run = store
            .create_evaluation_run(
                ws(1),
                CreateEvaluationRun {
                    workspace_id: ws(1).id(),
                    project_id,
                    project_revision: 1,
                    suite_version_id: version.id,
                    snapshot_id: snapshot.id,
                    binding_fingerprint: snapshot.snapshot_checksum.clone(),
                    mode: EvaluationRunMode::Scripted,
                    created_by: Uuid::from_u128(603),
                },
            )
            .await
            .unwrap();
        let completed = store
            .complete_evaluation_run(
                ws(1),
                run.id,
                CompleteEvaluationRun {
                    status: EvaluationRunStatus::Passed,
                    cases: vec![EvaluationCaseEvidence {
                        case_id,
                        passed: true,
                        runnable: true,
                        output_text: Some("hello".into()),
                        output_sha256: Sha256Digest::new(hex::encode(Sha256::digest("hello")))
                            .unwrap(),
                        called_tools: Vec::new(),
                        latency_ms: 1,
                        findings: Vec::new(),
                    }],
                    regressions: Vec::new(),
                },
            )
            .await
            .unwrap();
        assert_eq!(completed.status, EvaluationRunStatus::Passed);
        let baseline = store
            .set_evaluation_baseline(ws(1), project_id, suite_id, run.id, Uuid::from_u128(603))
            .await
            .unwrap();
        assert_eq!(baseline.run_id, run.id);
        assert_eq!(
            store
                .latest_evaluation_baseline(ws(1), project_id, suite_id)
                .await
                .unwrap()
                .unwrap()
                .run_id,
            run.id
        );
        assert!(
            store
                .list_evaluation_runs(ws(2), project_id, Some(suite_id))
                .await
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            store
                .set_evaluation_baseline(ws(2), project_id, suite_id, run.id, Uuid::from_u128(604))
                .await,
            Err(StoreError::NotFound)
        ));

        let legacy = crate::eval::Baseline {
            scores: BTreeMap::from([("legacy-case".into(), (1.0, 0.75))]),
        };
        store
            .append_legacy_evaluation_baseline(ws(1), project_id, &legacy, Uuid::from_u128(603))
            .await
            .unwrap();
        assert_eq!(
            store
                .legacy_evaluation_baseline(ws(1), project_id)
                .await
                .unwrap(),
            Some(legacy)
        );
        assert_eq!(
            store
                .legacy_evaluation_baseline(ws(2), project_id)
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn cleanup_removes_only_safe_expired_ephemeral_snapshots() {
        let store = MemoryStore::new();
        let (bundle, entrypoint_id) = executable_bundle();
        let content = resolve_execution_snapshot(
            &bundle.project,
            1,
            SnapshotOptions {
                target: SnapshotTarget::Native,
                entrypoint_ids: BTreeSet::from([entrypoint_id]),
            },
        )
        .unwrap();
        let expired = store
            .create_snapshot(
                ws(1),
                CreateExecutionSnapshot {
                    actor_id: Uuid::nil(),
                    retention: SnapshotRetention::Ephemeral,
                    expires_at: Some("2026-01-01T00:00:00Z".into()),
                    idempotency_key: None,
                },
                content,
            )
            .await
            .unwrap();
        assert_eq!(
            store
                .change_active_snapshot_sessions(ws(1), expired.id, 1)
                .await
                .unwrap(),
            1
        );
        assert!(
            store
                .cleanup_expired_snapshots(ws(1), "2026-01-02T00:00:00Z")
                .await
                .unwrap()
                .is_empty(),
            "an active session must pin its snapshot"
        );
        assert_eq!(
            store
                .change_active_snapshot_sessions(ws(1), expired.id, -1)
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            store
                .cleanup_expired_snapshots(ws(1), "2026-01-02T00:00:00Z")
                .await
                .unwrap(),
            vec![expired.id]
        );
        assert!(matches!(
            store.get_snapshot(ws(1), expired.id).await,
            Err(StoreError::NotFound)
        ));
    }

    #[tokio::test]
    async fn lists_page_newest_first_through_an_opaque_cursor() {
        let s = MemoryStore::new();
        let mut legacy = Vec::new();
        let mut canonical = Vec::new();
        for index in 0..5 {
            legacy.push(
                s.create(
                    ws(1),
                    Uuid::nil(),
                    &ProjectSchema::new(format!("legacy {index}")),
                )
                .await
                .unwrap(),
            );
            canonical.push(
                s.create_revisioned(
                    ws(1),
                    Uuid::nil(),
                    &bundle(Uuid::now_v7(), &format!("canonical {index}")),
                )
                .await
                .unwrap()
                .metadata
                .id,
            );
        }
        legacy.reverse();
        canonical.reverse();

        let mut page = PageRequest {
            cursor: None,
            limit: Some(2),
        };
        let mut seen = Vec::new();
        loop {
            let next = s.list_revisioned(ws(1), &page).await.unwrap();
            assert!(next.items.len() <= 2);
            seen.extend(next.items.iter().map(|project| project.id));
            if !next.has_more {
                assert_eq!(next.next_cursor, None);
                break;
            }
            page.cursor = next.next_cursor;
        }
        assert_eq!(seen, canonical);

        let first = s
            .list(
                ws(1),
                &PageRequest {
                    cursor: None,
                    limit: Some(3),
                },
            )
            .await
            .unwrap();
        assert!(first.has_more);
        let rest = s
            .list(
                ws(1),
                &PageRequest {
                    cursor: first.next_cursor.clone(),
                    limit: Some(100),
                },
            )
            .await
            .unwrap();
        assert!(!rest.has_more);
        assert_eq!(
            first
                .items
                .iter()
                .chain(&rest.items)
                .map(|project| project.id)
                .collect::<Vec<_>>(),
            legacy
        );

        for cursor in [
            "garbage",
            "1.not-a-uuid",
            "x.00000000-0000-0000-0000-000000000000",
        ] {
            assert!(matches!(
                s.list_revisioned(
                    ws(1),
                    &PageRequest {
                        cursor: Some(cursor.into()),
                        limit: None,
                    },
                )
                .await,
                Err(StoreError::InvalidCursor)
            ));
        }
        assert_eq!(
            PageRequest {
                cursor: None,
                limit: Some(10_000)
            }
            .limit(),
            MAX_PAGE_SIZE
        );
        assert_eq!(PageRequest::default().limit(), DEFAULT_PAGE_SIZE);
    }

    #[tokio::test]
    async fn revision_history_pages_metadata_newest_first() {
        let s = MemoryStore::new();
        let created = s
            .create_revisioned(ws(1), Uuid::nil(), &bundle(Uuid::now_v7(), "history"))
            .await
            .unwrap();
        let id = created.metadata.id;
        let mut current = created.revision.bundle;
        for revision in 1..4 {
            current.project.description = format!("after {revision}");
            s.save_revisioned(
                ws(1),
                id,
                SaveProjectRevision {
                    expected_revision: revision,
                    author_id: Uuid::nil(),
                    bundle: current.clone(),
                },
            )
            .await
            .unwrap();
        }
        let first = s
            .revision_history(
                ws(1),
                id,
                &PageRequest {
                    cursor: None,
                    limit: Some(3),
                },
            )
            .await
            .unwrap();
        assert_eq!(
            first.items.iter().map(|r| r.revision).collect::<Vec<_>>(),
            vec![4, 3, 2]
        );
        let rest = s
            .revision_history(
                ws(1),
                id,
                &PageRequest {
                    cursor: first.next_cursor,
                    limit: Some(3),
                },
            )
            .await
            .unwrap();
        assert_eq!(
            rest.items.iter().map(|r| r.revision).collect::<Vec<_>>(),
            vec![1]
        );
        assert!(!rest.has_more);
    }

    #[tokio::test]
    async fn the_legacy_alias_cannot_read_or_overwrite_a_revisioned_project() {
        let s = MemoryStore::new();
        let id = s
            .create_revisioned(ws(1), Uuid::nil(), &bundle(Uuid::now_v7(), "revisioned"))
            .await
            .unwrap()
            .metadata
            .id;
        assert!(matches!(
            s.save(ws(1), id, &ProjectSchema::new("revisioned")).await,
            Err(StoreError::CanonicalApiRequired)
        ));
        assert!(matches!(
            s.load(ws(1), id).await,
            Err(StoreError::CanonicalApiRequired)
        ));
        assert_eq!(
            s.load_revisioned(ws(1), id)
                .await
                .unwrap()
                .metadata
                .current_revision,
            1
        );
    }
}
