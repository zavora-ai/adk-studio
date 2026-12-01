//! The API the UI talks to.
//!
//! The UI does not reimplement checks, metering or scoring: there is one
//! implementation, in Rust, and this exposes it. Duplicating those rules in
//! TypeScript would guarantee the two drift, and the whole design rests on the
//! checks being the same everywhere.
//!
//! Mounted under `/studio-next/api`, mirroring how `/studio/api` is served.

// Axum's concrete `Response` is intentionally used as the shared handler error
// so every route can return the same structured API body. Boxing it would make
// the handlers incompatible with Axum's extractor/response ergonomics.
#![allow(clippy::result_large_err)]

use crate::{
    aml, check, codegen, eval, metering, migrate, publish,
    schema::ProjectSchema,
    start::{self, Opens, Start, WorkflowRef},
    store::{
        ActorId, ComponentPackageStore, CreateExecutionSnapshot, EvaluationEvidenceStore,
        ExecutionSnapshotStore, Page, PageRequest, ProjectStore, RestoreProjectRevision,
        RevisionedProjectStore, SavePipelineStrategy, SaveProjectRevision, SnapshotRetention,
        StoreError, WorkspaceScope,
    },
    template,
};
use axum::{
    Json, Router,
    extract::{FromRequestParts, Query, State},
    http::{HeaderMap, StatusCode, request::Parts},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};
use uuid::Uuid;

pub const MOUNT_PREFIX: &str = "/studio-next/api";
pub const CANONICAL_MOUNT_PREFIX: &str = "/api/v1/studio";

/// Studio's state is its storage. There is deliberately no "currently open
/// project": one slot for a whole process meant two people in one deployment
/// overwrote each other, so the project arrives with the request instead.
pub struct Studio {
    pub store: Arc<dyn ProjectStore>,
    pub revisioned_store: Arc<dyn RevisionedProjectStore>,
    pub snapshot_store: Arc<dyn ExecutionSnapshotStore>,
    pub evaluation_store: Arc<dyn EvaluationEvidenceStore>,
    pub component_package_store: Arc<dyn ComponentPackageStore>,
    pub runs: Arc<crate::local_run::LocalRunManager>,
    pub builds: Arc<dyn crate::pipeline::PipelineBuildStore>,
    pub build_worker: Arc<dyn crate::pipeline::BuildWorkerLauncher>,
    /// Whether this host may compile native targets in the API process.
    pub runtime_builds_enabled: bool,
    pub previews: Arc<crate::preview::PreviewSessionManager>,
    pub releases: Arc<dyn crate::release::ReleaseDeploymentStore>,
}

impl Studio {
    pub fn new<S>(store: Arc<S>) -> Self
    where
        S: ProjectStore
            + RevisionedProjectStore
            + ExecutionSnapshotStore
            + EvaluationEvidenceStore
            + ComponentPackageStore
            + 'static,
    {
        // Builds this server makes from here on may be reused for an unchanged snapshot.
        builds_since();
        let runs = Arc::new(crate::local_run::LocalRunManager::default());
        let builds: Arc<dyn crate::pipeline::PipelineBuildStore> =
            Arc::new(crate::pipeline::PipelineBuildManager::default());
        Self {
            store: store.clone(),
            snapshot_store: store.clone(),
            evaluation_store: store.clone(),
            component_package_store: store.clone(),
            revisioned_store: store,
            runs: runs.clone(),
            builds: builds.clone(),
            build_worker: Arc::new(crate::pipeline::IsolatedBuildWorkerLauncher),
            runtime_builds_enabled: true,
            previews: Arc::new(crate::preview::PreviewSessionManager::new(
                runs,
                Arc::new(crate::preview::MemoryPreviewSessionStore::default()),
                builds,
            )),
            releases: Arc::new(crate::release::MemoryReleaseDeploymentStore::default()),
        }
    }

    /// Start every agent through `runs`: a Run, a Preview, and the health gate
    /// that starts a deployment. A host with a run manager of its own sets it
    /// here, so the console, the runs list and a deployment's invocations all
    /// reach the agents in one place.
    pub fn use_runs(&mut self, runs: Arc<crate::local_run::LocalRunManager>) {
        self.previews = Arc::new(crate::preview::PreviewSessionManager::new(
            runs.clone(),
            Arc::new(crate::preview::MemoryPreviewSessionStore::default()),
            self.builds.clone(),
        ));
        self.runs = runs;
    }
}

pub type Shared = Arc<Studio>;

/// The caller's workspace, taken from the request extensions the platform's
/// scope middleware inserts.
///
/// A request that never passed authentication has no scope, and is refused here
/// as well as in the middleware: this decides which tenant's projects are
/// readable, so an absent answer must not fall back to a shared one.
pub struct Scope(pub WorkspaceScope);

impl<S: Send + Sync> FromRequestParts<S> for Scope {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<WorkspaceScope>()
            .copied()
            .map(Scope)
            .ok_or_else(|| ApiError(StatusCode::UNAUTHORIZED, "no workspace in scope".into()))
    }
}

/// Authenticated revision author attached by the hosting surface.
pub struct Actor(pub ActorId);

impl<S: Send + Sync> FromRequestParts<S> for Actor {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<ActorId>()
            .copied()
            .map(Actor)
            .ok_or_else(|| ApiError(StatusCode::UNAUTHORIZED, "no author in scope".into()))
    }
}

/// Which project the request concerns. Every analysis endpoint takes it, so none
/// of them depend on server-held state.
#[derive(Deserialize)]
pub struct ProjectRef {
    project: Uuid,
}

/// An error the UI can render without guessing.
pub struct ApiError(StatusCode, String);

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        match e {
            // Across workspaces a project is genuinely absent, not forbidden:
            // saying "forbidden" would confirm it exists.
            StoreError::NotFound => ApiError(StatusCode::NOT_FOUND, e.to_string()),
            StoreError::NameTaken(_) => ApiError(StatusCode::CONFLICT, e.to_string()),
            StoreError::RevisionConflict { .. } => ApiError(StatusCode::CONFLICT, e.to_string()),
            StoreError::IdempotencyConflict => ApiError(StatusCode::CONFLICT, e.to_string()),
            StoreError::PackageVersionTaken { .. } => ApiError(StatusCode::CONFLICT, e.to_string()),
            StoreError::InvalidDocument(_) | StoreError::LegacyMigrationBlocked { .. } => {
                ApiError(StatusCode::UNPROCESSABLE_ENTITY, e.to_string())
            }
            StoreError::InvalidCursor => ApiError(StatusCode::BAD_REQUEST, e.to_string()),
            StoreError::CanonicalApiRequired | StoreError::HasImmutableHistory => {
                ApiError(StatusCode::CONFLICT, e.to_string())
            }
            StoreError::Backend(_) => ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        }
    }
}

struct CanonicalApiError(StoreError);

impl From<StoreError> for CanonicalApiError {
    fn from(error: StoreError) -> Self {
        Self(error)
    }
}

impl IntoResponse for CanonicalApiError {
    fn into_response(self) -> Response {
        let message = self.0.to_string();
        let (status, body) = match self.0 {
            StoreError::NotFound => (
                StatusCode::NOT_FOUND,
                serde_json::json!({"error": "no project with that id in this workspace"}),
            ),
            StoreError::NameTaken(name) => (
                StatusCode::CONFLICT,
                serde_json::json!({"error": format!("this workspace already has a project called `{name}`")}),
            ),
            StoreError::RevisionConflict { expected, current } => (
                StatusCode::CONFLICT,
                serde_json::json!({
                    "error": "project revision conflict",
                    "expected_revision": expected,
                    "current_revision": current,
                }),
            ),
            StoreError::IdempotencyConflict => (
                StatusCode::CONFLICT,
                serde_json::json!({"error": "idempotency key was already used for different snapshot content"}),
            ),
            StoreError::PackageVersionTaken {
                package_id,
                version,
            } => (
                StatusCode::CONFLICT,
                serde_json::json!({
                    "error": "component_package_version_exists",
                    "package_id": package_id,
                    "version": version,
                }),
            ),
            StoreError::InvalidDocument(message) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                serde_json::json!({"error": format!("canonical document is invalid: {message}")}),
            ),
            StoreError::InvalidCursor => (
                StatusCode::BAD_REQUEST,
                serde_json::json!({"error": "invalid pagination cursor"}),
            ),
            StoreError::LegacyMigrationBlocked { codes } => (
                StatusCode::UNPROCESSABLE_ENTITY,
                serde_json::json!({
                    "error": message,
                    "code": "legacy_migration_blocked",
                    "blockers": codes,
                }),
            ),
            StoreError::CanonicalApiRequired => (
                StatusCode::CONFLICT,
                serde_json::json!({"error": message, "code": "canonical_api_required"}),
            ),
            StoreError::HasImmutableHistory => (
                StatusCode::CONFLICT,
                serde_json::json!({"error": message, "code": "project_has_immutable_history"}),
            ),
            StoreError::Backend(message) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                serde_json::json!({"error": message}),
            ),
        };
        (status, Json(body)).into_response()
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

async fn current(s: &Shared, ws: WorkspaceScope, id: Uuid) -> Result<ProjectSchema, ApiError> {
    Ok(s.store.load(ws, id).await?)
}

pub fn routes(state: Shared) -> Router {
    Router::new()
        .route("/projects", get(list_projects))
        .route(
            "/project",
            get(get_project).put(put_project).delete(delete_project),
        )
        .route("/project/new", post(new_project))
        .route("/project/import", post(import_project))
        .route("/project/import/preview", post(import_preview))
        .route("/check", get(run_check))
        .route("/estimate", get(run_estimate))
        .route("/cases/run", post(run_cases))
        .route("/cases/baseline", post(set_baseline))
        .route("/generate", get(run_generate))
        .route("/document", get(document))
        .route("/publish/preflight", get(publish_preflight))
        .route("/publish", post(do_publish))
        .route("/templates", get(templates))
        .route("/target-capabilities", get(target_capabilities))
        .route("/templates/{id}/open", post(open_template))
        .with_state(state)
}

/// Canonical revision API. The legacy `/studio-next/api` surface remains a
/// temporary compatibility alias until the canonical UI cutover.
pub fn canonical_routes(state: Shared) -> Router {
    Router::new()
        .route("/projects/new", post(create_authoring_project))
        .route(
            "/projects",
            get(list_canonical_projects).post(create_canonical_project),
        )
        .route(
            "/projects/{id}",
            get(load_canonical_project)
                .put(save_canonical_project)
                .delete(delete_canonical_project),
        )
        .route(
            "/projects/{id}/authoring",
            get(load_authoring_project).put(save_authoring_project),
        )
        .route("/projects/{id}/authoring-document", get(authoring_document))
        .route("/projects/{id}/revisions", get(canonical_revision_history))
        .route(
            "/projects/{id}/revisions/{revision}",
            get(get_canonical_revision),
        )
        .route(
            "/projects/{id}/snapshots",
            get(list_execution_snapshots).post(create_execution_snapshot),
        )
        .route("/snapshots/{id}", get(get_execution_snapshot))
        .route(
            "/snapshots/{id}/builds",
            get(list_pipeline_builds).post(create_pipeline_build),
        )
        .route("/builds/{id}", get(get_pipeline_build))
        .route(
            "/snapshots/{id}/external-build-export",
            post(export_external_build),
        )
        .route("/external-builds", post(register_external_build))
        .route(
            "/projects/{id}/releases",
            get(list_releases).post(publish_release),
        )
        .route("/releases/{id}", get(get_release))
        .route("/releases/{id}/builds", get(list_release_builds))
        .route("/deployments/validate", post(validate_deployment))
        .route(
            "/deployments",
            get(list_deployments).post(create_deployment),
        )
        .route("/deployments/{id}", get(get_deployment))
        .route("/deployments/{id}/promote", post(promote_deployment))
        .route("/deployments/{id}/rollback", post(rollback_deployment))
        .route(
            "/external-deployments/export",
            post(export_external_deployment),
        )
        .route(
            "/external-deployments/receipts",
            post(register_external_deployment_receipt),
        )
        .route(
            "/deployments/{deployment_id}/activations/{activation_id}/invoke",
            post(invoke_deployment_activation),
        )
        .route("/preview-sessions", post(start_preview_session))
        .route(
            "/projects/{id}/preview-candidates",
            get(list_preview_candidates),
        )
        .route("/preview-sessions/{id}", get(get_preview_session))
        .route("/preview-sessions/{id}/turns", post(send_preview_turn))
        .route("/preview-sessions/{id}/events", get(stream_preview_events))
        .route("/preview-sessions/{id}/state", get(get_preview_state))
        .route(
            "/preview-sessions/{id}/cancel",
            post(cancel_preview_session),
        )
        .route("/preview-sessions/{id}/stop", post(stop_preview_session))
        .route(
            "/preview-sessions/{id}/interrupt-response",
            post(respond_preview_interrupt),
        )
        .route(
            "/preview-sessions/{id}/resume",
            post(resume_preview_session),
        )
        .route("/preview-session-cleanup", post(cleanup_preview_sessions))
        .route("/projects/{id}/runs", post(start_local_run))
        .route(
            "/projects/{id}/eval-runs",
            get(list_evaluation_runs).post(start_evaluation_run),
        )
        .route(
            "/projects/{project_id}/evaluation-suites/{suite_id}/baseline",
            post(set_evaluation_baseline),
        )
        .route("/target-capabilities", get(target_capabilities))
        .route("/library", get(library_listing))
        .route(
            "/projects/{id}/library/{template}",
            post(add_library_template),
        )
        .route("/templates", get(canonical_templates))
        .route("/templates/{id}/clone", post(clone_canonical_template))
        .route(
            "/projects/{id}/component-packages",
            post(publish_canonical_component_package),
        )
        .route(
            "/projects/{project_id}/component-packages/{package_id}/install",
            post(install_canonical_component_package),
        )
        .route(
            "/projects/{project_id}/component-packages/{package_id}/upgrade",
            post(upgrade_canonical_component_package),
        )
        .route(
            "/component-packages",
            get(list_canonical_component_packages),
        )
        .route(
            "/component-packages/{id}",
            get(get_canonical_component_package),
        )
        .route(
            "/component-package-registry",
            get(list_canonical_component_package_registry),
        )
        .route(
            "/component-packages/{id}/access",
            axum::routing::patch(set_canonical_component_package_access),
        )
        .route(
            "/runs",
            get(list_local_runs).delete(clear_finished_local_runs),
        )
        .route("/runs/{id}", get(get_local_run))
        .route("/runs/{id}/steer", post(steer_local_run))
        .route(
            "/runs/{id}/tool-decisions",
            get(list_held_tool_calls).post(decide_held_tool_call),
        )
        .route("/runs/{id}/input", post(send_local_run_input))
        .route("/runs/{id}/forms", post(send_local_run_form))
        .route("/runs/{id}/cancel", post(cancel_local_run))
        .route("/runs/{id}/stop", post(stop_local_run))
        .route("/runs/{id}/events", get(stream_local_run_events))
        .route("/runs/{id}/inputs", get(list_local_run_inputs))
        .route("/runs/{id}/state", get(get_local_run_state))
        .route(
            "/runs/{id}/interrupt-response",
            post(respond_local_run_interrupt),
        )
        .route("/runs/{id}/resume", post(resume_local_run))
        .route(
            "/snapshots/{snapshot_id}/entrypoints/{entrypoint_id}",
            get(get_entrypoint_manifest),
        )
        .route("/snapshot-cleanup", post(cleanup_execution_snapshots))
        .route("/projects/{id}/restore", post(restore_canonical_project))
        .route(
            "/projects/{id}/pipeline-strategy",
            get(load_pipeline_strategy).put(save_pipeline_strategy),
        )
        .with_state(state)
}

#[derive(Debug, Deserialize)]
struct PublishCanonicalComponentPackageRequest {
    revision: u64,
    package_id: Uuid,
    version: semver::Version,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    exports: Vec<adk_studio_core::ComponentExport>,
    #[serde(default)]
    tool_exports: Vec<adk_studio_core::ComponentToolExport>,
    #[serde(default)]
    service_exports: Vec<adk_studio_core::ComponentServiceExport>,
}

async fn publish_canonical_component_package(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    axum::extract::Path(project_id): axum::extract::Path<Uuid>,
    Json(request): Json<PublishCanonicalComponentPackageRequest>,
) -> Result<(StatusCode, Json<adk_studio_core::ComponentPackage>), CanonicalApiError> {
    let revision = s
        .revisioned_store
        .get_revision(ws, project_id, request.revision)
        .await?;
    let dependencies = s
        .component_package_store
        .list_resolved_component_packages(ws)
        .await?;
    let package = adk_studio_core::publish_component_package_with_packages(
        &revision.bundle.project,
        revision.revision,
        adk_studio_core::PublishComponentPackage {
            package_id: request.package_id,
            release_id: Uuid::now_v7(),
            version: request.version,
            name: request.name,
            description: request.description,
            exports: request.exports,
            tool_exports: request.tool_exports,
            service_exports: request.service_exports,
            publisher: actor.id().to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
            signature: None,
        },
        &dependencies,
    )
    .map_err(|error| StoreError::InvalidDocument(error.to_string()))?;
    let package = s
        .component_package_store
        .publish_component_package(ws, package)
        .await?;
    Ok((StatusCode::CREATED, Json(package)))
}

#[derive(Debug, Deserialize)]
struct InstallCanonicalComponentPackageRequest {
    expected_revision: u64,
    version: semver::Version,
    export_id: Uuid,
    target: adk_studio_core::ComponentInstallTarget,
}

#[derive(Debug, Serialize)]
struct InstallCanonicalComponentPackageResponse {
    project: crate::store::LoadedProject,
    receipt: adk_studio_core::ComponentInstallReceipt,
}

async fn install_canonical_component_package(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    axum::extract::Path((project_id, package_id)): axum::extract::Path<(Uuid, Uuid)>,
    Json(request): Json<InstallCanonicalComponentPackageRequest>,
) -> Result<Json<InstallCanonicalComponentPackageResponse>, CanonicalApiError> {
    let mut loaded = s.revisioned_store.load_revisioned(ws, project_id).await?;
    if loaded.metadata.current_revision != request.expected_revision {
        return Err(CanonicalApiError(StoreError::RevisionConflict {
            expected: request.expected_revision,
            current: loaded.metadata.current_revision,
        }));
    }
    let package = selectable_component_package(&s, ws, package_id, &request.version).await?;
    let receipt = adk_studio_core::install_component_export(
        &mut loaded.revision.bundle.project,
        &package,
        request.export_id,
        request.target,
    )
    .map_err(|error| StoreError::InvalidDocument(error.to_string()))?;
    let project = s
        .revisioned_store
        .save_revisioned(
            ws,
            project_id,
            SaveProjectRevision {
                expected_revision: request.expected_revision,
                author_id: actor.id(),
                bundle: loaded.revision.bundle,
            },
        )
        .await?;
    Ok(Json(InstallCanonicalComponentPackageResponse {
        project,
        receipt,
    }))
}

#[derive(Debug, Deserialize)]
struct UpgradeCanonicalComponentPackageRequest {
    expected_revision: u64,
    from_version: semver::Version,
    to_version: semver::Version,
}

#[derive(Debug, Serialize)]
struct UpgradeCanonicalComponentPackageResponse {
    project: crate::store::LoadedProject,
    updated_references: usize,
}

async fn upgrade_canonical_component_package(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    axum::extract::Path((project_id, package_id)): axum::extract::Path<(Uuid, Uuid)>,
    Json(request): Json<UpgradeCanonicalComponentPackageRequest>,
) -> Result<Json<UpgradeCanonicalComponentPackageResponse>, CanonicalApiError> {
    let mut loaded = s.revisioned_store.load_revisioned(ws, project_id).await?;
    if loaded.metadata.current_revision != request.expected_revision {
        return Err(CanonicalApiError(StoreError::RevisionConflict {
            expected: request.expected_revision,
            current: loaded.metadata.current_revision,
        }));
    }
    let destination = selectable_component_package(&s, ws, package_id, &request.to_version).await?;
    let updated_references = adk_studio_core::upgrade_component_package_references(
        &mut loaded.revision.bundle.project,
        package_id,
        &request.from_version,
        &destination,
    )
    .map_err(|error| StoreError::InvalidDocument(error.to_string()))?;
    let project = s
        .revisioned_store
        .save_revisioned(
            ws,
            project_id,
            SaveProjectRevision {
                expected_revision: request.expected_revision,
                author_id: actor.id(),
                bundle: loaded.revision.bundle,
            },
        )
        .await?;
    Ok(Json(UpgradeCanonicalComponentPackageResponse {
        project,
        updated_references,
    }))
}

async fn selectable_component_package(
    state: &Shared,
    workspace: WorkspaceScope,
    package_id: Uuid,
    version: &semver::Version,
) -> Result<adk_studio_core::ComponentPackage, CanonicalApiError> {
    let resolved = state
        .component_package_store
        .list_resolved_component_packages(workspace)
        .await?
        .into_iter()
        .find(|entry| entry.package.package_id == package_id && &entry.package.version == version)
        .ok_or(StoreError::NotFound)?;
    match resolved.access {
        adk_studio_core::ComponentPackageAccess::Allowed => Ok(resolved.package),
        adk_studio_core::ComponentPackageAccess::Yanked => Err(CanonicalApiError(
            StoreError::InvalidDocument("component package release is yanked".into()),
        )),
        adk_studio_core::ComponentPackageAccess::Denied(reason) => Err(CanonicalApiError(
            StoreError::InvalidDocument(format!("component package access denied: {reason}")),
        )),
        adk_studio_core::ComponentPackageAccess::Revoked(reason) => Err(CanonicalApiError(
            StoreError::InvalidDocument(format!("component package release revoked: {reason}")),
        )),
    }
}

async fn list_canonical_component_packages(
    State(s): State<Shared>,
    Scope(ws): Scope,
) -> Result<Json<Vec<adk_studio_core::ComponentPackage>>, CanonicalApiError> {
    Ok(Json(
        s.component_package_store
            .list_resolved_component_packages(ws)
            .await?
            .into_iter()
            .filter_map(|entry| {
                matches!(
                    entry.access,
                    adk_studio_core::ComponentPackageAccess::Allowed
                )
                .then_some(entry.package)
            })
            .collect(),
    ))
}

async fn list_canonical_component_package_registry(
    State(s): State<Shared>,
    Scope(ws): Scope,
) -> Result<Json<Vec<adk_studio_core::ResolvedComponentPackage>>, CanonicalApiError> {
    Ok(Json(
        s.component_package_store
            .list_resolved_component_packages(ws)
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
struct ComponentPackageVersionQuery {
    version: semver::Version,
}

async fn get_canonical_component_package(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(package_id): axum::extract::Path<Uuid>,
    Query(query): Query<ComponentPackageVersionQuery>,
) -> Result<Json<adk_studio_core::ComponentPackage>, CanonicalApiError> {
    Ok(Json(
        s.component_package_store
            .get_component_package(ws, package_id, &query.version)
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
struct SetComponentPackageAccessRequest {
    access: adk_studio_core::ComponentPackageAccess,
}

async fn set_canonical_component_package_access(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path(package_id): axum::extract::Path<Uuid>,
    Query(query): Query<ComponentPackageVersionQuery>,
    Json(request): Json<SetComponentPackageAccessRequest>,
) -> Result<Json<adk_studio_core::ResolvedComponentPackage>, CanonicalApiError> {
    Ok(Json(
        s.component_package_store
            .set_component_package_access(ws, package_id, &query.version, request.access)
            .await?,
    ))
}

async fn target_capabilities(
    Scope(_workspace): Scope,
) -> Json<crate::target_capabilities::TargetCapabilityReport> {
    Json(crate::target_capabilities::native_target_capability_report())
}

async fn canonical_templates(
    Scope(_workspace): Scope,
) -> Result<Json<Vec<adk_studio_core::ProjectTemplatePackage>>, CanonicalApiError> {
    Ok(Json(
        crate::canonical_templates::builtin_packages()
            .map_err(|error| StoreError::Backend(error.to_string()))?,
    ))
}

#[derive(Debug, Deserialize)]
struct CloneCanonicalTemplateRequest {
    version: semver::Version,
    name: String,
}

async fn clone_canonical_template(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    axum::extract::Path(template_id): axum::extract::Path<Uuid>,
    Json(request): Json<CloneCanonicalTemplateRequest>,
) -> Result<(StatusCode, Json<LoadedAuthoringProject>), Response> {
    let name = request.name.trim();
    if name.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "template_clone_name_required"})),
        )
            .into_response());
    }
    let package = crate::canonical_templates::builtin_packages()
        .map_err(|error| CanonicalApiError(StoreError::Backend(error.to_string())).into_response())?
        .into_iter()
        .find(|package| package.id == template_id)
        .ok_or_else(|| CanonicalApiError(StoreError::NotFound).into_response())?;
    if package.version != request.version {
        return Err((
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "error": "template_version_mismatch",
                "requested_version": request.version,
                "available_version": package.version,
            })),
        )
            .into_response());
    }
    let project_id = Uuid::now_v7();
    let bundle = package.instantiate(project_id, name).map_err(|error| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({"error": error.to_string()})),
        )
            .into_response()
    })?;
    let created = s
        .revisioned_store
        .create_revisioned(ws, actor.id(), &bundle)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    let response =
        loaded_authoring(created).map_err(|error| AuthoringApiError(error).into_response())?;
    Ok((StatusCode::CREATED, Json(response)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AuthoringProjectTemplate {
    Blank,
    Llm,
    Agent,
    Workflow,
    Describe,
    BlankTeam,
    TeamFrom,
    /// A template from the agent library, named by `library`.
    Library,
}

#[derive(Debug, Deserialize)]
struct CreateAuthoringProject {
    name: String,
    template: AuthoringProjectTemplate,
    #[serde(default)]
    brief: Option<String>,
    /// With `template: library`, the library template's id.
    #[serde(default)]
    library: Option<String>,
    #[serde(default)]
    source_project_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize)]
struct LoadedAuthoringProject {
    metadata: crate::store::CanonicalProjectSummary,
    authoring: adk_studio_core::CanonicalAuthoringProject,
}

struct AuthoringApiError(adk_studio_core::AuthoringProjectionError);

impl From<adk_studio_core::AuthoringProjectionError> for AuthoringApiError {
    fn from(error: adk_studio_core::AuthoringProjectionError) -> Self {
        Self(error)
    }
}

impl IntoResponse for AuthoringApiError {
    fn into_response(self) -> Response {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({
                "error": self.0.message,
                "code": self.0.code,
            })),
        )
            .into_response()
    }
}

async fn create_authoring_project(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    Json(request): Json<CreateAuthoringProject>,
) -> Result<(StatusCode, Json<LoadedAuthoringProject>), Response> {
    let name = request.name.trim();
    if name.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "a project needs a name"})),
        )
            .into_response());
    }
    let project_id = Uuid::now_v7();
    let bundle = match request.template {
        AuthoringProjectTemplate::Blank => {
            adk_studio_core::CanonicalAuthoringProject::blank(project_id, name)
        }
        AuthoringProjectTemplate::Llm | AuthoringProjectTemplate::Agent => {
            crate::canonical_templates::starter_bundle(
                project_id,
                name,
                crate::canonical_templates::StarterKind::Agent,
                None,
            )
            .map_err(|error| {
                CanonicalApiError(StoreError::InvalidDocument(error.to_string())).into_response()
            })?
        }
        AuthoringProjectTemplate::Workflow => crate::canonical_templates::starter_bundle(
            project_id,
            name,
            crate::canonical_templates::StarterKind::Workflow,
            None,
        )
        .map_err(|error| {
            CanonicalApiError(StoreError::InvalidDocument(error.to_string())).into_response()
        })?,
        AuthoringProjectTemplate::Describe => {
            let brief = request.brief.as_deref().unwrap_or_default().trim();
            if brief.is_empty() {
                return Err((
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({"error": "describe the outcome you want this workflow to produce"})),
                )
                    .into_response());
            }
            crate::canonical_templates::starter_bundle(
                project_id,
                name,
                crate::canonical_templates::StarterKind::Describe,
                Some(brief),
            )
            .map_err(|error| {
                CanonicalApiError(StoreError::InvalidDocument(error.to_string())).into_response()
            })?
        }
        AuthoringProjectTemplate::BlankTeam => crate::canonical_templates::starter_bundle(
            project_id,
            name,
            crate::canonical_templates::StarterKind::BlankTeam,
            None,
        )
        .map_err(|error| {
            CanonicalApiError(StoreError::InvalidDocument(error.to_string())).into_response()
        })?,
        AuthoringProjectTemplate::Library => {
            let id = request.library.as_deref().unwrap_or_default().trim();
            let template = library_template(id)?;
            crate::library::build(template, project_id, name).map_err(|error| {
                CanonicalApiError(StoreError::InvalidDocument(error.to_string())).into_response()
            })?
        }
        AuthoringProjectTemplate::TeamFrom => {
            if request.source_project_ids.is_empty() {
                return Err((
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({"error": "choose at least one saved project"})),
                )
                    .into_response());
            }
            let mut sources = Vec::new();
            let mut seen = std::collections::BTreeSet::new();
            for source_id in request.source_project_ids {
                if !seen.insert(source_id) {
                    continue;
                }
                let loaded = s
                    .revisioned_store
                    .load_revisioned(ws, source_id)
                    .await
                    .map_err(|error| CanonicalApiError(error).into_response())?;
                sources.push(
                    adk_studio_core::CanonicalAuthoringProject::from_bundle(
                        &loaded.revision.bundle,
                    )
                    .map_err(|error| AuthoringApiError(error).into_response())?,
                );
            }
            crate::canonical_templates::team_from_projects(project_id, name, &sources).map_err(
                |error| {
                    CanonicalApiError(StoreError::InvalidDocument(error.to_string()))
                        .into_response()
                },
            )?
        }
    };
    let loaded = s
        .revisioned_store
        .create_revisioned(ws, actor.id(), &bundle)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    let response =
        loaded_authoring(loaded).map_err(|error| AuthoringApiError(error).into_response())?;
    Ok((StatusCode::CREATED, Json(response)))
}

/// A library template by id, or the response that says there is none.
fn library_template(id: &str) -> Result<&'static crate::library::LibraryTemplate, Response> {
    let library = crate::library::templates().map_err(|error| {
        CanonicalApiError(StoreError::Backend(error.to_string())).into_response()
    })?;
    library.iter().find(|template| template.id == id).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({
                "error": "library_template_not_found",
                "message": format!("there is no library template `{id}`"),
            })),
        )
            .into_response()
    })
}

/// One template as the gallery shows it: everything in the file, plus its
/// category's name, its shape and the tools it uses.
#[derive(Debug, Serialize)]
struct LibraryEntry {
    #[serde(flatten)]
    template: &'static crate::library::LibraryTemplate,
    category_name: &'static str,
    shape: &'static str,
    tools: std::collections::BTreeSet<crate::library::Tool>,
}

#[derive(Debug, Serialize)]
struct LibraryCategory {
    key: &'static str,
    name: &'static str,
    count: usize,
}

#[derive(Debug, Serialize)]
struct LibraryListing {
    categories: Vec<LibraryCategory>,
    templates: Vec<LibraryEntry>,
}

/// The agent library: every template, in gallery order, with its categories.
async fn library_listing() -> Result<Json<LibraryListing>, Response> {
    let templates = crate::library::templates().map_err(|error| {
        CanonicalApiError(StoreError::Backend(error.to_string())).into_response()
    })?;
    let categories = crate::library::CATEGORIES
        .iter()
        .map(|(key, name)| LibraryCategory {
            key,
            name,
            count: templates.iter().filter(|template| template.category == *key).count(),
        })
        .filter(|category| category.count > 0)
        .collect();
    Ok(Json(LibraryListing {
        categories,
        templates: templates
            .iter()
            .map(|template| LibraryEntry {
                template,
                category_name: template.category_name(),
                shape: template.shape(),
                tools: template.tools(),
            })
            .collect(),
    }))
}

#[derive(Debug, Deserialize)]
struct AddLibraryTemplate {
    expected_revision: u64,
}

#[derive(Debug, Serialize)]
struct AddedLibraryTemplate {
    #[serde(flatten)]
    project: LoadedAuthoringProject,
    added: crate::library::Added,
}

/// Add a library template's agents to a project, with an entrypoint of their
/// own and their tests, as one new revision.
async fn add_library_template(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    axum::extract::Path((id, template_id)): axum::extract::Path<(Uuid, String)>,
    Json(request): Json<AddLibraryTemplate>,
) -> Result<Json<AddedLibraryTemplate>, Response> {
    let template = library_template(&template_id)?;
    let mut loaded = s
        .revisioned_store
        .load_revisioned(ws, id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    if loaded.metadata.current_revision != request.expected_revision {
        return Err(CanonicalApiError(StoreError::RevisionConflict {
            expected: request.expected_revision,
            current: loaded.metadata.current_revision,
        })
        .into_response());
    }
    let mut authoring = adk_studio_core::CanonicalAuthoringProject::from_bundle(&loaded.revision.bundle)
        .map_err(|error| AuthoringApiError(error).into_response())?;
    let added = crate::library::add_to(template, &mut authoring);
    authoring
        .apply_to(&mut loaded.revision.bundle)
        .map_err(|error| AuthoringApiError(error).into_response())?;
    let saved = s
        .revisioned_store
        .save_revisioned(
            ws,
            id,
            SaveProjectRevision {
                expected_revision: request.expected_revision,
                author_id: actor.id(),
                bundle: loaded.revision.bundle,
            },
        )
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    let project = loaded_authoring(saved).map_err(|error| AuthoringApiError(error).into_response())?;
    Ok(Json(AddedLibraryTemplate { project, added }))
}

fn loaded_authoring(
    loaded: crate::store::LoadedProject,
) -> Result<LoadedAuthoringProject, adk_studio_core::AuthoringProjectionError> {
    let authoring =
        adk_studio_core::CanonicalAuthoringProject::from_bundle(&loaded.revision.bundle)?;
    Ok(LoadedAuthoringProject {
        metadata: loaded.metadata,
        authoring,
    })
}

/// Open a project in the authoring editor.
///
/// A legacy project (revision 0) that the editor cannot save canonically —
/// migration blockers, or canonical surface the editor does not cover — is
/// reported as `legacy_migration_blocked`, so the client keeps editing it
/// through the legacy alias instead of opening something it cannot save.
async fn load_authoring_project(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<Json<LoadedAuthoringProject>, Response> {
    let loaded = s
        .revisioned_store
        .load_revisioned(ws, id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    let legacy_blockers = loaded.migration_report.as_ref().map(|report| {
        report
            .blockers
            .iter()
            .map(|blocker| blocker.code.clone())
            .collect::<Vec<_>>()
    });
    if let Some(codes) = legacy_blockers.as_ref().filter(|codes| !codes.is_empty()) {
        return Err(CanonicalApiError(StoreError::LegacyMigrationBlocked {
            codes: codes.clone(),
        })
        .into_response());
    }
    match loaded_authoring(loaded) {
        Ok(authoring) => Ok(Json(authoring)),
        Err(error) if legacy_blockers.is_some() => {
            Err(CanonicalApiError(StoreError::LegacyMigrationBlocked {
                codes: vec![error.code],
            })
            .into_response())
        }
        Err(error) => Err(AuthoringApiError(error).into_response()),
    }
}

#[derive(Debug, Deserialize)]
struct SaveAuthoringProject {
    expected_revision: u64,
    authoring: adk_studio_core::CanonicalAuthoringProject,
}

async fn save_authoring_project(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    Json(request): Json<SaveAuthoringProject>,
) -> Result<Json<LoadedAuthoringProject>, Response> {
    let mut loaded = s
        .revisioned_store
        .load_revisioned(ws, id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    if loaded.metadata.current_revision != request.expected_revision {
        return Err(CanonicalApiError(StoreError::RevisionConflict {
            expected: request.expected_revision,
            current: loaded.metadata.current_revision,
        })
        .into_response());
    }
    request
        .authoring
        .apply_to(&mut loaded.revision.bundle)
        .map_err(|error| AuthoringApiError(error).into_response())?;
    let saved = s
        .revisioned_store
        .save_revisioned(
            ws,
            id,
            SaveProjectRevision {
                expected_revision: request.expected_revision,
                author_id: actor.id(),
                bundle: loaded.revision.bundle,
            },
        )
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    Ok(Json(loaded_authoring(saved).map_err(|error| {
        AuthoringApiError(error).into_response()
    })?))
}

async fn authoring_document(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<String, Response> {
    let loaded = s
        .revisioned_store
        .load_revisioned(ws, id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    // One renderer for the canvas, the CLI and the MCP tool.
    Ok(crate::describe::render(&loaded))
}

/// One page of the workspace's projects, most recently updated first. Follow
/// `next_cursor` (as `?cursor=`) while `has_more` is true.
async fn list_canonical_projects(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Query(page): Query<PageRequest>,
) -> Result<Json<Page<crate::store::CanonicalProjectSummary>>, CanonicalApiError> {
    Ok(Json(s.revisioned_store.list_revisioned(ws, &page).await?))
}

async fn create_canonical_project(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    Json(bundle): Json<adk_studio_core::StudioProjectBundle>,
) -> Result<(StatusCode, Json<crate::store::LoadedProject>), CanonicalApiError> {
    let created = s
        .revisioned_store
        .create_revisioned(ws, actor.id(), &bundle)
        .await?;
    Ok((StatusCode::CREATED, Json(created)))
}

async fn load_canonical_project(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<Json<crate::store::LoadedProject>, CanonicalApiError> {
    Ok(Json(s.revisioned_store.load_revisioned(ws, id).await?))
}

#[derive(Deserialize)]
struct SaveCanonicalProject {
    expected_revision: u64,
    bundle: adk_studio_core::StudioProjectBundle,
}

async fn save_canonical_project(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    Json(request): Json<SaveCanonicalProject>,
) -> Result<Json<crate::store::LoadedProject>, CanonicalApiError> {
    Ok(Json(
        s.revisioned_store
            .save_revisioned(
                ws,
                id,
                SaveProjectRevision {
                    expected_revision: request.expected_revision,
                    author_id: actor.id(),
                    bundle: request.bundle,
                },
            )
            .await?,
    ))
}

/// One page of revision metadata, newest first. Documents are fetched one
/// revision at a time from `/projects/{id}/revisions/{revision}`.
async fn canonical_revision_history(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    Query(page): Query<PageRequest>,
) -> Result<Json<Page<crate::store::ProjectRevisionSummary>>, CanonicalApiError> {
    Ok(Json(
        s.revisioned_store.revision_history(ws, id, &page).await?,
    ))
}

async fn get_canonical_revision(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path((id, revision)): axum::extract::Path<(Uuid, u64)>,
) -> Result<Json<crate::store::ProjectRevision>, CanonicalApiError> {
    Ok(Json(
        s.revisioned_store.get_revision(ws, id, revision).await?,
    ))
}

#[derive(Deserialize)]
struct RestoreCanonicalProject {
    expected_revision: u64,
    target_revision: u64,
}

async fn restore_canonical_project(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    Json(request): Json<RestoreCanonicalProject>,
) -> Result<Json<crate::store::LoadedProject>, CanonicalApiError> {
    Ok(Json(
        s.revisioned_store
            .restore_revisioned(
                ws,
                id,
                RestoreProjectRevision {
                    expected_revision: request.expected_revision,
                    target_revision: request.target_revision,
                    author_id: actor.id(),
                },
            )
            .await?,
    ))
}

async fn delete_canonical_project(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<StatusCode, CanonicalApiError> {
    s.revisioned_store.delete_revisioned(ws, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn load_pipeline_strategy(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<Json<crate::store::PipelineStrategyState>, CanonicalApiError> {
    Ok(Json(
        s.revisioned_store.load_pipeline_strategy(ws, id).await?,
    ))
}

#[derive(Deserialize)]
struct SavePipelineStrategyRequest {
    expected_revision: u64,
    strategy: crate::pipeline::PipelineStrategy,
}

async fn save_pipeline_strategy(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    Json(request): Json<SavePipelineStrategyRequest>,
) -> Result<Json<crate::store::PipelineStrategyState>, CanonicalApiError> {
    Ok(Json(
        s.revisioned_store
            .save_pipeline_strategy(
                ws,
                id,
                SavePipelineStrategy {
                    expected_revision: request.expected_revision,
                    author_id: actor.id(),
                    strategy: request.strategy,
                },
            )
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
struct CreateExecutionSnapshotRequest {
    revision: u64,
    target: adk_studio_core::SnapshotTarget,
    entrypoint_ids: std::collections::BTreeSet<Uuid>,
    retention: SnapshotRetention,
    expires_at: Option<String>,
}

async fn create_execution_snapshot(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    axum::extract::Path(project_id): axum::extract::Path<Uuid>,
    headers: HeaderMap,
    Json(request): Json<CreateExecutionSnapshotRequest>,
) -> Result<(StatusCode, Json<crate::store::StoredExecutionSnapshot>), CanonicalApiError> {
    let revision = s
        .revisioned_store
        .get_revision(ws, project_id, request.revision)
        .await?;
    let options = adk_studio_core::SnapshotOptions {
        target: request.target,
        entrypoint_ids: request.entrypoint_ids,
    };
    let packages = s
        .component_package_store
        .list_resolved_component_packages(ws)
        .await?;
    let content = adk_studio_core::resolve_execution_snapshot_with_packages(
        &revision.bundle.project,
        revision.revision,
        options,
        &packages,
    )
    .map_err(|error| StoreError::InvalidDocument(error.to_string()))?;
    let idempotency_key = headers
        .get("idempotency-key")
        .map(|value| {
            value.to_str().map(str::to_owned).map_err(|_| {
                StoreError::InvalidDocument("idempotency-key must be valid ASCII".into())
            })
        })
        .transpose()?;
    if idempotency_key.as_ref().is_some_and(|key| key.len() > 128) {
        return Err(CanonicalApiError(StoreError::InvalidDocument(
            "idempotency-key must not exceed 128 bytes".into(),
        )));
    }
    if request.retention == SnapshotRetention::Durable && request.expires_at.is_some() {
        return Err(CanonicalApiError(StoreError::InvalidDocument(
            "durable snapshots cannot have an expiry".into(),
        )));
    }
    if let Some(expires_at) = &request.expires_at {
        chrono::DateTime::parse_from_rfc3339(expires_at).map_err(|_| {
            CanonicalApiError(StoreError::InvalidDocument(
                "expires_at must be an RFC 3339 timestamp".into(),
            ))
        })?;
    }
    let stored = s
        .snapshot_store
        .create_snapshot(
            ws,
            CreateExecutionSnapshot {
                actor_id: actor.id(),
                retention: request.retention,
                expires_at: request.expires_at,
                idempotency_key,
            },
            content,
        )
        .await?;
    Ok((StatusCode::CREATED, Json(stored)))
}

async fn list_execution_snapshots(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(project_id): axum::extract::Path<Uuid>,
) -> Result<Json<Vec<crate::store::ExecutionSnapshotSummary>>, CanonicalApiError> {
    // Hide whether a project exists in another workspace before listing its snapshots.
    s.revisioned_store.load_revisioned(ws, project_id).await?;
    Ok(Json(
        s.snapshot_store
            .list_snapshots(ws, project_id)
            .await?
            .iter()
            .map(crate::store::ExecutionSnapshotSummary::from)
            .collect(),
    ))
}

async fn get_execution_snapshot(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(snapshot_id): axum::extract::Path<Uuid>,
) -> Result<Json<crate::store::StoredExecutionSnapshot>, CanonicalApiError> {
    Ok(Json(s.snapshot_store.get_snapshot(ws, snapshot_id).await?))
}

#[derive(Debug, Deserialize)]
struct CreatePipelineBuildRequest {
    entrypoint_id: Uuid,
    #[serde(default)]
    overrides: crate::pipeline::PipelineOperationOverrides,
}

fn pipeline_error_response(error: impl ToString) -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(serde_json::json!({"error": error.to_string()})),
    )
        .into_response()
}

fn resolved_emitter(
    target: adk_studio_core::SnapshotTarget,
    configured: crate::pipeline::EmitterKind,
) -> Result<crate::pipeline::EmitterKind, crate::pipeline::PipelineError> {
    use crate::pipeline::EmitterKind;
    match (target, configured) {
        (adk_studio_core::SnapshotTarget::Native, EmitterKind::Automatic) => {
            Ok(EmitterKind::NativeRust)
        }
        (adk_studio_core::SnapshotTarget::Managed, EmitterKind::Automatic) => {
            Ok(EmitterKind::ManagedDefinition)
        }
        (adk_studio_core::SnapshotTarget::Native, EmitterKind::NativeRust)
        | (adk_studio_core::SnapshotTarget::Managed, EmitterKind::ManagedDefinition) => {
            Ok(configured)
        }
        _ => Err(crate::pipeline::PipelineError::InvalidStrategy(
            "pipeline emitter is incompatible with the immutable snapshot target".into(),
        )),
    }
}

async fn create_pipeline_build(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    axum::extract::Path(snapshot_id): axum::extract::Path<Uuid>,
    Json(request): Json<CreatePipelineBuildRequest>,
) -> Result<Response, Response> {
    use crate::pipeline::{
        BuildExecutor, BuildWorkerRequest, PipelineBuildRecord, PipelineBuildStatus,
    };
    let snapshot = s
        .snapshot_store
        .get_snapshot(ws, snapshot_id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    if !snapshot
        .content
        .entrypoints
        .contains_key(&request.entrypoint_id)
    {
        return Err(pipeline_error_response("entrypoint is not in the snapshot"));
    }
    let strategy = s
        .revisioned_store
        .load_pipeline_strategy(ws, snapshot.project_id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?
        .strategy;
    // Authentication and the host's route-level Studio entitlement authorize
    // an explicit override. The resolved choices are recorded on this attempt.
    let mut effective =
        crate::pipeline::resolve_operation_pipeline(&strategy, &request.overrides, true)
            .map_err(pipeline_error_response)?;
    effective.emitter =
        resolved_emitter(snapshot.target, effective.emitter).map_err(pipeline_error_response)?;
    if effective.build_executor == BuildExecutor::Local && !s.runtime_builds_enabled {
        effective.build_executor = BuildExecutor::Enterprise;
    }
    // Run on an unchanged project asks for the same build again. When this
    // server already built and verified it, start from that build instead of
    // compiling and checking an identical target a second time.
    if let Some(existing) =
        reusable_build(&s, ws, snapshot_id, request.entrypoint_id, &effective).await
    {
        return Ok((StatusCode::OK, Json(existing)).into_response());
    }
    let now = chrono::Utc::now().to_rfc3339();
    let id = Uuid::now_v7();
    let worker_request = BuildWorkerRequest {
        operation_id: id,
        workspace_id: ws.id(),
        snapshot_artifact_id: snapshot.artifact_id,
        snapshot_checksum: snapshot.snapshot_checksum.clone(),
        entrypoint_id: request.entrypoint_id,
        emitter: effective.emitter,
        output_prefix: format!("studio-builds/{id}"),
    };
    let mut record = PipelineBuildRecord {
        id,
        workspace_id: ws.id(),
        snapshot_id,
        snapshot_checksum: snapshot.snapshot_checksum.clone(),
        entrypoint_id: request.entrypoint_id,
        effective_pipeline: effective.clone(),
        status: PipelineBuildStatus::Queued,
        worker_request: Some(worker_request),
        evidence: None,
        output_artifact_id: None,
        external_verification: None,
        created_by: actor.id(),
        created_at: now.clone(),
        finished_at: None,
    };
    s.builds
        .record(record.clone())
        .await
        .map_err(pipeline_error_response)?;
    if effective.build_executor == BuildExecutor::External
        || (effective.build_executor == BuildExecutor::Enterprise
            && !s.build_worker.supports_enterprise())
    {
        return Ok((StatusCode::ACCEPTED, Json(record)).into_response());
    }

    record.status = PipelineBuildStatus::Building;
    s.builds
        .replace(record.clone())
        .await
        .map_err(pipeline_error_response)?;
    let launch = match s
        .build_worker
        .launch(
            record
                .worker_request
                .as_ref()
                .expect("new build always records its worker request"),
            &snapshot,
        )
        .await
    {
        Ok(worker) => worker,
        Err(error) => {
            record.status = PipelineBuildStatus::Failed;
            record.finished_at = Some(chrono::Utc::now().to_rfc3339());
            s.builds
                .replace(record.clone())
                .await
                .map_err(pipeline_error_response)?;
            if let Some(request) = &record.worker_request {
                let _ = s.build_worker.cleanup(request).await;
            }
            return Err(pipeline_error_response(error));
        }
    };
    let crate::pipeline::BuildWorkerLaunch::Completed(worker) = launch else {
        return Ok((StatusCode::ACCEPTED, Json(record)).into_response());
    };
    complete_pipeline_build(&s, record, *worker).await
}

/// When this server process started. A build recorded before it may come from
/// another Studio version, whose emitter wrote different code for the same
/// snapshot, so only builds since then are reused.
fn builds_since() -> chrono::DateTime<chrono::Utc> {
    static SINCE: std::sync::OnceLock<chrono::DateTime<chrono::Utc>> = std::sync::OnceLock::new();
    *SINCE.get_or_init(chrono::Utc::now)
}

/// A build of this snapshot and entrypoint that this server built locally
/// with the same pipeline choices, that succeeded and passed every check:
/// the newest one, if any.
async fn reusable_build(
    s: &Shared,
    ws: WorkspaceScope,
    snapshot_id: Uuid,
    entrypoint_id: Uuid,
    effective: &crate::pipeline::EffectivePipeline,
) -> Option<crate::pipeline::PipelineBuildRecord> {
    use crate::pipeline::{BuildExecutor, PipelineBuildStatus};
    if effective.build_executor != BuildExecutor::Local {
        return None;
    }
    let since = builds_since();
    let builds = s.builds.list(ws.id(), snapshot_id).await.ok()?;
    builds
        .into_iter()
        .filter(|build| {
            build.entrypoint_id == entrypoint_id
                && build.status == PipelineBuildStatus::Succeeded
                && &build.effective_pipeline == effective
                && build.output_artifact_id.is_some()
                && build.external_verification.is_none()
                && build
                    .evidence
                    .as_ref()
                    .is_some_and(|evidence| evidence.tests_passed && evidence.protocol_smoke.passed())
                && chrono::DateTime::parse_from_rfc3339(&build.created_at)
                    .is_ok_and(|created| created >= since)
        })
        .max_by(|a, b| a.created_at.cmp(&b.created_at))
}

async fn complete_pipeline_build(
    s: &Shared,
    mut record: crate::pipeline::PipelineBuildRecord,
    worker: crate::pipeline::BuildWorkerResult,
) -> Result<Response, Response> {
    if worker.operation_id != record.id
        || worker.evidence.provenance.snapshot_checksum != record.snapshot_checksum
    {
        return Err(pipeline_error_response(
            "pipeline_evidence_invalid: worker result does not match this build and snapshot",
        ));
    }
    // The worker returned files and evidence; only their agreement is worth
    // persisting.
    crate::pipeline::verified_output_files(&worker.evidence, &worker.output_files_base64)
        .map_err(pipeline_error_response)?;
    let artifact_id = s
        .builds
        .persist_output_artifact(
            record.workspace_id,
            record.id,
            &worker.evidence.output.checksum_sha256,
            &worker.output_files_base64,
        )
        .await
        .map_err(pipeline_error_response)?;
    let finished_at = chrono::Utc::now().to_rfc3339();
    record.status = crate::pipeline::PipelineBuildStatus::Succeeded;
    record.evidence = Some(worker.evidence);
    record.output_artifact_id = Some(artifact_id);
    record.finished_at = Some(finished_at);
    s.builds
        .replace(record.clone())
        .await
        .map_err(pipeline_error_response)?;
    if let Some(request) = &record.worker_request {
        let _ = s.build_worker.cleanup(request).await;
    }
    Ok((StatusCode::CREATED, Json(record)).into_response())
}

async fn reconcile_pipeline_build(
    s: &Shared,
    mut record: crate::pipeline::PipelineBuildRecord,
) -> Result<crate::pipeline::PipelineBuildRecord, crate::pipeline::PipelineError> {
    use crate::pipeline::PipelineBuildStatus;
    if !matches!(
        record.status,
        PipelineBuildStatus::Queued | PipelineBuildStatus::Building
    ) {
        return Ok(record);
    }
    let Some(request) = record.worker_request.clone() else {
        return Ok(record);
    };
    match s.build_worker.poll(&request).await {
        Ok(Some(worker)) => {
            let mismatch = if worker.operation_id != record.id
                || worker.evidence.provenance.snapshot_checksum != record.snapshot_checksum
            {
                Some(crate::pipeline::PipelineError::Evidence(
                    "worker result does not match this build and snapshot".into(),
                ))
            } else {
                crate::pipeline::verified_output_files(
                    &worker.evidence,
                    &worker.output_files_base64,
                )
                .err()
            };
            if let Some(error) = mismatch {
                record.status = PipelineBuildStatus::Failed;
                record.finished_at = Some(chrono::Utc::now().to_rfc3339());
                s.builds.replace(record.clone()).await?;
                let _ = s.build_worker.cleanup(&request).await;
                return Err(error);
            }
            let artifact_id = s
                .builds
                .persist_output_artifact(
                    record.workspace_id,
                    record.id,
                    &worker.evidence.output.checksum_sha256,
                    &worker.output_files_base64,
                )
                .await?;
            record.status = PipelineBuildStatus::Succeeded;
            record.evidence = Some(worker.evidence);
            record.output_artifact_id = Some(artifact_id);
            record.finished_at = Some(chrono::Utc::now().to_rfc3339());
            s.builds.replace(record.clone()).await?;
            s.build_worker.cleanup(&request).await?;
            Ok(record)
        }
        Ok(None) => {
            let timed_out =
                chrono::DateTime::parse_from_rfc3339(&record.created_at).is_ok_and(|created| {
                    chrono::Utc::now().signed_duration_since(created.with_timezone(&chrono::Utc))
                        > chrono::Duration::minutes(15)
                });
            if !timed_out {
                return Ok(record);
            }
            record.status = PipelineBuildStatus::Failed;
            record.finished_at = Some(chrono::Utc::now().to_rfc3339());
            s.builds.replace(record.clone()).await?;
            let _ = s.build_worker.cleanup(&request).await;
            Err(crate::pipeline::PipelineError::Evidence(
                "Enterprise build timed out before producing verified evidence; choose Build to retry"
                    .into(),
            ))
        }
        Err(error) => {
            record.status = PipelineBuildStatus::Failed;
            record.finished_at = Some(chrono::Utc::now().to_rfc3339());
            s.builds.replace(record.clone()).await?;
            let _ = s.build_worker.cleanup(&request).await;
            Err(error)
        }
    }
}

async fn list_pipeline_builds(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(snapshot_id): axum::extract::Path<Uuid>,
) -> Result<Json<Vec<crate::pipeline::PipelineBuildRecord>>, CanonicalApiError> {
    s.snapshot_store.get_snapshot(ws, snapshot_id).await?;
    let records = s
        .builds
        .list(ws.id(), snapshot_id)
        .await
        .map_err(|error| StoreError::Backend(error.to_string()))?;
    let mut reconciled = Vec::with_capacity(records.len());
    for record in records {
        reconciled.push(
            reconcile_pipeline_build(&s, record)
                .await
                .map_err(|error| StoreError::Backend(error.to_string()))?,
        );
    }
    Ok(Json(reconciled))
}

async fn get_pipeline_build(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<Json<crate::pipeline::PipelineBuildRecord>, Response> {
    let record = s
        .builds
        .get(ws.id(), id)
        .await
        .map_err(|_| CanonicalApiError(StoreError::NotFound).into_response())?;
    reconcile_pipeline_build(&s, record)
        .await
        .map(Json)
        .map_err(pipeline_error_response)
}

#[derive(Debug, Deserialize)]
struct ExternalBuildExportRequest {
    entrypoint_id: Uuid,
    signing_key_id: String,
    public_key_base64: String,
}

/// Version tag of an external build challenge nonce that binds the challenge
/// to one entrypoint of one project revision.
const EXTERNAL_BUILD_NONCE_VERSION: &str = "adk-external-build-v1";

/// What an external build challenge was issued for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ExternalBuildBinding {
    project_id: Uuid,
    project_revision: u64,
    entrypoint_id: Uuid,
}

impl ExternalBuildBinding {
    /// A fresh nonce carrying the binding. The nonce is part of the bytes CI
    /// signs (`external_registration_signing_bytes`), so the signature covers
    /// the project, revision and entrypoint as well as the snapshot.
    fn nonce(self) -> String {
        format!(
            "{EXTERNAL_BUILD_NONCE_VERSION}:{}:{}:{}:{}",
            self.project_id,
            self.project_revision,
            self.entrypoint_id,
            Uuid::new_v4().simple()
        )
    }

    /// Read the binding back from a stored challenge's nonce. Challenges issued
    /// before binding existed carry none and cannot be registered.
    fn from_nonce(nonce: &str) -> Option<Self> {
        let mut parts = nonce.split(':');
        if parts.next()? != EXTERNAL_BUILD_NONCE_VERSION {
            return None;
        }
        let binding = Self {
            project_id: parts.next()?.parse().ok()?,
            project_revision: parts.next()?.parse().ok()?,
            entrypoint_id: parts.next()?.parse().ok()?,
        };
        parts.next()?;
        parts.next().is_none().then_some(binding)
    }
}

async fn export_external_build(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path(snapshot_id): axum::extract::Path<Uuid>,
    Json(request): Json<ExternalBuildExportRequest>,
) -> Result<(StatusCode, Json<crate::pipeline::ExternalBuildExport>), Response> {
    let snapshot = s
        .snapshot_store
        .get_snapshot(ws, snapshot_id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    if !snapshot
        .content
        .entrypoints
        .contains_key(&request.entrypoint_id)
    {
        return Err(pipeline_error_response("entrypoint is not in the snapshot"));
    }
    let files = match snapshot.target {
        adk_studio_core::SnapshotTarget::Native => {
            crate::native_target::native_source_files(&snapshot, request.entrypoint_id)
                .map_err(pipeline_error_response)?
        }
        adk_studio_core::SnapshotTarget::Managed => {
            crate::pipeline::managed_definition_files(&snapshot.content)
                .map_err(pipeline_error_response)?
        }
    };
    let source_manifest =
        crate::pipeline::artifact_manifest("application/vnd.adk.source.v1+json", &files)
            .map_err(pipeline_error_response)?;
    let challenge_id = Uuid::now_v7();
    let nonce = ExternalBuildBinding {
        project_id: snapshot.project_id,
        project_revision: snapshot.project_revision,
        entrypoint_id: request.entrypoint_id,
    }
    .nonce();
    let challenge = crate::pipeline::ExternalBuildChallenge {
        id: challenge_id,
        workspace_id: ws.id(),
        snapshot_id,
        snapshot_checksum: snapshot.snapshot_checksum,
        source_checksum: snapshot.source_checksum,
        dependency_lock_checksum: snapshot.dependency_lock_checksum,
        nonce,
        trusted_signing_key_id: request.signing_key_id,
        trusted_public_key_base64: request.public_key_base64,
        expires_at: (chrono::Utc::now() + chrono::Duration::minutes(30)).to_rfc3339(),
    };
    s.builds
        .issue_challenge(challenge.clone())
        .await
        .map_err(pipeline_error_response)?;
    let files_base64 = files
        .into_iter()
        .map(|(path, bytes)| {
            use base64::Engine as _;
            (
                path,
                base64::engine::general_purpose::STANDARD.encode(bytes),
            )
        })
        .collect();
    Ok((
        StatusCode::CREATED,
        Json(crate::pipeline::ExternalBuildExport {
            challenge,
            source_manifest,
            files_base64,
        }),
    ))
}

#[derive(Debug, Deserialize)]
struct RegisterExternalBuildRequest {
    entrypoint_id: Uuid,
    registration: crate::pipeline::ExternalBuildRegistration,
}

async fn register_external_build(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    Json(request): Json<RegisterExternalBuildRequest>,
) -> Result<(StatusCode, Json<crate::pipeline::PipelineBuildRecord>), Response> {
    use crate::pipeline::{
        BuildExecutor, DeploymentController, EffectivePipeline, EmitterKind, PipelineBuildRecord,
        PipelineBuildStatus, RunLocation,
    };
    let challenge = s
        .builds
        .consume_challenge(ws.id(), request.registration.challenge_id)
        .await
        .map_err(|_| CanonicalApiError(StoreError::NotFound).into_response())?;
    let snapshot = s
        .snapshot_store
        .get_snapshot(ws, challenge.snapshot_id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    let expected = ExternalBuildBinding {
        project_id: snapshot.project_id,
        project_revision: snapshot.project_revision,
        entrypoint_id: request.entrypoint_id,
    };
    if ExternalBuildBinding::from_nonce(&challenge.nonce) != Some(expected) {
        return Err(pipeline_error_response(
            "the registration is not for the entrypoint this challenge was issued for; export again",
        ));
    }
    // The caller chose the trusted key when it exported, so evidence that
    // passes every check is self-attested, never verified, and the build is
    // `unverified` either way: no Run, Preview, release, or deployment gate
    // accepts it.
    let verification = crate::pipeline::verify_external_build(
        &challenge,
        &request.registration,
        &chrono::Utc::now().to_rfc3339(),
    );
    let now = chrono::Utc::now().to_rfc3339();
    let record = PipelineBuildRecord {
        id: Uuid::now_v7(),
        workspace_id: ws.id(),
        snapshot_id: challenge.snapshot_id,
        snapshot_checksum: challenge.snapshot_checksum,
        entrypoint_id: request.entrypoint_id,
        effective_pipeline: EffectivePipeline {
            emitter: match snapshot.target {
                adk_studio_core::SnapshotTarget::Native => EmitterKind::NativeRust,
                adk_studio_core::SnapshotTarget::Managed => EmitterKind::ManagedDefinition,
            },
            build_executor: BuildExecutor::External,
            run_location: RunLocation::External,
            deployment_controller: DeploymentController::External,
        },
        status: PipelineBuildStatus::Unverified,
        worker_request: None,
        evidence: Some(request.registration.evidence),
        // External evidence proves bytes but this API does not upload them.
        // Such a build cannot be selected for Enterprise deployment until a
        // future verified artifact-upload operation supplies this identity.
        output_artifact_id: None,
        external_verification: Some(verification),
        created_by: actor.id(),
        created_at: now.clone(),
        finished_at: Some(now),
    };
    s.builds
        .record(record.clone())
        .await
        .map_err(pipeline_error_response)?;
    Ok((StatusCode::CREATED, Json(record)))
}

async fn get_entrypoint_manifest(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path((snapshot_id, entrypoint_id)): axum::extract::Path<(Uuid, Uuid)>,
) -> Result<Json<adk_studio_core::ResolvedEntrypointManifest>, CanonicalApiError> {
    let snapshot = s.snapshot_store.get_snapshot(ws, snapshot_id).await?;
    snapshot
        .content
        .entrypoints
        .get(&entrypoint_id)
        .cloned()
        .map(Json)
        .ok_or(CanonicalApiError(StoreError::NotFound))
}

fn release_error_response(error: crate::release::ReleaseError) -> Response {
    let status = match error {
        crate::release::ReleaseError::NotFound => StatusCode::NOT_FOUND,
        crate::release::ReleaseError::VersionConflict
        | crate::release::ReleaseError::IdempotencyConflict => StatusCode::CONFLICT,
        crate::release::ReleaseError::Invalid(_)
        | crate::release::ReleaseError::InvalidTransition => StatusCode::UNPROCESSABLE_ENTITY,
        crate::release::ReleaseError::Store(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (
        status,
        Json(serde_json::json!({"error": error.to_string()})),
    )
        .into_response()
}

fn idempotency_key(headers: &HeaderMap) -> Result<String, ApiError> {
    let key = headers
        .get("idempotency-key")
        .ok_or_else(|| {
            ApiError(
                StatusCode::BAD_REQUEST,
                "idempotency-key header is required".into(),
            )
        })?
        .to_str()
        .map_err(|_| {
            ApiError(
                StatusCode::BAD_REQUEST,
                "idempotency-key must be valid ASCII".into(),
            )
        })?
        .trim()
        .to_owned();
    if key.is_empty() || key.len() > 128 {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "idempotency-key must contain 1 to 128 bytes".into(),
        ));
    }
    Ok(key)
}

#[derive(Debug, Deserialize)]
struct PublishReleaseRequest {
    snapshot_id: Uuid,
    build_id: Uuid,
    version: semver::Version,
    name: String,
    #[serde(default)]
    warnings: Vec<String>,
    #[serde(default)]
    acknowledgements: Vec<String>,
}

async fn publish_release(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    axum::extract::Path(project_id): axum::extract::Path<Uuid>,
    headers: HeaderMap,
    Json(request): Json<PublishReleaseRequest>,
) -> Result<(StatusCode, Json<crate::release::StudioReleaseRecord>), Response> {
    let idempotency_key = idempotency_key(&headers).map_err(IntoResponse::into_response)?;
    s.revisioned_store
        .load_revisioned(ws, project_id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    let snapshot = s
        .snapshot_store
        .get_snapshot(ws, request.snapshot_id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    if snapshot.project_id != project_id {
        return Err(CanonicalApiError(StoreError::NotFound).into_response());
    }
    s.releases
        .validate_target_entitlement(ws.id(), snapshot.target)
        .await
        .map_err(release_error_response)?;
    let build = s
        .builds
        .get(ws.id(), request.build_id)
        .await
        .map_err(|_| CanonicalApiError(StoreError::NotFound).into_response())?;
    if build.output_artifact_id.is_none() {
        return Err(release_error_response(
            crate::release::ReleaseError::Invalid(
                "Enterprise release requires a persisted private build artifact".into(),
            ),
        ));
    }
    let compatible = s
        .builds
        .list(ws.id(), snapshot.id)
        .await
        .map_err(pipeline_error_response)?
        .into_iter()
        .filter(|candidate| {
            candidate.status == crate::pipeline::PipelineBuildStatus::Succeeded
                && candidate.output_artifact_id.is_some()
                && candidate.evidence.as_ref().is_some_and(|evidence| {
                    evidence.tests_passed
                        && evidence.protocol_smoke.passed()
                        && evidence.provenance.snapshot_checksum == snapshot.snapshot_checksum
                })
        })
        .map(|candidate| candidate.id)
        .collect::<Vec<_>>();
    let release = crate::release::release_from_build(
        ws,
        actor.id(),
        &snapshot,
        &build,
        crate::release::CreateReleaseFromBuild {
            version: request.version,
            name: request.name,
            warnings: request.warnings,
            acknowledgements: request.acknowledgements,
            compatible_build_ids: compatible,
        },
    )
    .map_err(release_error_response)?;
    let release = s
        .releases
        .publish(crate::release::PublishRelease {
            idempotency_key,
            release,
        })
        .await
        .map_err(release_error_response)?;
    Ok((StatusCode::CREATED, Json(release)))
}

async fn list_releases(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(project_id): axum::extract::Path<Uuid>,
) -> Result<Json<Vec<crate::release::StudioReleaseRecord>>, Response> {
    s.revisioned_store
        .load_revisioned(ws, project_id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    s.releases
        .list_releases(ws.id(), project_id)
        .await
        .map(Json)
        .map_err(release_error_response)
}

async fn get_release(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(release_id): axum::extract::Path<Uuid>,
) -> Result<Json<crate::release::StudioReleaseRecord>, Response> {
    s.releases
        .get_release(ws.id(), release_id)
        .await
        .map(Json)
        .map_err(release_error_response)
}

async fn list_release_builds(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(release_id): axum::extract::Path<Uuid>,
) -> Result<Json<Vec<crate::pipeline::PipelineBuildRecord>>, Response> {
    let release = s
        .releases
        .get_release(ws.id(), release_id)
        .await
        .map_err(release_error_response)?;
    let builds = s
        .builds
        .list(ws.id(), release.snapshot_id)
        .await
        .map_err(pipeline_error_response)?
        .into_iter()
        .filter(|build| release.compatible_build_ids.contains(&build.id))
        .collect();
    Ok(Json(builds))
}

#[derive(Debug, Deserialize)]
struct DeploymentRequest {
    release_id: Uuid,
    build_id: Uuid,
    entrypoint_id: Uuid,
    environment_id: Uuid,
    #[serde(default)]
    policy: crate::release::DeploymentPolicyOverrides,
    #[serde(default)]
    activations: Vec<crate::release::ActivationBinding>,
    #[serde(default)]
    ingress: Vec<crate::release::IngressBinding>,
}

#[derive(Debug, Deserialize, Default)]
struct DeploymentQuery {
    project_id: Option<Uuid>,
}

async fn validate_deployment_request(
    s: &Shared,
    ws: WorkspaceScope,
    actor: ActorId,
    request: &DeploymentRequest,
) -> Result<
    (
        crate::release::DeploymentValidation,
        crate::release::StudioReleaseRecord,
        crate::store::StoredExecutionSnapshot,
        crate::pipeline::PipelineBuildRecord,
    ),
    Response,
> {
    let release = s
        .releases
        .get_release(ws.id(), request.release_id)
        .await
        .map_err(release_error_response)?;
    let snapshot = s
        .snapshot_store
        .get_snapshot(ws, release.snapshot_id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    let build = s
        .builds
        .get(ws.id(), request.build_id)
        .await
        .map_err(|_| CanonicalApiError(StoreError::NotFound).into_response())?;
    if !release.compatible_build_ids.contains(&build.id)
        || build.snapshot_id != snapshot.id
        || build.snapshot_checksum != release.snapshot_checksum
        || build.status != crate::pipeline::PipelineBuildStatus::Succeeded
        || build.output_artifact_id.is_none()
    {
        return Err(release_error_response(
            crate::release::ReleaseError::Invalid(
                "deployment build is not a persisted compatible artifact for this release".into(),
            ),
        ));
    }
    let evidence = build.evidence.as_ref().ok_or_else(|| {
        release_error_response(crate::release::ReleaseError::Invalid(
            "deployment build has no gate evidence".into(),
        ))
    })?;
    if !evidence.tests_passed || !evidence.protocol_smoke.passed() {
        return Err(release_error_response(
            crate::release::ReleaseError::Invalid(
                "deployment build did not pass release gates".into(),
            ),
        ));
    }
    let manifest = snapshot
        .content
        .entrypoints
        .get(&request.entrypoint_id)
        .ok_or_else(|| CanonicalApiError(StoreError::NotFound).into_response())?;
    if build.entrypoint_id != manifest.entrypoint_id {
        return Err(release_error_response(
            crate::release::ReleaseError::Invalid(
                "build entrypoint does not match the deployment entrypoint".into(),
            ),
        ));
    }
    s.releases
        .validate_environment(ws.id(), request.environment_id)
        .await
        .map_err(release_error_response)?;
    s.releases
        .validate_target_entitlement(ws.id(), snapshot.target)
        .await
        .map_err(release_error_response)?;
    let runtime = s
        .runs
        .deployment_bindings(
            ws,
            &actor.id().to_string(),
            manifest,
            request.environment_id,
        )
        .await
        .map_err(|error| {
            release_error_response(crate::release::ReleaseError::Invalid(error.to_string()))
        })?;
    let binding_set = crate::release::DeploymentBindingSet::new(
        runtime,
        release.id,
        request.environment_id,
        request.policy.clone(),
    )
    .and_then(|bindings| {
        bindings.with_ingress(request.activations.clone(), request.ingress.clone())
    })
    .map_err(release_error_response)?;
    s.releases
        .validate_ingress_credentials(ws.id(), request.environment_id, &binding_set.ingress)
        .await
        .map_err(release_error_response)?;
    Ok((
        crate::release::DeploymentValidation {
            valid: true,
            release_id: release.id,
            build_id: build.id,
            entrypoint_id: manifest.entrypoint_id,
            environment_id: request.environment_id,
            binding_set,
            warnings: release.warnings.clone(),
        },
        release,
        snapshot,
        build,
    ))
}

async fn validate_deployment(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    Json(request): Json<DeploymentRequest>,
) -> Result<Json<crate::release::DeploymentValidation>, Response> {
    let (validation, _, _, _) = validate_deployment_request(&s, ws, actor, &request).await?;
    Ok(Json(validation))
}

async fn create_deployment(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    headers: HeaderMap,
    Json(request): Json<DeploymentRequest>,
) -> Result<(StatusCode, Json<crate::release::StudioDeploymentRecord>), Response> {
    let idempotency_key = idempotency_key(&headers).map_err(IntoResponse::into_response)?;
    deploy_request(
        &s,
        ws,
        actor,
        idempotency_key,
        request,
        DeploymentLineage::default(),
    )
    .await
}

#[derive(Default)]
struct DeploymentLineage {
    promotion_source_deployment_id: Option<Uuid>,
    rollback_of_deployment_id: Option<Uuid>,
    binding_override: Option<crate::release::DeploymentBindingSet>,
}

async fn deploy_request(
    s: &Shared,
    ws: WorkspaceScope,
    actor: ActorId,
    idempotency_key: String,
    request: DeploymentRequest,
    lineage: DeploymentLineage,
) -> Result<(StatusCode, Json<crate::release::StudioDeploymentRecord>), Response> {
    let (mut validation, release, snapshot, build) =
        validate_deployment_request(s, ws, actor, &request).await?;
    if let Some(binding_set) = lineage.binding_override {
        validation.binding_set = binding_set;
    }
    let manifest = snapshot
        .content
        .entrypoints
        .get(&request.entrypoint_id)
        .expect("deployment validation resolved the entrypoint");
    let evidence = build
        .evidence
        .as_ref()
        .expect("deployment validation resolved build evidence");
    let now = chrono::Utc::now().to_rfc3339();
    let record = crate::release::StudioDeploymentRecord {
        id: Uuid::now_v7(),
        workspace_id: ws.id(),
        release_id: release.id,
        build_id: build.id,
        project_id: release.project_id,
        entrypoint_id: manifest.entrypoint_id,
        entrypoint_manifest_checksum: manifest.manifest_checksum.clone(),
        environment_id: request.environment_id,
        agent_id: Uuid::now_v7(),
        agent_version_id: Uuid::now_v7(),
        artifact_id: build
            .output_artifact_id
            .expect("validated persisted artifact"),
        artifact_checksum: evidence.output.checksum_sha256.clone(),
        target: snapshot.target,
        binding_set: validation.binding_set,
        deployment_revision: 1,
        previous_deployment_id: None,
        promotion_source_deployment_id: lineage.promotion_source_deployment_id,
        rollback_of_deployment_id: lineage.rollback_of_deployment_id,
        runtime_session_id: None,
        status: crate::release::StudioDeploymentStatus::Pending,
        active: false,
        failure: None,
        deployed_by: actor.id(),
        deployed_at: now.clone(),
        updated_at: now,
    };
    let pending = s
        .releases
        .create_pending(crate::release::CreatePendingDeployment {
            idempotency_key,
            record,
            registry_name: format!("{} / {}", snapshot.content.source.name, manifest.key),
            registry_description: format!(
                "Studio project {} entrypoint {}",
                snapshot.content.source.name, manifest.key
            ),
            release_version: release.version,
        })
        .await
        .map_err(release_error_response)?;
    if pending.status != crate::release::StudioDeploymentStatus::Pending {
        return Ok((StatusCode::OK, Json(pending)));
    }
    // The health gate is a Preview admission: the same tenant quota, plan
    // capability, bounded lifetime, and verified artifact as an interactive
    // session, with the deployment's binding set as the run's policy
    // material. A gate that times out drops the future, and the admission and
    // launch guards behind it kill the process and record the failure.
    let binding_material =
        serde_json::to_value(&pending.binding_set).map_err(pipeline_error_response)?;
    let gate = tokio::time::timeout(
        std::time::Duration::from_secs(u64::from(request.policy.health_timeout_seconds)),
        s.previews.start(
            ws,
            actor.id(),
            crate::preview::PreviewStartRequest {
                snapshot: &snapshot,
                build: &build,
                environment: crate::preview::PreviewEnvironmentProfile {
                    environment_id: Some(request.environment_id),
                },
                limits: crate::preview::PreviewLimits::deployment_health(),
                purpose: crate::preview::PreviewPurpose::DeploymentHealth {
                    deployment_id: pending.id,
                    binding_set: binding_material,
                },
            },
        ),
    )
    .await;
    let failure = match gate {
        Ok(Ok(session)) if session.status == crate::preview::PreviewStatus::Ready => {
            match adopt_health_gate_run(s, ws, snapshot.id, session.id).await {
                Ok(run_id) => {
                    let activated = async {
                        s.releases
                            .mark_activating(ws.id(), pending.id, run_id)
                            .await?;
                        s.releases.mark_healthy(ws.id(), pending.id).await
                    }
                    .await;
                    return match activated {
                        Ok(healthy) => {
                            retire_superseded_deployments(s, ws, &healthy).await;
                            Ok((StatusCode::CREATED, Json(healthy)))
                        }
                        Err(error) => {
                            // A deployment that cannot be recorded healthy keeps
                            // neither its process nor its snapshot pin.
                            let _ = s.runs.stop(ws, run_id).await;
                            let _ = s
                                .snapshot_store
                                .change_active_snapshot_sessions(ws, snapshot.id, -1)
                                .await;
                            Err(release_error_response(error))
                        }
                    };
                }
                Err(failure) => failure,
            }
        }
        Ok(Ok(session)) => session
            .failure
            .unwrap_or_else(|| format!("health gate ended in {:?}", session.status)),
        Ok(Err(error)) => error.to_string(),
        Err(_) => "health gate timed out".into(),
    };
    let failed = s
        .releases
        .mark_failed(ws.id(), pending.id, failure)
        .await
        .map_err(release_error_response)?;
    Ok((StatusCode::CREATED, Json(failed)))
}

/// Stop the agents a healthy deployment replaced: earlier deployments of the
/// same agent to the same environment, which are no longer active. Each kept
/// a run and a pin on its snapshot, so without this every redeploy, promotion
/// or rollback would leave one more agent running.
async fn retire_superseded_deployments(
    s: &Shared,
    ws: WorkspaceScope,
    healthy: &crate::release::StudioDeploymentRecord,
) {
    let Ok(deployments) = s
        .releases
        .list_deployments(ws.id(), Some(healthy.project_id))
        .await
    else {
        return;
    };
    for superseded in deployments.into_iter().filter(|deployment| {
        deployment.id != healthy.id
            && deployment.agent_id == healthy.agent_id
            && deployment.environment_id == healthy.environment_id
            && !deployment.active
            && deployment.status == crate::release::StudioDeploymentStatus::Healthy
    }) {
        let Some(run_id) = superseded.runtime_session_id else {
            continue;
        };
        // A run's status is how its last turn ended; its process lives until
        // it is stopped. A stopped one gave up its pin when it was retired.
        let running = s
            .runs
            .record(ws, run_id)
            .await
            .is_ok_and(|run| run.status != crate::local_run::LocalRunStatus::Stopped);
        if !running || s.runs.stop(ws, run_id).await.is_err() {
            continue;
        }
        if let Ok(release) = s.releases.get_release(ws.id(), superseded.release_id).await {
            let _ = s
                .snapshot_store
                .change_active_snapshot_sessions(ws, release.snapshot_id, -1)
                .await;
        }
    }
}

/// Take the run a passed health gate started and pin its snapshot for the
/// deployment. If either step fails the run is stopped, so a deployment that
/// is not recorded healthy never keeps a process alive.
async fn adopt_health_gate_run(
    s: &Shared,
    ws: WorkspaceScope,
    snapshot_id: Uuid,
    session_id: Uuid,
) -> Result<Uuid, String> {
    let run_id = match s.previews.hand_over_run(ws, session_id).await {
        Ok(run_id) => run_id,
        Err(error) => {
            let _ = s.previews.stop(ws, session_id).await;
            return Err(error.to_string());
        }
    };
    if let Err(error) = s
        .snapshot_store
        .change_active_snapshot_sessions(ws, snapshot_id, 1)
        .await
    {
        let _ = s.runs.stop(ws, run_id).await;
        return Err(error.to_string());
    }
    Ok(run_id)
}

#[derive(Debug, Deserialize)]
struct PromoteDeploymentRequest {
    destination_environment_id: Uuid,
}

async fn promote_deployment(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    headers: HeaderMap,
    axum::extract::Path(deployment_id): axum::extract::Path<Uuid>,
    Json(request): Json<PromoteDeploymentRequest>,
) -> Result<(StatusCode, Json<crate::release::StudioDeploymentRecord>), Response> {
    let key = idempotency_key(&headers).map_err(IntoResponse::into_response)?;
    let source = s
        .releases
        .get_deployment(ws.id(), deployment_id)
        .await
        .map_err(release_error_response)?;
    if source.status != crate::release::StudioDeploymentStatus::Healthy || !source.active {
        return Err(release_error_response(
            crate::release::ReleaseError::Invalid(
                "promotion_requires_active_healthy_source".into(),
            ),
        ));
    }
    s.releases
        .validate_promotion_order(
            ws.id(),
            source.environment_id,
            request.destination_environment_id,
        )
        .await
        .map_err(release_error_response)?;
    deploy_request(
        &s,
        ws,
        actor,
        key,
        DeploymentRequest {
            release_id: source.release_id,
            build_id: source.build_id,
            entrypoint_id: source.entrypoint_id,
            environment_id: request.destination_environment_id,
            policy: source.binding_set.policy.clone(),
            activations: source.binding_set.activations.clone(),
            ingress: source.binding_set.ingress.clone(),
        },
        DeploymentLineage {
            promotion_source_deployment_id: Some(source.id),
            ..Default::default()
        },
    )
    .await
}

async fn rollback_deployment(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    headers: HeaderMap,
    axum::extract::Path(deployment_id): axum::extract::Path<Uuid>,
) -> Result<(StatusCode, Json<crate::release::StudioDeploymentRecord>), Response> {
    let key = idempotency_key(&headers).map_err(IntoResponse::into_response)?;
    let current = s
        .releases
        .get_deployment(ws.id(), deployment_id)
        .await
        .map_err(release_error_response)?;
    if current.status != crate::release::StudioDeploymentStatus::Healthy || !current.active {
        return Err(release_error_response(
            crate::release::ReleaseError::Invalid(
                "rollback_requires_active_healthy_deployment".into(),
            ),
        ));
    }
    let prior_id = current.previous_deployment_id.ok_or_else(|| {
        release_error_response(crate::release::ReleaseError::Invalid(
            "rollback_previous_deployment_missing".into(),
        ))
    })?;
    let prior = s
        .releases
        .get_deployment(ws.id(), prior_id)
        .await
        .map_err(release_error_response)?;
    if prior.status != crate::release::StudioDeploymentStatus::Healthy
        || prior.environment_id != current.environment_id
        || prior.agent_id != current.agent_id
    {
        return Err(release_error_response(
            crate::release::ReleaseError::Invalid(
                "rollback_previous_deployment_incompatible".into(),
            ),
        ));
    }
    deploy_request(
        &s,
        ws,
        actor,
        key,
        DeploymentRequest {
            release_id: prior.release_id,
            build_id: prior.build_id,
            entrypoint_id: prior.entrypoint_id,
            environment_id: prior.environment_id,
            policy: prior.binding_set.policy.clone(),
            activations: prior.binding_set.activations.clone(),
            ingress: prior.binding_set.ingress.clone(),
        },
        DeploymentLineage {
            rollback_of_deployment_id: Some(current.id),
            binding_override: Some(prior.binding_set),
            ..Default::default()
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
struct ExportExternalDeploymentRequest {
    #[serde(flatten)]
    deployment: DeploymentRequest,
    trusted_signing_key_id: String,
    trusted_public_key_base64: String,
    #[serde(default = "default_external_deployment_challenge_ttl")]
    challenge_ttl_seconds: u32,
}

fn default_external_deployment_challenge_ttl() -> u32 {
    900
}

async fn export_external_deployment(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    Json(request): Json<ExportExternalDeploymentRequest>,
) -> Result<
    (
        StatusCode,
        Json<crate::external_deploy::ExternalDeploymentExport>,
    ),
    Response,
> {
    use base64::Engine as _;
    if !(60..=3600).contains(&request.challenge_ttl_seconds)
        || request.trusted_signing_key_id.trim().is_empty()
    {
        return Err(release_error_response(
            crate::release::ReleaseError::Invalid("external_deployment_challenge_invalid".into()),
        ));
    }
    let public_key = base64::engine::general_purpose::STANDARD
        .decode(&request.trusted_public_key_base64)
        .map_err(|_| {
            release_error_response(crate::release::ReleaseError::Invalid(
                "external_deployment_public_key_invalid".into(),
            ))
        })?;
    if public_key.len() != 32 {
        return Err(release_error_response(
            crate::release::ReleaseError::Invalid("external_deployment_public_key_invalid".into()),
        ));
    }
    let (validation, release, snapshot, build) =
        validate_deployment_request(&s, ws, actor, &request.deployment).await?;
    let manifest = snapshot
        .content
        .entrypoints
        .get(&request.deployment.entrypoint_id)
        .expect("external validation resolved the entrypoint");
    let evidence = build
        .evidence
        .as_ref()
        .expect("external validation resolved build evidence");
    let now = chrono::Utc::now();
    let challenge = crate::external_deploy::ExternalDeploymentChallenge {
        id: Uuid::now_v7(),
        workspace_id: ws.id(),
        project_id: snapshot.project_id,
        project_revision: snapshot.project_revision,
        target: snapshot.target,
        release_id: release.id,
        build_id: build.id,
        artifact_checksum: evidence.output.checksum_sha256.clone(),
        entrypoint_id: manifest.entrypoint_id,
        environment_id: request.deployment.environment_id,
        binding_fingerprint: validation.binding_set.fingerprint.clone(),
        nonce: Uuid::new_v4().simple().to_string(),
        trusted_signing_key_id: request.trusted_signing_key_id,
        trusted_public_key_base64: request.trusted_public_key_base64,
        expires_at: (now + chrono::Duration::seconds(i64::from(request.challenge_ttl_seconds)))
            .to_rfc3339(),
    };
    s.releases
        .issue_external_deployment_challenge(challenge.clone())
        .await
        .map_err(release_error_response)?;
    let record = crate::release::StudioDeploymentRecord {
        id: Uuid::now_v7(),
        workspace_id: ws.id(),
        release_id: release.id,
        build_id: build.id,
        project_id: release.project_id,
        entrypoint_id: manifest.entrypoint_id,
        entrypoint_manifest_checksum: manifest.manifest_checksum.clone(),
        environment_id: request.deployment.environment_id,
        agent_id: Uuid::nil(),
        agent_version_id: Uuid::nil(),
        artifact_id: build.output_artifact_id.expect("validated artifact"),
        artifact_checksum: evidence.output.checksum_sha256.clone(),
        target: snapshot.target,
        binding_set: validation.binding_set,
        deployment_revision: 0,
        previous_deployment_id: None,
        promotion_source_deployment_id: None,
        rollback_of_deployment_id: None,
        runtime_session_id: None,
        status: crate::release::StudioDeploymentStatus::Pending,
        active: false,
        failure: None,
        deployed_by: actor.id(),
        deployed_at: now.to_rfc3339(),
        updated_at: now.to_rfc3339(),
    };
    Ok((
        StatusCode::CREATED,
        Json(crate::external_deploy::ExternalDeploymentExport {
            challenge,
            deployment: record,
        }),
    ))
}

async fn register_external_deployment_receipt(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    Json(registration): Json<crate::external_deploy::ExternalDeploymentRegistration>,
) -> Result<
    (
        StatusCode,
        Json<crate::external_deploy::ExternalDeploymentReceipt>,
    ),
    Response,
> {
    let challenge = s
        .releases
        .get_external_deployment_challenge(ws.id(), registration.challenge_id)
        .await
        .map_err(release_error_response)?;
    // The controller signed with the key its own caller supplied at export, so
    // the receipt is self-attested. It records what the controller says it
    // deployed; it creates, activates, and marks healthy no deployment.
    let verification = crate::external_deploy::verify_external_deployment(
        &challenge,
        &registration,
        &chrono::Utc::now().to_rfc3339(),
    )
    .map_err(|error| {
        release_error_response(crate::release::ReleaseError::Invalid(error.to_string()))
    })?;
    let receipt = crate::external_deploy::ExternalDeploymentReceipt {
        id: Uuid::now_v7(),
        workspace_id: ws.id(),
        challenge_id: challenge.id,
        registration,
        verification,
        checked_at: chrono::Utc::now().to_rfc3339(),
        registered_by: actor.id(),
    };
    s.releases
        .record_external_deployment_receipt(receipt)
        .await
        .map(|receipt| (StatusCode::CREATED, Json(receipt)))
        .map_err(release_error_response)
}

async fn list_deployments(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Query(query): Query<DeploymentQuery>,
) -> Result<Json<Vec<crate::release::StudioDeploymentRecord>>, Response> {
    s.releases
        .list_deployments(ws.id(), query.project_id)
        .await
        .map(Json)
        .map_err(release_error_response)
}

async fn get_deployment(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(deployment_id): axum::extract::Path<Uuid>,
) -> Result<Json<crate::release::StudioDeploymentRecord>, Response> {
    s.releases
        .get_deployment(ws.id(), deployment_id)
        .await
        .map(Json)
        .map_err(release_error_response)
}

#[derive(Debug, Deserialize)]
struct ActivationInvocationRequest {
    content: serde_json::Value,
}

#[derive(Debug, Serialize)]
struct ActivationInvocation {
    deployment_id: Uuid,
    activation_id: Uuid,
    run: crate::local_run::LocalRunRecord,
}

async fn invoke_deployment_activation(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path((deployment_id, activation_id)): axum::extract::Path<(Uuid, Uuid)>,
    Json(request): Json<ActivationInvocationRequest>,
) -> Result<Json<ActivationInvocation>, Response> {
    let deployment = s
        .releases
        .get_deployment(ws.id(), deployment_id)
        .await
        .map_err(release_error_response)?;
    if deployment.status != crate::release::StudioDeploymentStatus::Healthy || !deployment.active {
        return Err(release_error_response(
            crate::release::ReleaseError::Invalid(
                "activation_requires_active_healthy_deployment".into(),
            ),
        ));
    }
    let activation = deployment
        .binding_set
        .activations
        .iter()
        .find(|activation| activation.id == activation_id)
        .ok_or_else(|| {
            release_error_response(crate::release::ReleaseError::Invalid(
                "activation_not_found".into(),
            ))
        })?;
    if !matches!(
        activation.kind,
        crate::release::ActivationKind::Manual | crate::release::ActivationKind::Api
    ) {
        return Err(release_error_response(
            crate::release::ReleaseError::Invalid(
                format!(
                    "activation_kind_{:?}_gateway_not_available",
                    activation.kind
                )
                .to_lowercase(),
            ),
        ));
    }
    if activation.kind == crate::release::ActivationKind::Api
        && !deployment.binding_set.ingress.iter().any(|binding| {
            binding.activation_id == activation_id
                && binding.protocol == crate::release::IngressProtocol::Http
        })
    {
        return Err(release_error_response(
            crate::release::ReleaseError::Invalid("api_activation_requires_http_ingress".into()),
        ));
    }
    let source_field = activation
        .content_mapping
        .get("text")
        .map(String::as_str)
        .unwrap_or("text");
    let text = request
        .content
        .get(source_field)
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            release_error_response(crate::release::ReleaseError::Invalid(format!(
                "activation_content_missing:{source_field}"
            )))
        })?;
    let runtime_session_id = deployment.runtime_session_id.ok_or_else(|| {
        release_error_response(crate::release::ReleaseError::Invalid(
            "deployment_runtime_session_missing".into(),
        ))
    })?;
    let run = s
        .runs
        .input(ws, runtime_session_id, text.to_string())
        .await
        .map_err(|error| RunApiError(error).into_response())?;
    Ok(Json(ActivationInvocation {
        deployment_id,
        activation_id,
        run,
    }))
}

#[derive(Debug, Deserialize)]
struct StartEvaluationRunRequest {
    suite_id: Uuid,
    #[serde(default = "scripted_evaluation_mode")]
    mode: crate::evaluation_evidence::EvaluationRunMode,
}

fn scripted_evaluation_mode() -> crate::evaluation_evidence::EvaluationRunMode {
    crate::evaluation_evidence::EvaluationRunMode::Scripted
}

fn evaluation_output_digest(text: &str) -> adk_studio_core::Sha256Digest {
    adk_studio_core::Sha256Digest::new(hex::encode(Sha256::digest(text.as_bytes())))
        .expect("SHA-256 output is a canonical digest")
}

#[derive(Debug, Deserialize, Default)]
struct EvaluationRunQuery {
    suite_id: Option<Uuid>,
}

#[derive(Debug, Deserialize)]
struct SetEvaluationBaselineRequest {
    run_id: Uuid,
}

async fn list_evaluation_runs(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(project_id): axum::extract::Path<Uuid>,
    Query(query): Query<EvaluationRunQuery>,
) -> Result<Json<Vec<crate::evaluation_evidence::StoredEvaluationRun>>, CanonicalApiError> {
    s.revisioned_store.load_revisioned(ws, project_id).await?;
    Ok(Json(
        s.evaluation_store
            .list_evaluation_runs(ws, project_id, query.suite_id)
            .await?,
    ))
}

async fn set_evaluation_baseline(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    axum::extract::Path((project_id, suite_id)): axum::extract::Path<(Uuid, Uuid)>,
    Json(request): Json<SetEvaluationBaselineRequest>,
) -> Result<Json<crate::evaluation_evidence::StoredEvaluationBaseline>, CanonicalApiError> {
    s.revisioned_store.load_revisioned(ws, project_id).await?;
    Ok(Json(
        s.evaluation_store
            .set_evaluation_baseline(ws, project_id, suite_id, request.run_id, actor.id())
            .await?,
    ))
}

async fn start_evaluation_run(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    axum::extract::Path(project_id): axum::extract::Path<Uuid>,
    Json(request): Json<StartEvaluationRunRequest>,
) -> Result<
    (
        StatusCode,
        Json<crate::evaluation_evidence::StoredEvaluationRun>,
    ),
    Response,
> {
    use crate::evaluation_evidence::{
        CompleteEvaluationRun, CreateEvaluationRun, EvaluationCaseEvidence, EvaluationCaseFinding,
        EvaluationRegressionEvidence, EvaluationRunMode, EvaluationRunStatus,
    };

    if request.mode != EvaluationRunMode::Scripted {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({
                "error": "evaluation_binding_required: live and judge evaluation require an explicit runtime binding set"
            })),
        )
            .into_response());
    }
    let loaded = s
        .revisioned_store
        .load_revisioned(ws, project_id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    let suite = loaded
        .revision
        .bundle
        .project
        .evaluation_suites
        .iter()
        .find(|suite| suite.id == request.suite_id)
        .cloned()
        .ok_or_else(|| CanonicalApiError(StoreError::NotFound).into_response())?;
    if suite.cases.is_empty() {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({"error": "evaluation_suite_empty"})),
        )
            .into_response());
    }
    let suite_bytes = adk_studio_core::normalized_json(&suite).map_err(|error| {
        CanonicalApiError(StoreError::InvalidDocument(error.to_string())).into_response()
    })?;
    let suite_checksum = adk_studio_core::Sha256Digest::new(hex::encode(Sha256::digest(
        suite_bytes,
    )))
    .map_err(|error| {
        CanonicalApiError(StoreError::InvalidDocument(error.to_string())).into_response()
    })?;
    let suite_version = s
        .evaluation_store
        .persist_suite_version(
            ws,
            project_id,
            loaded.revision.revision,
            &suite,
            suite_checksum,
            actor.id(),
        )
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    let options = adk_studio_core::SnapshotOptions {
        target: adk_studio_core::SnapshotTarget::Native,
        entrypoint_ids: std::collections::BTreeSet::from([suite.entrypoint_id]),
    };
    let packages = s
        .component_package_store
        .list_resolved_component_packages(ws)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    let content = adk_studio_core::resolve_execution_snapshot_with_packages(
        &loaded.revision.bundle.project,
        loaded.revision.revision,
        options,
        &packages,
    )
    .map_err(|error| {
        CanonicalApiError(StoreError::InvalidDocument(error.to_string())).into_response()
    })?;
    let snapshot = s
        .snapshot_store
        .create_snapshot(
            ws,
            CreateExecutionSnapshot {
                actor_id: actor.id(),
                retention: SnapshotRetention::Ephemeral,
                expires_at: Some((chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339()),
                idempotency_key: None,
            },
            content,
        )
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    let manifest = snapshot
        .content
        .entrypoints
        .get(&suite.entrypoint_id)
        .ok_or_else(|| CanonicalApiError(StoreError::NotFound).into_response())?;
    let binding_fingerprint = crate::local_run::LocalRuntimeBindings::native_scripted(ws, manifest)
        .binding_set
        .fingerprint;
    let run = s
        .evaluation_store
        .create_evaluation_run(
            ws,
            CreateEvaluationRun {
                workspace_id: ws.id(),
                project_id,
                project_revision: loaded.revision.revision,
                suite_version_id: suite_version.id,
                snapshot_id: snapshot.id,
                binding_fingerprint,
                mode: request.mode,
                created_by: actor.id(),
            },
        )
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;

    let mut cases = Vec::with_capacity(suite.cases.len());
    for case in &suite.cases {
        let started_at = std::time::Instant::now();
        let mut findings = Vec::new();
        let Some(scripted) = &case.scripted else {
            cases.push(EvaluationCaseEvidence {
                case_id: case.id,
                passed: false,
                runnable: false,
                output_text: Some(String::new()),
                output_sha256: evaluation_output_digest(""),
                called_tools: Vec::new(),
                latency_ms: 0,
                findings: vec![EvaluationCaseFinding {
                    code: "evaluation_scripted_fixture_missing".into(),
                    message: "provider-free evaluation requires a scripted model turn".into(),
                }],
            });
            continue;
        };
        if !scripted.tool_calls.is_empty() {
            cases.push(EvaluationCaseEvidence {
                case_id: case.id,
                passed: false,
                runnable: false,
                output_text: Some(String::new()),
                output_sha256: evaluation_output_digest(""),
                called_tools: Vec::new(),
                latency_ms: 0,
                findings: vec![EvaluationCaseFinding {
                    code: "evaluation_scripted_tool_execution_unavailable".into(),
                    message: "scripted tool trajectories require native tool integration".into(),
                }],
            });
            continue;
        }
        if case.expected.judge.is_some() {
            cases.push(EvaluationCaseEvidence {
                case_id: case.id,
                passed: false,
                runnable: false,
                output_text: Some(String::new()),
                output_sha256: evaluation_output_digest(""),
                called_tools: Vec::new(),
                latency_ms: 0,
                findings: vec![EvaluationCaseFinding {
                    code: "evaluation_judge_binding_required".into(),
                    message: "judge-backed criteria require an explicit judge model binding".into(),
                }],
            });
            continue;
        }
        if case.expected.output_schema_valid {
            cases.push(EvaluationCaseEvidence {
                case_id: case.id,
                passed: false,
                runnable: false,
                output_text: Some(String::new()),
                output_sha256: evaluation_output_digest(""),
                called_tools: Vec::new(),
                latency_ms: 0,
                findings: vec![EvaluationCaseFinding {
                    code: "evaluation_output_schema_validator_unavailable".into(),
                    message: "structured output validation is not available for this target".into(),
                }],
            });
            continue;
        }
        let worker = s
            .runs
            .start_deterministic_with_options(
                ws,
                actor.id().to_string(),
                &snapshot,
                suite.entrypoint_id,
                crate::local_run::DeterministicRunOptions {
                    scripted_reply: scripted.text.clone(),
                    ..Default::default()
                },
            )
            .await;
        let worker = match worker {
            Ok(worker) => {
                let _ = s.runs.hide(ws, worker.id).await;
                worker
            }
            Err(error) => {
                cases.push(EvaluationCaseEvidence {
                    case_id: case.id,
                    passed: false,
                    runnable: false,
                    output_text: Some(String::new()),
                    output_sha256: evaluation_output_digest(""),
                    called_tools: Vec::new(),
                    latency_ms: started_at.elapsed().as_millis() as u64,
                    findings: vec![EvaluationCaseFinding {
                        code: "evaluation_target_start_failed".into(),
                        message: error.to_string(),
                    }],
                });
                continue;
            }
        };
        let input = case
            .input
            .as_str()
            .map(str::to_owned)
            .or_else(|| {
                case.input
                    .get("text")
                    .and_then(|value| value.as_str())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| case.input.to_string());
        let turn = s.runs.input(ws, worker.id, input).await;
        let events = s.runs.evaluation_events(ws, worker.id).await;
        let _ = s.runs.stop(ws, worker.id).await;
        if let Err(error) = &turn {
            findings.push(EvaluationCaseFinding {
                code: "evaluation_turn_failed".into(),
                message: error.to_string(),
            });
        }
        let events = events.unwrap_or_default();
        // A turn that failed inside the target (a tool server that would not
        // start, a provider error) still "completes" from the host's side.
        // Say so first: otherwise the case reports only the expectation the
        // empty reply missed, which points at the wrong thing.
        if turn.is_ok() {
            for event in &events {
                if let adk_studio_core::TargetEventKind::Failure { message, .. } = &event.event {
                    findings.push(EvaluationCaseFinding {
                        code: "evaluation_turn_failed".into(),
                        message: message.clone(),
                    });
                }
            }
        }
        let output_text = events
            .iter()
            .filter_map(|event| match &event.event {
                adk_studio_core::TargetEventKind::OutputChunk { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<String>();
        let called_names = events
            .iter()
            .filter_map(|event| match &event.event {
                adk_studio_core::TargetEventKind::ToolCall { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        let called_tools = called_names
            .iter()
            .filter_map(|name| {
                loaded
                    .revision
                    .bundle
                    .project
                    .tools
                    .values()
                    .find(|tool| tool.key.as_str() == *name || tool.name == **name)
                    .map(|tool| tool.id)
            })
            .collect::<Vec<_>>();
        for expected in &case.expected.contains_text {
            if !output_text.contains(expected) {
                findings.push(EvaluationCaseFinding {
                    code: "evaluation_expected_text_missing".into(),
                    message: format!("output did not contain `{expected}`"),
                });
            }
        }
        for forbidden in &case.expected.excludes_text {
            if output_text.contains(forbidden) {
                findings.push(EvaluationCaseFinding {
                    code: "evaluation_forbidden_text_present".into(),
                    message: format!("output contained forbidden text `{forbidden}`"),
                });
            }
        }
        for tool_id in &case.expected.required_tools {
            if !called_tools.contains(tool_id) {
                findings.push(EvaluationCaseFinding {
                    code: "evaluation_required_tool_missing".into(),
                    message: format!("required tool `{tool_id}` was not called"),
                });
            }
        }
        for tool_id in &case.expected.forbidden_tools {
            if called_tools.contains(tool_id) {
                findings.push(EvaluationCaseFinding {
                    code: "evaluation_forbidden_tool_called".into(),
                    message: format!("forbidden tool `{tool_id}` was called"),
                });
            }
        }
        let output_sha256 = evaluation_output_digest(&output_text);
        cases.push(EvaluationCaseEvidence {
            case_id: case.id,
            passed: turn.is_ok() && findings.is_empty(),
            runnable: true,
            output_text: Some(output_text),
            output_sha256,
            called_tools,
            latency_ms: started_at.elapsed().as_millis() as u64,
            findings,
        });
    }

    let baseline = s
        .evaluation_store
        .latest_evaluation_baseline(ws, project_id, suite.id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    let mut regressions = Vec::new();
    if let Some(baseline) = baseline {
        let baseline_run = s
            .evaluation_store
            .list_evaluation_runs(ws, project_id, Some(suite.id))
            .await
            .map_err(|error| CanonicalApiError(error).into_response())?
            .into_iter()
            .find(|candidate| candidate.id == baseline.run_id);
        if let Some(baseline_run) = baseline_run {
            for current in &cases {
                if let Some(previous) = baseline_run
                    .cases
                    .iter()
                    .find(|previous| previous.case_id == current.case_id)
                    && previous.passed
                    && !current.passed
                {
                    regressions.push(EvaluationRegressionEvidence {
                        case_id: current.case_id,
                        metric: "case_passed".into(),
                        baseline_value: 1.0,
                        current_value: 0.0,
                    });
                }
            }
        }
    }
    let status = if cases.iter().any(|case| !case.runnable) {
        EvaluationRunStatus::Unrunnable
    } else if cases.iter().all(|case| case.passed) {
        EvaluationRunStatus::Passed
    } else {
        EvaluationRunStatus::Failed
    };
    let completed = s
        .evaluation_store
        .complete_evaluation_run(
            ws,
            run.id,
            CompleteEvaluationRun {
                status,
                cases,
                regressions,
            },
        )
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    Ok((StatusCode::CREATED, Json(completed)))
}

#[derive(Debug, Deserialize)]
struct CleanupExecutionSnapshotsRequest {
    now: String,
}

async fn cleanup_execution_snapshots(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    Json(request): Json<CleanupExecutionSnapshotsRequest>,
) -> Result<Json<Vec<Uuid>>, CanonicalApiError> {
    chrono::DateTime::parse_from_rfc3339(&request.now).map_err(|_| {
        CanonicalApiError(StoreError::InvalidDocument(
            "now must be an RFC 3339 timestamp".into(),
        ))
    })?;
    Ok(Json(
        s.snapshot_store
            .cleanup_expired_snapshots(ws, &request.now)
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
struct StartLocalRunRequest {
    entrypoint_id: Option<Uuid>,
    build_id: Option<Uuid>,
    #[serde(default)]
    mode: LocalRunMode,
    /// Token ceiling for this run. Left out, the run takes the entrypoint's
    /// invocation budget, and has no ceiling when that is unset too.
    max_tokens: Option<u64>,
    /// Controls for the deterministic fixture. Ignored by a live run.
    #[serde(default)]
    scripted: ScriptedRunRequest,
}

/// How the scripted model of a deterministic run behaves. Every field is a
/// fixture control: none of them reaches a live provider.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ScriptedRunRequest {
    model_delay_ms: u64,
    tool_steps: u32,
    tokens_per_call: u32,
    /// One real tool call to make before replying: `{ name, arguments }`.
    tool_call: Option<crate::local_run::ScriptedToolCallOption>,
}

impl StartLocalRunRequest {
    fn deterministic_options(&self) -> Option<crate::local_run::DeterministicRunOptions> {
        (self.mode == LocalRunMode::Deterministic).then(|| {
            crate::local_run::DeterministicRunOptions {
                // Bounded so a request cannot park a worker for hours.
                model_delay_ms: self.scripted.model_delay_ms.min(60_000),
                tool_steps: self.scripted.tool_steps,
                tokens_per_call: self.scripted.tokens_per_call,
                tool_call: self.scripted.tool_call.clone(),
                ..Default::default()
            }
        })
    }
}

#[derive(Debug, Deserialize)]
struct SteerLocalRunRequest {
    text: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum LocalRunMode {
    #[default]
    Live,
    Deterministic,
}

#[derive(Debug, Deserialize)]
struct LocalRunInputRequest {
    text: String,
}

#[derive(Debug, Deserialize, Default)]
struct LocalRunInputQuery {
    /// `false`: answer as soon as the run has taken the message, and let the
    /// turn's progress arrive on the event stream. A browser holds at most six
    /// connections to a host; a request open for a whole turn, beside a page's
    /// event streams, can leave no room for the call that would end that turn,
    /// such as allowing a held tool call.
    #[serde(default = "wait_by_default")]
    wait: bool,
}

fn wait_by_default() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct CancelLocalRunRequest {
    reason: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct LocalRunEventsQuery {
    #[serde(default)]
    after: u64,
}

#[derive(Debug, Deserialize)]
struct StartPreviewSessionRequest {
    build_id: Uuid,
    #[serde(default)]
    environment: crate::preview::PreviewEnvironmentProfile,
    #[serde(default)]
    limits: crate::preview::PreviewLimits,
}

#[derive(Debug, Deserialize)]
struct PreviewTurnRequest {
    text: String,
}

#[derive(Debug, Deserialize)]
struct PreviewInterruptResponseRequest {
    interrupt_id: Uuid,
    response: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct PreviewResumeRequest {
    checkpoint_id: Option<Uuid>,
}

#[derive(Debug, Deserialize)]
struct PreviewCleanupRequest {
    now: String,
}

struct PreviewApiError(crate::preview::PreviewError);

impl IntoResponse for PreviewApiError {
    fn into_response(self) -> Response {
        use crate::preview::PreviewError;
        let status = match &self.0 {
            PreviewError::NotFound => StatusCode::NOT_FOUND,
            PreviewError::Terminal(_) => StatusCode::CONFLICT,
            PreviewError::Quota(_) => StatusCode::TOO_MANY_REQUESTS,
            PreviewError::Entitlement(_) => StatusCode::FORBIDDEN,
            PreviewError::InvalidBuild(_)
            | PreviewError::TargetCapability(_)
            | PreviewError::Policy(_)
            | PreviewError::Input(_)
            | PreviewError::Run(crate::local_run::LocalRunError::MissingBinding { .. })
            | PreviewError::Run(crate::local_run::LocalRunError::ExpiredBindingHandle { .. })
            | PreviewError::Run(crate::local_run::LocalRunError::BindingWorkspaceMismatch {
                ..
            }) => StatusCode::UNPROCESSABLE_ENTITY,
            PreviewError::WorkerUnavailable
            | PreviewError::Run(crate::local_run::LocalRunError::IsolationUnavailable { .. }) => {
                StatusCode::SERVICE_UNAVAILABLE
            }
            PreviewError::Run(crate::local_run::LocalRunError::ArtifactMismatch(_)) => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (
            status,
            Json(serde_json::json!({"error": self.0.to_string()})),
        )
            .into_response()
    }
}

impl From<crate::preview::PreviewError> for PreviewApiError {
    fn from(value: crate::preview::PreviewError) -> Self {
        Self(value)
    }
}

async fn start_preview_session(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    Json(request): Json<StartPreviewSessionRequest>,
) -> Result<(StatusCode, Json<crate::preview::PreviewSessionRecord>), Response> {
    let build = s
        .builds
        .get(ws.id(), request.build_id)
        .await
        .map_err(|_| CanonicalApiError(StoreError::NotFound).into_response())?;
    let snapshot = s
        .snapshot_store
        .get_snapshot(ws, build.snapshot_id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    let record = s
        .previews
        .start(
            ws,
            actor.id(),
            crate::preview::PreviewStartRequest {
                snapshot: &snapshot,
                build: &build,
                environment: request.environment,
                limits: request.limits,
                purpose: crate::preview::PreviewPurpose::Interactive,
            },
        )
        .await
        .map_err(|error| PreviewApiError(error).into_response())?;
    if record.status != crate::preview::PreviewStatus::Failed
        && let Err(error) = s
            .snapshot_store
            .change_active_snapshot_sessions(ws, snapshot.id, 1)
            .await
    {
        let _ = s.previews.stop(ws, record.id).await;
        let _ = s.previews.release_snapshot_pin(ws, record.id).await;
        return Err(CanonicalApiError(error).into_response());
    }
    let status = if record.status == crate::preview::PreviewStatus::Failed {
        StatusCode::UNPROCESSABLE_ENTITY
    } else {
        StatusCode::CREATED
    };
    Ok((status, Json(record)))
}

async fn list_preview_candidates(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(project_id): axum::extract::Path<Uuid>,
) -> Result<Json<Vec<crate::pipeline::PipelineBuildRecord>>, Response> {
    s.revisioned_store
        .load_revisioned(ws, project_id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    let snapshots = s
        .snapshot_store
        .list_snapshots(ws, project_id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    let mut candidates = Vec::new();
    for snapshot in snapshots {
        let builds = s
            .builds
            .list(ws.id(), snapshot.id)
            .await
            .map_err(pipeline_error_response)?;
        candidates.extend(builds.into_iter().filter(|build| {
            build.status == crate::pipeline::PipelineBuildStatus::Succeeded
                && build.evidence.as_ref().is_some_and(|evidence| {
                    evidence.tests_passed && evidence.protocol_smoke.passed()
                })
        }));
    }
    candidates.sort_by(|left, right| right.created_at.cmp(&left.created_at));
    Ok(Json(candidates))
}

async fn get_preview_session(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<Json<crate::preview::PreviewSessionRecord>, PreviewApiError> {
    Ok(Json(s.previews.record(ws, id).await?))
}

async fn send_preview_turn(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    Json(request): Json<PreviewTurnRequest>,
) -> Result<Json<crate::preview::PreviewSessionRecord>, PreviewApiError> {
    let record = s.previews.turn(ws, id, request.text).await?;
    release_terminal_preview_pin(&s, ws, &record).await?;
    Ok(Json(record))
}

async fn cancel_preview_session(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    Json(request): Json<CancelLocalRunRequest>,
) -> Result<Json<crate::preview::PreviewSessionRecord>, PreviewApiError> {
    let record = s.previews.cancel(ws, id, request.reason).await?;
    release_terminal_preview_pin(&s, ws, &record).await?;
    Ok(Json(record))
}

async fn stop_preview_session(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<Json<crate::preview::PreviewSessionRecord>, PreviewApiError> {
    let record = s.previews.stop(ws, id).await?;
    release_terminal_preview_pin(&s, ws, &record).await?;
    Ok(Json(record))
}

async fn respond_preview_interrupt(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    Json(request): Json<PreviewInterruptResponseRequest>,
) -> Result<Json<crate::preview::PreviewSessionRecord>, PreviewApiError> {
    Ok(Json(
        s.previews
            .interrupt_response(ws, id, request.interrupt_id, request.response)
            .await?,
    ))
}

async fn resume_preview_session(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    Json(request): Json<PreviewResumeRequest>,
) -> Result<Json<crate::preview::PreviewSessionRecord>, PreviewApiError> {
    Ok(Json(
        s.previews.resume(ws, id, request.checkpoint_id).await?,
    ))
}

async fn get_preview_state(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<Json<BTreeMap<String, serde_json::Value>>, PreviewApiError> {
    Ok(Json(s.previews.state(ws, id).await?))
}

async fn cleanup_preview_sessions(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    Json(request): Json<PreviewCleanupRequest>,
) -> Result<Json<Vec<Uuid>>, PreviewApiError> {
    let ids = s.previews.cleanup_expired(ws, &request.now).await?;
    for id in &ids {
        let record = s.previews.record(ws, *id).await?;
        release_terminal_preview_pin(&s, ws, &record).await?;
    }
    Ok(Json(ids))
}

async fn release_terminal_preview_pin(
    studio: &Shared,
    workspace: WorkspaceScope,
    record: &crate::preview::PreviewSessionRecord,
) -> Result<(), PreviewApiError> {
    if record.status.terminal()
        && studio
            .previews
            .release_snapshot_pin(workspace, record.id)
            .await?
    {
        studio
            .snapshot_store
            .change_active_snapshot_sessions(workspace, record.snapshot_id, -1)
            .await
            .map_err(|error| {
                PreviewApiError(crate::preview::PreviewError::Store(error.to_string()))
            })?;
    }
    Ok(())
}

async fn stream_preview_events(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    Query(query): Query<LocalRunEventsQuery>,
) -> Result<
    axum::response::Sse<
        impl tokio_stream::Stream<Item = Result<axum::response::sse::Event, std::convert::Infallible>>,
    >,
    PreviewApiError,
> {
    s.previews.record(ws, id).await?;
    let (sender, receiver) = tokio::sync::mpsc::channel(32);
    let previews = s.previews.clone();
    tokio::spawn(async move {
        let mut after = query.after;
        loop {
            let events = match previews.events(ws, id, after).await {
                Ok(events) => events,
                Err(_) => break,
            };
            for target_event in events {
                after = after.max(target_event.sequence);
                let data = match serde_json::to_string(&target_event) {
                    Ok(data) => data,
                    Err(_) => return,
                };
                let kind = target_event_kind_name(&target_event.event);
                let event = axum::response::sse::Event::default()
                    .id(target_event.sequence.to_string())
                    .event(kind)
                    .data(data);
                if sender.send(Ok(event)).await.is_err() {
                    return;
                }
            }
            if previews
                .record(ws, id)
                .await
                .is_ok_and(|record| record.status.terminal())
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    });
    Ok(
        axum::response::Sse::new(tokio_stream::wrappers::ReceiverStream::new(receiver))
            .keep_alive(axum::response::sse::KeepAlive::default()),
    )
}

fn target_event_kind_name(event: &adk_studio_core::TargetEventKind) -> &'static str {
    match event {
        adk_studio_core::TargetEventKind::OutputChunk { .. } => "output_chunk",
        adk_studio_core::TargetEventKind::Thinking { .. } => "thinking",
        adk_studio_core::TargetEventKind::Response { .. } => "response",
        adk_studio_core::TargetEventKind::Interrupt { .. } => "interrupt",
        adk_studio_core::TargetEventKind::Completed => "completed",
        adk_studio_core::TargetEventKind::Cancelled { .. } => "cancelled",
        adk_studio_core::TargetEventKind::Failure { .. } => "failure",
        adk_studio_core::TargetEventKind::Steer(_) => "steer",
        _ => "runtime_event",
    }
}

struct RunApiError(crate::local_run::LocalRunError);

impl IntoResponse for RunApiError {
    fn into_response(self) -> Response {
        use crate::local_run::LocalRunError;
        let technical_message = self.0.to_string();
        let status = match &self.0 {
            LocalRunError::NotFound | LocalRunError::WorkspaceMismatch => StatusCode::NOT_FOUND,
            LocalRunError::ConcurrentTurnRejected
            | LocalRunError::NoActiveTurn
            | LocalRunError::NoHeldToolCall(_)
            | LocalRunError::BudgetExceeded { .. } => StatusCode::CONFLICT,
            LocalRunError::SteerRejected(_) => StatusCode::UNPROCESSABLE_ENTITY,
            LocalRunError::EntrypointMissing(_)
            | LocalRunError::MissingBinding { .. }
            | LocalRunError::BindingConflict { .. }
            | LocalRunError::UnexpectedBinding { .. }
            | LocalRunError::WrongBindingKind { .. }
            | LocalRunError::BindingRequirementMismatch { .. }
            | LocalRunError::BindingWorkspaceMismatch { .. }
            | LocalRunError::ExpiredBindingHandle { .. }
            | LocalRunError::InvalidBindingSource { .. }
            | LocalRunError::IncompatibleBindingSource { .. }
            | LocalRunError::UnexpectedEnvironmentVariable(_)
            | LocalRunError::InvalidEnvironmentVariable(_)
            | LocalRunError::InvalidEndpoint(_)
            | LocalRunError::InvalidInput(_)
            | LocalRunError::ArtifactMismatch(_)
            | LocalRunError::NativeTarget(crate::native_target::NativeTargetError::Unsupported(
                _,
            )) => StatusCode::UNPROCESSABLE_ENTITY,
            LocalRunError::IsolationUnavailable { .. } => StatusCode::SERVICE_UNAVAILABLE,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        let body = match &self.0 {
            LocalRunError::IsolationUnavailable { .. } => serde_json::json!({
                "error": technical_message,
                "code": "run_isolation_unavailable",
            }),
            LocalRunError::MissingBinding { kind, key, .. } => {
                let credential_name = (*kind == adk_studio_core::BindingKind::Credential)
                    .then(|| crate::local_run::environment_variable_for_credential(key));
                serde_json::json!({
                    "error": technical_message,
                    "code": "run_binding_missing",
                    "binding_kind": kind,
                    "binding_key": key,
                    "credential_name": credential_name,
                    "action": credential_name.as_ref().map(|_| serde_json::json!({
                        "kind": "open_credentials_vault",
                        "label": "Open Credentials Vault",
                        "href": "/console/credentials"
                    }))
                })
            }
            LocalRunError::NoHeldToolCall(_) => serde_json::json!({
                "error": technical_message,
                "code": "run_no_held_tool_call",
            }),
            LocalRunError::NoActiveTurn => serde_json::json!({
                "error": technical_message,
                "code": "run_no_active_turn",
            }),
            LocalRunError::SteerRejected(_) => serde_json::json!({
                "error": technical_message,
                "code": "run_steer_rejected",
            }),
            LocalRunError::BudgetExceeded { used, ceiling } => serde_json::json!({
                "error": technical_message,
                "code": "run_token_budget_exceeded",
                "tokens_used": used,
                "max_tokens": ceiling,
            }),
            _ => serde_json::json!({"error": technical_message}),
        };
        (status, Json(body)).into_response()
    }
}

impl From<crate::local_run::LocalRunError> for RunApiError {
    fn from(value: crate::local_run::LocalRunError) -> Self {
        Self(value)
    }
}

async fn start_local_run(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    axum::extract::Path(project_id): axum::extract::Path<Uuid>,
    Json(request): Json<StartLocalRunRequest>,
) -> Result<(StatusCode, Json<crate::local_run::LocalRunRecord>), Response> {
    let loaded = s
        .revisioned_store
        .load_revisioned(ws, project_id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    if request.max_tokens == Some(0) {
        return Err(RunApiError(crate::local_run::LocalRunError::InvalidInput(
            "max_tokens must be at least one token".into(),
        ))
        .into_response());
    }
    if let Some(build_id) = request.build_id {
        return start_run_from_build(&s, ws, actor, project_id, build_id, &request).await;
    }
    if !s.runtime_builds_enabled {
        return Err(pipeline_error_response(
            "run_build_required: build this project first and wait for the Enterprise builder to finish",
        ));
    }
    let entrypoint_id = match request.entrypoint_id {
        Some(entrypoint_id) => entrypoint_id,
        None => {
            let candidates = loaded
                .revision
                .bundle
                .project
                .entrypoints
                .keys()
                .copied()
                .collect::<Vec<_>>();
            match candidates.as_slice() {
                [entrypoint_id] => *entrypoint_id,
                [] => {
                    return Err((
                        StatusCode::UNPROCESSABLE_ENTITY,
                        Json(serde_json::json!({
                            "error": "run_entrypoint_required: project has no entrypoint"
                        })),
                    )
                        .into_response());
                }
                _ => {
                    return Err((
                        StatusCode::UNPROCESSABLE_ENTITY,
                        Json(serde_json::json!({
                            "error": "run_entrypoint_required: select one of the project entrypoints"
                        })),
                    )
                        .into_response());
                }
            }
        }
    };
    let options = adk_studio_core::SnapshotOptions {
        target: adk_studio_core::SnapshotTarget::Native,
        entrypoint_ids: std::collections::BTreeSet::from([entrypoint_id]),
    };
    let packages = s
        .component_package_store
        .list_resolved_component_packages(ws)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    let content = adk_studio_core::resolve_execution_snapshot_with_packages(
        &loaded.revision.bundle.project,
        loaded.revision.revision,
        options,
        &packages,
    )
    .map_err(|error| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({"error": error.to_string()})),
        )
            .into_response()
    })?;
    let snapshot = s
        .snapshot_store
        .create_snapshot(
            ws,
            CreateExecutionSnapshot {
                actor_id: actor.id(),
                retention: SnapshotRetention::Ephemeral,
                expires_at: Some((chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339()),
                idempotency_key: None,
            },
            content,
        )
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    if request.mode == LocalRunMode::Live {
        let manifest = snapshot
            .content
            .entrypoints
            .get(&entrypoint_id)
            .expect("snapshot resolution retained the selected entrypoint");
        s.runs
            .validate_run_bindings(ws, &actor.id().to_string(), manifest)
            .await
            .map_err(|error| RunApiError(error).into_response())?;
    }
    let build_id = Uuid::now_v7();
    let worker_request = crate::pipeline::BuildWorkerRequest {
        operation_id: build_id,
        workspace_id: ws.id(),
        snapshot_artifact_id: snapshot.artifact_id,
        snapshot_checksum: snapshot.snapshot_checksum.clone(),
        entrypoint_id,
        emitter: crate::pipeline::EmitterKind::NativeRust,
        output_prefix: format!("studio-builds/{build_id}"),
    };
    let strategy = s
        .revisioned_store
        .load_pipeline_strategy(ws, project_id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?
        .strategy;
    let mut build = crate::pipeline::PipelineBuildRecord {
        id: build_id,
        workspace_id: ws.id(),
        snapshot_id: snapshot.id,
        snapshot_checksum: snapshot.snapshot_checksum.clone(),
        entrypoint_id,
        effective_pipeline: crate::pipeline::EffectivePipeline {
            emitter: crate::pipeline::EmitterKind::NativeRust,
            build_executor: crate::pipeline::BuildExecutor::Local,
            run_location: crate::pipeline::RunLocation::Local,
            deployment_controller: strategy.deployment_controller,
        },
        status: crate::pipeline::PipelineBuildStatus::Building,
        worker_request: Some(worker_request),
        evidence: None,
        output_artifact_id: None,
        external_verification: None,
        created_by: actor.id(),
        created_at: chrono::Utc::now().to_rfc3339(),
        finished_at: None,
    };
    s.builds
        .record(build.clone())
        .await
        .map_err(pipeline_error_response)?;
    let launch = match s
        .build_worker
        .launch(
            build
                .worker_request
                .as_ref()
                .expect("Simple Run build records its worker request"),
            &snapshot,
        )
        .await
    {
        Ok(worker) => worker,
        Err(error) => {
            build.status = crate::pipeline::PipelineBuildStatus::Failed;
            build.finished_at = Some(chrono::Utc::now().to_rfc3339());
            let _ = s.builds.replace(build).await;
            return Err(pipeline_error_response(error));
        }
    };
    let crate::pipeline::BuildWorkerLaunch::Completed(worker) = launch else {
        return Err(pipeline_error_response(
            "run_build_queued: the Enterprise build is still processing",
        ));
    };
    // The worker's files must reproduce the worker's evidence before either
    // is persisted or run.
    let native_binary =
        match crate::pipeline::verified_output_files(&worker.evidence, &worker.output_files_base64)
        {
            Ok(mut files) => files.remove(crate::pipeline::NATIVE_EXECUTABLE_PATH),
            Err(error) => {
                build.status = crate::pipeline::PipelineBuildStatus::Failed;
                build.finished_at = Some(chrono::Utc::now().to_rfc3339());
                let _ = s.builds.replace(build).await;
                return Err(pipeline_error_response(error));
            }
        };
    let artifact_id = match s
        .builds
        .persist_output_artifact(
            ws.id(),
            build.id,
            &worker.evidence.output.checksum_sha256,
            &worker.output_files_base64,
        )
        .await
    {
        Ok(artifact_id) => artifact_id,
        Err(error) => {
            build.status = crate::pipeline::PipelineBuildStatus::Failed;
            build.finished_at = Some(chrono::Utc::now().to_rfc3339());
            let _ = s.builds.replace(build).await;
            return Err(pipeline_error_response(error));
        }
    };
    build.status = crate::pipeline::PipelineBuildStatus::Succeeded;
    build.output_artifact_id = Some(artifact_id);
    build.evidence = Some(worker.evidence);
    build.finished_at = Some(chrono::Utc::now().to_rfc3339());
    s.builds
        .replace(build.clone())
        .await
        .map_err(pipeline_error_response)?;
    let record = s
        .runs
        .start_pipeline_build_with_options(
            ws,
            actor.id().to_string(),
            &snapshot,
            &build,
            request.deterministic_options(),
            native_binary,
        )
        .await
        .map_err(|error| RunApiError(error).into_response())?;
    if let Err(error) = s
        .snapshot_store
        .change_active_snapshot_sessions(ws, snapshot.id, 1)
        .await
    {
        let _ = s.runs.stop(ws, record.id).await;
        return Err(CanonicalApiError(error).into_response());
    }
    let record = apply_run_ceiling(&s, ws, record, request.max_tokens).await?;
    Ok((StatusCode::CREATED, Json(record)))
}

/// Tokens a run may spend in total when the request names no ceiling.
/// Generous on purpose: it exists to stop a runaway loop, not a conversation.
pub const DEFAULT_RUN_BUDGET: u64 = 200_000;
/// Overrides [`DEFAULT_RUN_BUDGET`]. `0` or `none` means no ceiling.
pub const RUN_BUDGET_ENV: &str = "ADK_STUDIO_RUN_BUDGET";

fn default_run_budget(configured: Option<&str>) -> Option<u64> {
    match configured.map(str::trim) {
        None | Some("") => Some(DEFAULT_RUN_BUDGET),
        Some("0") | Some("none") | Some("off") => None,
        Some(value) => Some(value.parse().unwrap_or(DEFAULT_RUN_BUDGET)),
    }
}

/// Give a run that has just started its token ceiling: the one the request
/// asked for, or else the host default.
///
/// The entrypoint's authored `invocation.max_tokens` is deliberately not used
/// here. That number limits one model call; a run is many calls, and a chat
/// that stopped after a few turns for reaching it would be a bug to its user.
async fn apply_run_ceiling(
    s: &Shared,
    ws: WorkspaceScope,
    record: crate::local_run::LocalRunRecord,
    requested: Option<u64>,
) -> Result<crate::local_run::LocalRunRecord, Response> {
    let configured = std::env::var(RUN_BUDGET_ENV).ok();
    let Some(ceiling) = requested.or_else(|| default_run_budget(configured.as_deref())) else {
        return Ok(record);
    };
    s.runs
        .set_token_ceiling(ws, record.id, Some(ceiling))
        .await
        .map_err(|error| RunApiError(error).into_response())
}

#[cfg(test)]
mod run_budget_tests {
    use super::{DEFAULT_RUN_BUDGET, default_run_budget};

    #[test]
    fn the_default_applies_unless_the_host_says_otherwise() {
        assert_eq!(default_run_budget(None), Some(DEFAULT_RUN_BUDGET));
        assert_eq!(default_run_budget(Some("")), Some(DEFAULT_RUN_BUDGET));
        assert_eq!(default_run_budget(Some("50000")), Some(50_000));
        assert_eq!(default_run_budget(Some("none")), None);
        assert_eq!(default_run_budget(Some("0")), None);
        assert_eq!(default_run_budget(Some("lots")), Some(DEFAULT_RUN_BUDGET));
    }
}

async fn start_run_from_build(
    s: &Shared,
    ws: WorkspaceScope,
    actor: ActorId,
    project_id: Uuid,
    build_id: Uuid,
    request: &StartLocalRunRequest,
) -> Result<(StatusCode, Json<crate::local_run::LocalRunRecord>), Response> {
    let mode = request.mode;
    let build = s
        .builds
        .get(ws.id(), build_id)
        .await
        .map_err(pipeline_error_response)?;
    let build = reconcile_pipeline_build(s, build)
        .await
        .map_err(pipeline_error_response)?;
    if build.status != crate::pipeline::PipelineBuildStatus::Succeeded {
        return Err(pipeline_error_response(
            "run_build_not_ready: the Enterprise build has not finished yet",
        ));
    }
    let snapshot = s
        .snapshot_store
        .get_snapshot(ws, build.snapshot_id)
        .await
        .map_err(|error| CanonicalApiError(error).into_response())?;
    if snapshot.project_id != project_id {
        return Err(CanonicalApiError(StoreError::NotFound).into_response());
    }
    let manifest = snapshot
        .content
        .entrypoints
        .get(&build.entrypoint_id)
        .ok_or_else(|| pipeline_error_response("run entrypoint is absent from the snapshot"))?;
    if mode == LocalRunMode::Live {
        s.runs
            .validate_run_bindings(ws, &actor.id().to_string(), manifest)
            .await
            .map_err(|error| RunApiError(error).into_response())?;
    }
    let native_binary = crate::pipeline::load_verified_native_binary(
        s.builds.as_ref(),
        ws.id(),
        &build,
        snapshot.target,
    )
    .await
    .map_err(pipeline_error_response)?;
    let record = s
        .runs
        .start_pipeline_build_with_options(
            ws,
            actor.id().to_string(),
            &snapshot,
            &build,
            request.deterministic_options(),
            native_binary,
        )
        .await
        .map_err(|error| RunApiError(error).into_response())?;
    if let Err(error) = s
        .snapshot_store
        .change_active_snapshot_sessions(ws, snapshot.id, 1)
        .await
    {
        let _ = s.runs.stop(ws, record.id).await;
        return Err(CanonicalApiError(error).into_response());
    }
    let record = apply_run_ceiling(s, ws, record, request.max_tokens).await?;
    Ok((StatusCode::CREATED, Json(record)))
}

/// Every run this host holds for the caller's workspace, newest first.
async fn list_local_runs(
    State(s): State<Shared>,
    Scope(ws): Scope,
) -> Json<Vec<crate::local_run::LocalRunSummary>> {
    let mut runs = s.runs.list(ws).await;
    // A run read back from history knows its entrypoint by id only. Name it
    // from the project as it is now; one deleted since keeps its key.
    let mut projects = std::collections::HashMap::new();
    for run in runs.iter_mut().filter(|run| run.entrypoint_name.is_empty()) {
        if let std::collections::hash_map::Entry::Vacant(slot) = projects.entry(run.project_id) {
            slot.insert(s.revisioned_store.load_revisioned(ws, run.project_id).await.ok());
        }
        run.entrypoint_name = projects
            .get(&run.project_id)
            .and_then(Option::as_ref)
            .and_then(|loaded| loaded.revision.bundle.project.entrypoints.get(&run.entrypoint_id))
            .map(|entrypoint| entrypoint.name.clone())
            .unwrap_or_else(|| "Entrypoint".into());
    }
    Json(runs)
}

/// What the person sent to a run, for a transcript read back after a reload
/// or a restart.
async fn list_local_run_inputs(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(run_id): axum::extract::Path<Uuid>,
) -> Result<Json<Vec<crate::local_run::RunInput>>, RunApiError> {
    Ok(Json(s.runs.inputs(ws, run_id).await?))
}

/// Clear the finished runs from the list. A finished run whose worker is
/// still alive is stopped first, so nothing is left running unlisted.
async fn clear_finished_local_runs(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
) -> Json<serde_json::Value> {
    use crate::local_run::LocalRunStatus;
    for run in s.runs.list(ws).await {
        if !matches!(
            run.status,
            LocalRunStatus::Completed | LocalRunStatus::Cancelled
        ) || run.pending_interrupt
        {
            continue;
        }
        let Ok(before) = s.runs.record(ws, run.id).await else {
            continue;
        };
        if s.runs.stop(ws, run.id).await.is_ok() {
            let _ = s
                .snapshot_store
                .change_active_snapshot_sessions(ws, before.snapshot_id, -1)
                .await;
        }
    }
    let cleared = s.runs.clear_finished(ws).await;
    Json(serde_json::json!({"cleared": cleared}))
}

async fn steer_local_run(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path(run_id): axum::extract::Path<Uuid>,
    Json(request): Json<SteerLocalRunRequest>,
) -> Result<Json<crate::local_run::LocalSteerReceipt>, RunApiError> {
    Ok(Json(s.runs.steer(ws, run_id, request.text).await?))
}

#[derive(Debug, Deserialize)]
struct ToolDecisionRequest {
    call_id: String,
    allow: bool,
    #[serde(default)]
    reason: Option<String>,
}

/// The tool calls a run is holding for a person.
async fn list_held_tool_calls(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(run_id): axum::extract::Path<Uuid>,
) -> Result<Json<Vec<crate::local_run::HeldToolCall>>, RunApiError> {
    Ok(Json(s.runs.held_tool_calls(ws, run_id).await?))
}

/// Allow or deny one held tool call. The turn carries on by itself.
async fn decide_held_tool_call(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path(run_id): axum::extract::Path<Uuid>,
    Json(request): Json<ToolDecisionRequest>,
) -> Result<Json<crate::local_run::ToolDecisionReceipt>, RunApiError> {
    Ok(Json(
        s.runs
            .decide_tool_call(ws, run_id, request.call_id, request.allow, request.reason)
            .await?,
    ))
}

async fn get_local_run(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(run_id): axum::extract::Path<Uuid>,
) -> Result<Json<crate::local_run::LocalRunRecord>, RunApiError> {
    Ok(Json(s.runs.record(ws, run_id).await?))
}

/// Send a form the run's agent drew. The values are checked against the form
/// as drawn; the run's next turn carries the call its button asks for.
async fn send_local_run_form(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path(run_id): axum::extract::Path<Uuid>,
    Json(request): Json<crate::drawn::FormSend>,
) -> Result<Json<serde_json::Value>, Response> {
    match crate::drawn::send_form(&s.runs, ws, run_id, &request).await {
        Ok((sent, record)) => Ok(Json(serde_json::json!({ "sent": sent, "run": record }))),
        Err(crate::drawn::FormError::Invalid(message)) => Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({ "error": message, "code": "run_form_invalid" })),
        )
            .into_response()),
        Err(crate::drawn::FormError::Run(error)) => Err(RunApiError(error).into_response()),
    }
}

async fn send_local_run_input(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path(run_id): axum::extract::Path<Uuid>,
    Query(query): Query<LocalRunInputQuery>,
    Json(request): Json<LocalRunInputRequest>,
) -> Result<(StatusCode, Json<crate::local_run::LocalRunRecord>), RunApiError> {
    if request.text.trim().is_empty() {
        return Err(RunApiError(crate::local_run::LocalRunError::InvalidInput(
            "enter a message".into(),
        )));
    }
    if query.wait {
        return Ok((StatusCode::OK, Json(s.runs.input(ws, run_id, request.text).await?)));
    }
    let mut record = s.runs.accept_input(ws, run_id).await?;
    let runs = s.runs.clone();
    tokio::spawn(async move {
        // What goes wrong from here is a `failure` event on the run's stream.
        let _ = runs.input(ws, run_id, request.text).await;
    });
    record.status = crate::local_run::LocalRunStatus::Running;
    Ok((StatusCode::ACCEPTED, Json(record)))
}

async fn cancel_local_run(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path(run_id): axum::extract::Path<Uuid>,
    Json(request): Json<CancelLocalRunRequest>,
) -> Result<Json<crate::local_run::LocalRunRecord>, RunApiError> {
    Ok(Json(s.runs.cancel(ws, run_id, request.reason).await?))
}

async fn stop_local_run(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path(run_id): axum::extract::Path<Uuid>,
) -> Result<Json<crate::local_run::LocalRunRecord>, RunApiError> {
    let before = s.runs.record(ws, run_id).await?;
    let stopped = s.runs.stop(ws, run_id).await?;
    if before.status != crate::local_run::LocalRunStatus::Stopped {
        s.snapshot_store
            .change_active_snapshot_sessions(ws, before.snapshot_id, -1)
            .await
            .map_err(|error| {
                RunApiError(crate::local_run::LocalRunError::Worker(error.to_string()))
            })?;
    }
    Ok(Json(stopped))
}

async fn get_local_run_state(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(run_id): axum::extract::Path<Uuid>,
) -> Result<Json<BTreeMap<String, serde_json::Value>>, RunApiError> {
    Ok(Json(s.runs.state(ws, run_id).await?))
}

async fn respond_local_run_interrupt(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path(run_id): axum::extract::Path<Uuid>,
    Json(request): Json<PreviewInterruptResponseRequest>,
) -> Result<Json<crate::local_run::LocalRunRecord>, RunApiError> {
    Ok(Json(
        s.runs
            .interrupt_response(ws, run_id, request.interrupt_id, request.response)
            .await?,
    ))
}

async fn resume_local_run(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(_actor): Actor,
    axum::extract::Path(run_id): axum::extract::Path<Uuid>,
    Json(request): Json<PreviewResumeRequest>,
) -> Result<Json<crate::local_run::LocalRunRecord>, RunApiError> {
    Ok(Json(
        s.runs.resume(ws, run_id, request.checkpoint_id).await?,
    ))
}

async fn stream_local_run_events(
    State(s): State<Shared>,
    Scope(ws): Scope,
    axum::extract::Path(run_id): axum::extract::Path<Uuid>,
    Query(query): Query<LocalRunEventsQuery>,
) -> Result<
    axum::response::Sse<
        impl tokio_stream::Stream<Item = Result<axum::response::sse::Event, std::convert::Infallible>>,
    >,
    RunApiError,
> {
    s.runs.record(ws, run_id).await?;
    let (sender, receiver) = tokio::sync::mpsc::channel(32);
    let runs = s.runs.clone();
    tokio::spawn(async move {
        let mut after = query.after;
        loop {
            let events = match runs.events(ws, run_id, after).await {
                Ok(events) => events,
                Err(_) => break,
            };
            for target_event in events {
                after = after.max(target_event.sequence);
                let kind = target_event_kind_name(&target_event.event);
                let data = match serde_json::to_string(&target_event) {
                    Ok(data) => data,
                    Err(_) => break,
                };
                let event = axum::response::sse::Event::default()
                    .id(target_event.sequence.to_string())
                    .event(kind)
                    .data(data);
                if sender.send(Ok(event)).await.is_err() {
                    return;
                }
            }
            let terminal = matches!(
                runs.record(ws, run_id).await.map(|record| record.status),
                Ok(crate::local_run::LocalRunStatus::Stopped
                    | crate::local_run::LocalRunStatus::Failed)
            );
            if terminal {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    });
    Ok(
        axum::response::Sse::new(tokio_stream::wrappers::ReceiverStream::new(receiver))
            .keep_alive(axum::response::sse::KeepAlive::default()),
    )
}

/// The workspace's saved projects, newest first, each with its workflows — one
/// call is enough to populate both the recent list and the "team from existing
/// workflows" picker. Requirements 10.2 and 1.6.
async fn list_projects(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Query(page): Query<PageRequest>,
) -> Result<Json<Page<crate::store::ProjectSummary>>, ApiError> {
    Ok(Json(s.store.list(ws, &page).await?))
}

async fn get_project(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Query(r): Query<ProjectRef>,
) -> Result<Json<ProjectSchema>, ApiError> {
    Ok(Json(current(&s, ws, r.project).await?))
}

/// The write the canvas already performs on every change. Requirement 10.3:
/// there is no Save button because this is the save.
async fn put_project(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Query(r): Query<ProjectRef>,
    Json(p): Json<ProjectSchema>,
) -> Result<Json<ProjectSchema>, ApiError> {
    s.store.save(ws, r.project, &p).await?;
    Ok(Json(p))
}

async fn delete_project(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Query(r): Query<ProjectRef>,
) -> Result<StatusCode, ApiError> {
    s.store.delete(ws, r.project).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// What the New project screen posts. One request creates the project whatever
/// the start was, so the six choices are not six code paths. Requirement 1.1.
#[derive(Deserialize)]
struct NewProject {
    name: String,
    start: Start,
    /// Read only for `TeamFrom`.
    #[serde(default)]
    sources: Vec<WorkflowRef>,
}

/// A created project, with the plane to open it on.
#[derive(Serialize)]
struct Created {
    id: Uuid,
    project: ProjectSchema,
    opens: Opens,
}

async fn new_project(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    Json(req): Json<NewProject>,
) -> Result<Json<Created>, ApiError> {
    // Resolve the chosen workflows before building, so `for_start` stays pure
    // and a missing source is reported as such rather than silently dropped.
    let mut sources = Vec::new();
    for r in &req.sources {
        let from = current(&s, ws, r.project).await?;
        let workflow = from.workflows.get(&r.key).cloned().ok_or_else(|| {
            ApiError(
                StatusCode::BAD_REQUEST,
                format!("`{}` has no workflow `{}`", from.name, r.key),
            )
        })?;
        sources.push(start::SourceWorkflow {
            project_name: from.name.clone(),
            key: r.key.clone(),
            workflow,
        });
    }

    let (p, opens) = start::for_start(&req.name, req.start, &sources)
        .map_err(|e| ApiError(StatusCode::BAD_REQUEST, e.to_string()))?;
    // `create` refuses a duplicate name, so the collision surfaces before the
    // canvas opens rather than on the first save. Requirement 1.4.
    let id = s.store.create(ws, actor.id(), &p).await?;
    Ok(Json(Created {
        id,
        project: p,
        opens,
    }))
}

/// Import a v1/v2 project. The UI never has to know the old shape — and this is
/// the only crossing between v2's filesystem projects and v3's.
async fn import_project(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    body: String,
) -> Result<Json<Created>, ApiError> {
    let p =
        migrate::migrate(&body).map_err(|e| ApiError(StatusCode::BAD_REQUEST, e.to_string()))?;
    let opens = Opens::Workflow(p.primary_workflow().unwrap_or("main").to_string());
    let id = s.store.create(ws, actor.id(), &p).await?;
    Ok(Json(Created {
        id,
        project: p,
        opens,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum PreviewSourceKind {
    V1,
    StudioNext,
}

#[derive(Deserialize)]
struct PreviewImportRequest {
    source_kind: PreviewSourceKind,
    document: serde_json::Value,
    #[serde(default)]
    archive_source: bool,
}

/// Produce a canonical migration document and field-level report without
/// calling the project store. Blockers are data in the report, not a partial
/// write followed by an error.
async fn import_preview(
    Scope(_ws): Scope,
    Json(request): Json<PreviewImportRequest>,
) -> Result<Json<adk_studio_core::ImportPreview>, ApiError> {
    let source = serde_json::to_string(&request.document)
        .map_err(|error| ApiError(StatusCode::BAD_REQUEST, error.to_string()))?;
    let options = adk_studio_core::ImportOptions {
        archive_source: request.archive_source,
    };
    let preview = match request.source_kind {
        PreviewSourceKind::V1 => adk_studio_core::preview_v1(&source, &options),
        PreviewSourceKind::StudioNext => adk_studio_core::preview_studio_next(&source, &options),
    }
    .map_err(|error| ApiError(StatusCode::BAD_REQUEST, error.to_string()))?;
    Ok(Json(preview))
}

/// Findings, shaped for direct rendering: the UI marks a node, fills an
/// inspector section and counts a chip from this one list.
#[derive(Serialize)]
struct FindingOut {
    code: &'static str,
    severity: &'static str,
    message: String,
    workflow: Option<String>,
    node: Option<String>,
    member: Option<String>,
    edge: Option<usize>,
}

async fn run_check(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Query(r): Query<ProjectRef>,
) -> Result<Json<Vec<FindingOut>>, ApiError> {
    let p = current(&s, ws, r.project).await?;
    Ok(Json(
        check::check(&p)
            .into_iter()
            .map(|f| {
                let (workflow, node, member, edge) = match f.anchor {
                    check::Anchor::Project => (None, None, None, None),
                    check::Anchor::Node { workflow, node } => {
                        (Some(workflow), Some(node), None, None)
                    }
                    check::Anchor::Member(m) => (None, None, Some(m), None),
                    check::Anchor::Edge(i) => (None, None, None, Some(i)),
                };
                FindingOut {
                    code: f.code,
                    severity: match f.severity {
                        check::Severity::Error => "error",
                        check::Severity::Warning => "warning",
                    },
                    message: f.message,
                    workflow,
                    node,
                    member,
                    edge,
                }
            })
            .collect(),
    ))
}

#[derive(Serialize)]
struct EstimateOut {
    input: usize,
    output: usize,
    /// Absent when any model is unpriced — never a partial total.
    cost: Option<f64>,
    cost_label: String,
    unpriced: Vec<String>,
    remote_calls: Vec<String>,
    agents: Vec<AgentOut>,
}

#[derive(Serialize)]
struct AgentOut {
    node: String,
    model: String,
    input: usize,
    output: usize,
    cost: Option<f64>,
}

async fn run_estimate(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Query(r): Query<ProjectRef>,
) -> Result<Json<EstimateOut>, ApiError> {
    let p = current(&s, ws, r.project).await?;
    let e = metering::estimate(&p);
    Ok(Json(EstimateOut {
        input: e.input,
        output: e.output,
        cost: e.cost,
        cost_label: e.cost_label(),
        unpriced: e.unpriced,
        remote_calls: e.remote_calls,
        agents: e
            .agents
            .into_iter()
            .map(|a| AgentOut {
                node: a.node,
                model: a.model,
                input: a.input,
                output: a.output,
                cost: a.cost,
            })
            .collect(),
    }))
}

#[derive(Serialize)]
struct RunOut {
    summary: String,
    passed: usize,
    total: usize,
    unrunnable: Vec<String>,
    regressions: Vec<RegressionOut>,
    outcomes: Vec<OutcomeOut>,
    has_baseline: bool,
}

#[derive(Serialize)]
struct RegressionOut {
    metric_name: &'static str,
    case_id: String,
    baseline_value: f64,
    current_value: f64,
    delta: f64,
}

#[derive(Serialize)]
struct OutcomeOut {
    id: String,
    trajectory: f64,
    similarity: f64,
    passed: bool,
    unreachable_tools: Vec<String>,
}

async fn run_cases(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Query(r): Query<ProjectRef>,
) -> Result<Json<RunOut>, ApiError> {
    let p = current(&s, ws, r.project).await?;
    let outcomes = eval::score_all(&p);
    let base = s
        .evaluation_store
        .legacy_evaluation_baseline(ws, r.project)
        .await?;
    let v = eval::compare(&outcomes, base.as_ref());
    Ok(Json(RunOut {
        summary: v.summary(),
        passed: v.passed,
        total: v.total,
        unrunnable: v.unrunnable,
        regressions: v
            .regressions
            .into_iter()
            .map(|r| RegressionOut {
                metric_name: r.metric_name,
                case_id: r.case_id,
                baseline_value: r.baseline_value,
                current_value: r.current_value,
                delta: r.delta,
            })
            .collect(),
        outcomes: outcomes
            .into_iter()
            .map(|o| OutcomeOut {
                id: o.id,
                trajectory: o.trajectory,
                similarity: o.similarity,
                passed: o.passed,
                unreachable_tools: o.unreachable_tools,
            })
            .collect(),
        has_baseline: base.is_some(),
    }))
}

async fn set_baseline(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Actor(actor): Actor,
    Query(r): Query<ProjectRef>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let p = current(&s, ws, r.project).await?;
    let outcomes = eval::score_all(&p);
    if outcomes.is_empty() {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "there are no cases to set a baseline from".into(),
        ));
    }
    s.evaluation_store
        .append_legacy_evaluation_baseline(
            ws,
            r.project,
            &eval::Baseline::from(&outcomes),
            actor.id(),
        )
        .await?;
    Ok(Json(serde_json::json!({ "cases": outcomes.len() })))
}

#[derive(Serialize)]
struct GenerateOut {
    files: Vec<FileOut>,
}

#[derive(Serialize)]
struct FileOut {
    path: String,
    contents: String,
}

async fn run_generate(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Query(r): Query<ProjectRef>,
) -> Result<Json<GenerateOut>, ApiError> {
    let p = current(&s, ws, r.project).await?;
    // Generation refuses while a design-time error stands, so the message the
    // UI shows is the reason, not a compiler dump.
    let g = codegen::generate(&p)
        .map_err(|e| ApiError(StatusCode::UNPROCESSABLE_ENTITY, e.to_string()))?;
    Ok(Json(GenerateOut {
        files: g
            .files
            .into_iter()
            .map(|(path, contents)| FileOut { path, contents })
            .collect(),
    }))
}

/// Whether this deployment can build a graph project. Read once here so the
/// answer is the same everywhere it is reported.
fn runtime_builds_enabled() -> bool {
    std::env::var("RUNTIME_BUILDS_ENABLED").as_deref() != Ok("false")
}

#[derive(Deserialize)]
struct ScopeQuery {
    /// Absent means the team; a workflow key means that workflow.
    workflow: Option<String>,
}

/// The project as an `.agent.md` document, for the readable view.
async fn document(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Query(r): Query<ProjectRef>,
    Query(q): Query<ScopeQuery>,
) -> Result<String, ApiError> {
    let p = current(&s, ws, r.project).await?;
    Ok(aml::render(&p, q.workflow.as_deref()))
}

#[derive(Serialize)]
struct DestinationOut {
    key: &'static str,
    label: &'static str,
    detail: &'static str,
    /// Empty when the destination is available.
    blockers: Vec<String>,
}

/// Every destination and what stands in the way of each — reported before the
/// attempt rather than after a form is filled in.
async fn publish_preflight(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Query(r): Query<ProjectRef>,
) -> Result<Json<Vec<DestinationOut>>, ApiError> {
    let p = current(&s, ws, r.project).await?;
    let builds = runtime_builds_enabled();
    let all = [
        ("export", publish::Destination::Export),
        ("reusable_node", publish::Destination::ReusableNode),
        ("template", publish::Destination::Template),
        ("deploy", publish::Destination::Deploy),
    ];
    Ok(Json(
        all.into_iter()
            .map(|(key, dest)| DestinationOut {
                key,
                label: dest.label(),
                detail: dest.detail(),
                blockers: publish::preflight(&p, dest, builds)
                    .into_iter()
                    .map(|b| b.reason)
                    .collect(),
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
struct PublishRequest {
    destination: publish::Destination,
}

async fn do_publish(
    State(s): State<Shared>,
    Scope(ws): Scope,
    Query(r): Query<ProjectRef>,
    Json(req): Json<PublishRequest>,
) -> Result<Json<GenerateOut>, ApiError> {
    let p = current(&s, ws, r.project).await?;
    match publish::produce(&p, req.destination, runtime_builds_enabled()) {
        Ok(files) => Ok(Json(GenerateOut {
            files: files
                .into_iter()
                .map(|a| FileOut {
                    path: a.path,
                    contents: a.contents,
                })
                .collect(),
        })),
        Err(blockers) => Err(ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            blockers
                .into_iter()
                .map(|b| b.reason)
                .collect::<Vec<_>>()
                .join("; "),
        )),
    }
}

#[derive(Serialize)]
struct TemplateOut {
    id: String,
    name: String,
    description: String,
    vertical: String,
    category: String,
    maturity: String,
    risk: String,
    capabilities: Vec<String>,
    credentials: Vec<String>,
    services: Vec<String>,
    /// Absent when the template can be used here.
    unavailable: Option<String>,
}

/// Plan capabilities the caller holds, attached to each request by the hosting
/// surface: the platform resolves them from the tenant's plan, the standalone
/// binary from `STUDIO_NEXT_CAPABILITIES`. A request that carries none holds
/// none, so a template that needs a capability is reported unavailable rather
/// than opened.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantedCapabilities(Vec<String>);

impl GrantedCapabilities {
    /// The given capability names, trimmed, deduplicated and sorted.
    pub fn new<I, S>(capabilities: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut names: Vec<String> = capabilities
            .into_iter()
            .map(|capability| {
                let capability: String = capability.into();
                capability.trim().to_owned()
            })
            .filter(|capability| !capability.is_empty())
            .collect();
        names.sort();
        names.dedup();
        Self(names)
    }

    /// The standalone developer binary's grant: `STUDIO_NEXT_CAPABILITIES`,
    /// comma separated. Never consulted when Studio is mounted in the platform.
    pub fn from_env() -> Self {
        Self::parse(&std::env::var("STUDIO_NEXT_CAPABILITIES").unwrap_or_default())
    }

    /// A comma-separated list of capability names.
    fn parse(list: &str) -> Self {
        Self::new(list.split(','))
    }

    /// The granted capability names.
    pub fn as_slice(&self) -> &[String] {
        &self.0
    }
}

impl<S: Send + Sync> FromRequestParts<S> for GrantedCapabilities {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(parts
            .extensions
            .get::<GrantedCapabilities>()
            .cloned()
            .unwrap_or_default())
    }
}

/// One catalog entry as the UI lists it, already told whether it can be used
/// with the `granted` capabilities.
fn template_out(t: template::Template, granted: &[String]) -> TemplateOut {
    TemplateOut {
        unavailable: t.unavailable(granted),
        id: t.id,
        name: t.name,
        description: t.description,
        vertical: t.vertical,
        category: t.category,
        maturity: format!("{:?}", t.maturity).to_lowercase(),
        risk: format!("{:?}", t.risk).to_lowercase(),
        capabilities: t.needs.capabilities,
        credentials: t.needs.credentials,
        services: t.needs.services,
    }
}

/// The catalog, with each entry already told whether it can be used here — so a
/// template is never opened only to fail.
async fn templates(granted: GrantedCapabilities) -> Json<Vec<TemplateOut>> {
    Json(
        template::builtin()
            .into_iter()
            .map(|t| template_out(t, granted.as_slice()))
            .collect(),
    )
}

/// A template start still names the project, so it is not the one path that
/// produces an "untitled". Requirement 1.4.
#[derive(Deserialize)]
struct OpenTemplate {
    name: String,
}

async fn open_template(
    State(s): State<Shared>,
    Scope(ws): Scope,
    granted: GrantedCapabilities,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(req): Json<OpenTemplate>,
) -> Result<Json<Created>, ApiError> {
    let t = template::builtin()
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no template `{id}`")))?;
    if let Some(why) = t.unavailable(granted.as_slice()) {
        return Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY, why));
    }
    let mut p = t.project.expect("availability implies a graph");
    let name = req.name.trim();
    if name.is_empty() {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "a project needs a name".into(),
        ));
    }
    p.name = name.to_string();
    p.team.label = name.to_string();
    // The template decides the plane: a template that ships a team opens there.
    let opens = if p.team.is_trivial() {
        Opens::Workflow(p.primary_workflow().unwrap_or("main").to_string())
    } else {
        Opens::Team
    };
    let id = s.store.create(ws, Uuid::nil(), &p).await?;
    Ok(Json(Created {
        id,
        project: p,
        opens,
    }))
}

#[cfg(test)]
mod external_build_tests {
    use super::*;

    #[test]
    fn a_challenge_nonce_carries_its_binding_and_refuses_other_forms() {
        let binding = ExternalBuildBinding {
            project_id: Uuid::from_u128(1),
            project_revision: 7,
            entrypoint_id: Uuid::from_u128(2),
        };
        let nonce = binding.nonce();
        assert_eq!(ExternalBuildBinding::from_nonce(&nonce), Some(binding));
        assert_ne!(
            binding.nonce(),
            nonce,
            "every challenge gets fresh randomness"
        );
        assert_eq!(
            ExternalBuildBinding::from_nonce(&"ab".repeat(32)),
            None,
            "challenges issued before binding cannot be registered"
        );
        assert_eq!(
            ExternalBuildBinding::from_nonce(&format!("{nonce}:extra")),
            None
        );
    }
}

#[cfg(test)]
mod capability_tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    #[test]
    fn a_capability_list_is_trimmed_deduplicated_and_sorted() {
        assert_eq!(
            GrantedCapabilities::parse(" managed_agents, ,custom_code,managed_agents").as_slice(),
            ["custom_code", "managed_agents"]
        );
        assert!(GrantedCapabilities::parse("").as_slice().is_empty());
        assert_eq!(
            GrantedCapabilities::new(["custom_code"]),
            GrantedCapabilities::parse("custom_code")
        );
    }

    /// The catalog's verdict follows the caller's grant, not the process.
    #[test]
    fn a_template_that_needs_a_capability_is_usable_only_with_it() {
        let mut needs_code = template::builtin()
            .into_iter()
            .find(|t| t.id == "guardrailed_intake")
            .expect("a usable built-in template");
        assert_eq!(needs_code.unavailable(&[]), None);
        needs_code.needs.capabilities = vec!["custom_code".into()];

        let denied = template_out(
            needs_code.clone(),
            GrantedCapabilities::default().as_slice(),
        );
        assert_eq!(
            denied.unavailable.as_deref(),
            Some("your plan does not include: custom_code")
        );
        let granted = template_out(
            needs_code,
            GrantedCapabilities::new(["custom_code"]).as_slice(),
        );
        assert_eq!(granted.unavailable, None);
    }

    /// Handlers read what the host attached; a request with nothing attached
    /// holds no capability.
    #[tokio::test]
    async fn the_extractor_reads_the_attached_grant_and_defaults_to_none() {
        async fn show(granted: GrantedCapabilities) -> String {
            granted.as_slice().join(",")
        }
        let read = |app: Router| async move {
            let response = app
                .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
                .await
                .unwrap();
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            String::from_utf8(bytes.to_vec()).unwrap()
        };

        let attached =
            Router::new()
                .route("/", get(show))
                .layer(axum::Extension(GrantedCapabilities::new([
                    "custom_code",
                    "visual_builder",
                ])));
        assert_eq!(read(attached).await, "custom_code,visual_builder");
        assert_eq!(read(Router::new().route("/", get(show))).await, "");
    }
}
