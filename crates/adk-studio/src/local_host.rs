//! The local Studio host: one process, one workspace directory.
//!
//! This is what `adk-studio serve` runs. It serves the same API the
//! Enterprise platform mounts, backed by project files instead of a database,
//! and adds the few routes that only make sense when projects are files: where
//! the workspace is, and a stream of changes made on disk.
//!
//! The server is for the person at this machine. It binds to loopback by
//! default and refuses requests whose `Host` is not a loopback name, so a web
//! page cannot reach it by pointing a hostname at 127.0.0.1.

use crate::server::{self, GrantedCapabilities, Shared, Studio};
use crate::store::{ActorId, MemoryStore, WorkspaceScope};
use crate::workspace_store::{DiskChange, DiskProblem, FileStore};
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use uuid::Uuid;

/// Built UI, embedded so the binary is the whole product.
#[derive(rust_embed::RustEmbed)]
#[folder = "$OUT_DIR/ui"]
struct EmbeddedUi;

/// A Studio over one workspace directory.
#[derive(Clone)]
pub struct LocalHost {
    pub studio: Shared,
    pub files: Arc<FileStore>,
    pub builder: Arc<crate::builder::BuilderManager>,
    /// When the workspace's agents run on their own (`.studio/schedules.json`).
    pub schedules: Arc<crate::schedules::WorkspaceSchedules>,
}

impl LocalHost {
    /// Open `dir` as the workspace, loading every project file in it, and
    /// start watching for changes made outside the API.
    pub async fn open(dir: impl Into<PathBuf>) -> std::io::Result<Self> {
        let memory = Arc::new(MemoryStore::new());
        let files = Arc::new(FileStore::open(dir, memory.clone()).await?);
        let mut studio = Studio::new(memory.clone());
        // Projects go through the files; snapshots, evaluation evidence and
        // packages stay in the session store the file store writes into.
        studio.revisioned_store = files.clone();
        // Runs and test results are kept in the workspace's local state, so a
        // restart does not lose them. See `run_history` and `test_history`.
        studio.evaluation_store = Arc::new(crate::test_history::WorkspaceTestHistory::open(
            memory.clone(),
            &files.state_dir(),
            crate::store::WorkspaceScope::local(),
        ));
        studio.use_runs(Arc::new(crate::local_run::LocalRunManager::with_adapters(
            Arc::new(crate::local_run::LocalEnvironmentBindingResolver),
            Arc::new(crate::run_history::WorkspaceRunHistory::new(
                &files.state_dir(),
                crate::run_history::Capture::from_environment(),
            )),
        )));
        files.watch();
        crate::housekeeping::sweep_in_background();
        // Builder conversations are kept with the workspace, like runs.
        let builder = Arc::new(crate::builder::BuilderManager::with_history(
            files.state_dir().join("builder"),
        ));
        let schedules = Arc::new(crate::schedules::WorkspaceSchedules::new(&files.state_dir()));
        Ok(Self {
            studio: Arc::new(studio),
            files,
            builder,
            schedules,
        })
    }

    /// The full local application: API, workspace routes and the UI.
    pub fn router(&self) -> Router {
        let scope = Extension(WorkspaceScope::local());
        let actor = Extension(ActorId::local());
        let compatibility = server::routes(self.studio.clone())
            .layer(scope)
            .layer(actor)
            .layer(Extension(GrantedCapabilities::from_env()));
        let canonical = server::canonical_routes(self.studio.clone())
            .merge(workspace_routes(self.clone()))
            .layer(scope)
            .layer(actor);
        Router::new()
            .nest(server::MOUNT_PREFIX, compatibility)
            .nest(server::CANONICAL_MOUNT_PREFIX, canonical)
            .route("/api/v1/environments", get(local_environments))
            .fallback(serve_ui)
            .layer(axum::middleware::from_fn(loopback_host_only))
    }
}

/// What the UI and the editor extension need to know about the workspace.
#[derive(Debug, Serialize)]
pub struct WorkspaceInfo {
    /// Absolute path of the workspace directory.
    pub root: String,
    pub version: &'static str,
    pub project_file: &'static str,
    pub layout_file: &'static str,
    pub projects: Vec<WorkspaceProject>,
    /// Project files that are currently refused, with the reason.
    pub problems: Vec<DiskProblem>,
}

#[derive(Debug, Serialize)]
pub struct WorkspaceProject {
    pub id: Uuid,
    pub name: String,
    pub revision: u64,
    /// Project folder relative to the workspace root.
    pub path: Option<String>,
}

fn workspace_routes(host: LocalHost) -> Router {
    Router::new()
        .route("/workspace", get(workspace_info))
        .route("/workspace/events", get(workspace_events))
        .route("/projects/{id}/check", get(check_project))
        .route("/projects/{id}/compare", get(compare_project))
        .route("/projects/{id}/test-runs", axum::routing::post(run_project_tests))
        .route("/projects/{id}/test-runs/latest", get(latest_project_tests))
        .route("/runs/{id}/replay", axum::routing::post(replay_run))
        .route("/toolsets/probe", axum::routing::post(probe_toolset))
        .route("/schedules", get(list_schedules).post(create_schedule))
        .route(
            "/schedules/{id}",
            axum::routing::put(change_schedule).delete(remove_schedule),
        )
        .route("/schedules/{id}/run", axum::routing::post(run_schedule))
        .route("/runs/{id}/continue", axum::routing::post(continue_run))
        .route("/models", get(provider_models))
        .route("/builder", get(builder_availability))
        .route("/builder/sessions", axum::routing::post(start_builder))
        .route("/builder/sessions/latest", get(latest_builder))
        .route(
            "/builder/sessions/{id}/messages",
            axum::routing::post(message_builder),
        )
        .route(
            "/builder/sessions/{id}/stop",
            axum::routing::post(stop_builder),
        )
        .route("/builder/sessions/{id}/events", get(builder_events))
        .with_state(host)
}

/// Run every test suite of the project, scripted, and report in plain words.
#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct ReplayRequest {
    scripted: bool,
}

/// Replay a run's conversation on its project's current revision, old and
/// new answers side by side.
async fn replay_run(
    State(host): State<LocalHost>,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    body: Option<Json<ReplayRequest>>,
) -> Result<Json<serde_json::Value>, Response> {
    let scripted = body.map(|Json(request)| request.scripted).unwrap_or(false);
    let report = crate::replay::replay(&host, id, scripted)
        .await
        .map_err(|error| (StatusCode::UNPROCESSABLE_ENTITY, Json(serde_json::json!({ "error": error }))).into_response())?;
    let mut answer = serde_json::to_value(&report).unwrap_or_default();
    answer["summary"] = serde_json::json!(report.summary());
    Ok(Json(answer))
}

/// The project's newest saved test results, or `null` when its tests have
/// never run. Nothing is run.
async fn latest_project_tests(
    State(host): State<LocalHost>,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<Json<Option<crate::test_run::TestReport>>, Response> {
    use crate::store::RevisionedProjectStore;
    let loaded = host
        .files
        .load_revisioned(WorkspaceScope::local(), id)
        .await
        .map_err(|error| {
            let status = match error {
                crate::store::StoreError::NotFound => StatusCode::NOT_FOUND,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            };
            (status, Json(serde_json::json!({"error": error.to_string()}))).into_response()
        })?;
    Ok(Json(crate::test_run::latest_report(&host, &loaded).await))
}

async fn run_project_tests(
    State(host): State<LocalHost>,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<Json<crate::test_run::TestReport>, Response> {
    use crate::store::RevisionedProjectStore;
    let loaded = host
        .files
        .load_revisioned(WorkspaceScope::local(), id)
        .await
        .map_err(|error| {
            let status = match error {
                crate::store::StoreError::NotFound => StatusCode::NOT_FOUND,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            };
            (
                status,
                Json(serde_json::json!({"error": error.to_string()})),
            )
                .into_response()
        })?;
    Ok(Json(crate::test_run::run_tests(&host, &loaded).await))
}

/// Findings for the project as it is on disk right now.
async fn check_project(
    State(host): State<LocalHost>,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<Json<crate::cli::CheckReport>, Response> {
    use crate::store::RevisionedProjectStore;
    let loaded = host
        .files
        .load_revisioned(WorkspaceScope::local(), id)
        .await
        .map_err(|error| {
            let status = match error {
                crate::store::StoreError::NotFound => StatusCode::NOT_FOUND,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            };
            (
                status,
                Json(serde_json::json!({"error": error.to_string()})),
            )
                .into_response()
        })?;
    Ok(Json(crate::cli::check_report(&host, &loaded)))
}

#[derive(Debug, serde::Deserialize)]
struct CompareQuery {
    base: Option<String>,
}

/// What changed in the project since a git revision (`?base=HEAD` by default),
/// component by component. A workspace without git, or a revision that names
/// nothing, is a 404 with a sentence saying so; a revision Studio will not pass
/// to git is a 400.
async fn compare_project(
    State(host): State<LocalHost>,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    axum::extract::Query(query): axum::extract::Query<CompareQuery>,
) -> Result<Json<crate::compare::Comparison>, Response> {
    use crate::store::RevisionedProjectStore;
    let loaded = host
        .files
        .load_revisioned(WorkspaceScope::local(), id)
        .await
        .map_err(|error| {
            let status = match error {
                crate::store::StoreError::NotFound => StatusCode::NOT_FOUND,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            };
            (status, Json(serde_json::json!({"error": error.to_string()}))).into_response()
        })?;
    let base = query.base.as_deref().unwrap_or(crate::compare::DEFAULT_BASE);
    crate::compare::compare_project(&host, &loaded, base)
        .await
        .map(Json)
        .map_err(|error| {
            let status = if error.is_bad_request() {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::NOT_FOUND
            };
            (
                status,
                Json(serde_json::json!({"error": error.to_string(), "code": error.code()})),
            )
                .into_response()
        })
}

fn schedule_error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": message.into() }))).into_response()
}

/// The workspace's schedules, each with when it runs next and when, in words.
async fn list_schedules(State(host): State<LocalHost>) -> Result<Json<Vec<crate::schedules::ScheduleView>>, Response> {
    let now = chrono::Utc::now();
    let schedules = host
        .schedules
        .list()
        .await
        .map_err(|message| schedule_error(StatusCode::INTERNAL_SERVER_ERROR, message))?;
    Ok(Json(
        schedules
            .into_iter()
            .map(|schedule| crate::schedules::WorkspaceSchedules::view(schedule, now))
            .collect(),
    ))
}

async fn create_schedule(
    State(host): State<LocalHost>,
    Json(request): Json<crate::schedules::ScheduleRequest>,
) -> Result<(StatusCode, Json<crate::schedules::ScheduleView>), Response> {
    use crate::store::RevisionedProjectStore;
    let project_id = request.project_id.ok_or_else(|| schedule_error(StatusCode::BAD_REQUEST, "`project_id` is required"))?;
    // The entrypoint must be one the project has, by key or by name.
    let loaded = host
        .files
        .load_revisioned(WorkspaceScope::local(), project_id)
        .await
        .map_err(|_| schedule_error(StatusCode::NOT_FOUND, "no such project in this workspace"))?;
    let wanted = request.entrypoint.clone().unwrap_or_default();
    let entrypoint = loaded
        .revision
        .bundle
        .project
        .entrypoints
        .values()
        .find(|entrypoint| entrypoint.key.as_str() == wanted.trim() || entrypoint.name == wanted.trim())
        .or_else(|| {
            let all: Vec<_> = loaded.revision.bundle.project.entrypoints.values().collect();
            (wanted.trim().is_empty() && all.len() == 1).then(|| all[0])
        })
        .ok_or_else(|| schedule_error(StatusCode::BAD_REQUEST, format!("the project has no entrypoint `{wanted}`")))?;
    let request = crate::schedules::ScheduleRequest { entrypoint: Some(entrypoint.key.to_string()), ..request };
    let now = chrono::Utc::now();
    let created = host
        .schedules
        .create(request, now)
        .await
        .map_err(|message| schedule_error(StatusCode::BAD_REQUEST, message))?;
    Ok((StatusCode::CREATED, Json(crate::schedules::WorkspaceSchedules::view(created, now))))
}

async fn change_schedule(
    State(host): State<LocalHost>,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    Json(request): Json<crate::schedules::ScheduleRequest>,
) -> Result<Json<crate::schedules::ScheduleView>, Response> {
    let changed = host
        .schedules
        .change(id, request)
        .await
        .map_err(|message| schedule_error(StatusCode::BAD_REQUEST, message))?;
    Ok(Json(crate::schedules::WorkspaceSchedules::view(changed, chrono::Utc::now())))
}

async fn remove_schedule(
    State(host): State<LocalHost>,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<StatusCode, Response> {
    host.schedules
        .remove(id)
        .await
        .map_err(|message| schedule_error(StatusCode::NOT_FOUND, message))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Run a schedule now. Answers as soon as the run has started; the run is
/// followed like any other, and its outcome is recorded on the schedule.
async fn run_schedule(
    State(host): State<LocalHost>,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<StatusCode, Response> {
    let schedule = host
        .schedules
        .list()
        .await
        .map_err(|message| schedule_error(StatusCode::INTERNAL_SERVER_ERROR, message))?
        .into_iter()
        .find(|schedule| schedule.id == id)
        .ok_or_else(|| schedule_error(StatusCode::NOT_FOUND, "no such schedule"))?;
    if host.schedules.is_running(id).await {
        return Err(schedule_error(StatusCode::CONFLICT, "this schedule's last run is still going"));
    }
    let schedules = host.schedules.clone();
    tokio::spawn(async move {
        let _ = crate::schedules::run_now(&host, &schedules, &schedule, crate::schedules::WhenHeld::KeepWaiting).await;
    });
    Ok(StatusCode::ACCEPTED)
}

/// Continue an earlier conversation in a new run: the same entrypoint, the
/// project as it is now, and the agent told what was said before. For a
/// conversation that ended when Studio restarted, or one picked up later.
async fn continue_run(
    State(host): State<LocalHost>,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<Json<serde_json::Value>, Response> {
    let (chat, _, remembered) = crate::chat::Chat::continue_from(&host, id, false)
        .await
        .map_err(|message| schedule_error(StatusCode::BAD_REQUEST, message))?;
    Ok(Json(serde_json::json!({
        "run_id": chat.run_id,
        "continues": id,
        "remembered": remembered,
    })))
}

#[derive(serde::Deserialize)]
struct ModelsQuery {
    provider: String,
    /// Ask the endpoint again rather than use the list kept from earlier.
    #[serde(default)]
    refresh: bool,
}

/// The models a provider offers at the endpoint Studio reaches it at: its own,
/// or the one set with `OPENAI_BASE_URL` / `ANTHROPIC_BASE_URL`. A failure
/// still names the endpoint, so the person sees which address was asked.
async fn provider_models(
    axum::extract::Query(query): axum::extract::Query<ModelsQuery>,
) -> Result<Json<crate::endpoints::ModelList>, Response> {
    crate::endpoints::list_models(&query.provider, query.refresh)
        .await
        .map(Json)
        .map_err(|error| {
            let status = if error.is_callers() {
                StatusCode::UNPROCESSABLE_ENTITY
            } else {
                StatusCode::BAD_GATEWAY
            };
            let endpoint = crate::endpoints::endpoint(&query.provider).ok();
            (
                status,
                Json(serde_json::json!({ "error": error.to_string(), "endpoint": endpoint })),
            )
                .into_response()
        })
}

async fn builder_availability() -> Json<crate::builder::BuilderAvailability> {
    Json(crate::builder::availability())
}

/// Start an MCP tool server, list what it offers and stop it. A server that
/// cannot be asked is an ordinary answer (`ok: false`), not a failed request:
/// the caller is checking exactly that.
async fn probe_toolset(
    Json(request): Json<crate::mcp_probe::ProbeRequest>,
) -> Json<serde_json::Value> {
    Json(probe_answer(&request).await)
}

/// The probe's answer in the one shape the API, the CLI and MCP all return.
pub async fn probe_answer(request: &crate::mcp_probe::ProbeRequest) -> serde_json::Value {
    match crate::mcp_probe::probe(request, crate::mcp_probe::DEFAULT_TIMEOUT).await {
        Ok(report) => serde_json::json!({
            "ok": true,
            "server": report.server,
            "tools": report.tools,
            "missing_credentials": report.missing_credentials,
            "elapsed_ms": report.elapsed_ms,
        }),
        Err(error) => serde_json::json!({
            "ok": false,
            "code": error.code(),
            "error": error.to_string(),
        }),
    }
}

fn builder_error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": message.into() }))).into_response()
}

#[derive(serde::Deserialize)]
struct StartBuilder {
    project_id: Uuid,
    message: String,
}

#[derive(serde::Deserialize)]
struct BuilderMessage {
    message: String,
}

async fn start_builder(
    State(host): State<LocalHost>,
    Json(request): Json<StartBuilder>,
) -> Result<Json<serde_json::Value>, Response> {
    let session = host
        .builder
        .start(&host, request.project_id, request.message)
        .await
        .map_err(|message| builder_error(StatusCode::BAD_REQUEST, message))?;
    Ok(Json(serde_json::json!({ "id": session.id })))
}

#[derive(serde::Deserialize)]
struct LatestBuilder {
    project_id: Uuid,
}

async fn latest_builder(
    State(host): State<LocalHost>,
    axum::extract::Query(query): axum::extract::Query<LatestBuilder>,
) -> Result<Json<serde_json::Value>, Response> {
    // "None yet" is an ordinary answer, not an error: every canvas asks this
    // when it opens.
    Ok(Json(match host.builder.latest_for(query.project_id) {
        Some(session) => serde_json::json!({
            "id": session.id,
            "working": session.is_busy(),
            "sequence": session.sequence(),
            "spent": session.spent(),
        }),
        None => serde_json::json!({ "id": null, "working": false, "sequence": 0, "spent": false }),
    }))
}

async fn message_builder(
    State(host): State<LocalHost>,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    Json(request): Json<BuilderMessage>,
) -> Result<StatusCode, Response> {
    let session = host
        .builder
        .get(id)
        .ok_or_else(|| builder_error(StatusCode::NOT_FOUND, "no such builder session"))?;
    host.builder
        .send(&host, &session, request.message)
        .await
        .map_err(|message| builder_error(StatusCode::BAD_REQUEST, message))?;
    Ok(StatusCode::ACCEPTED)
}

async fn stop_builder(
    State(host): State<LocalHost>,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
) -> Result<StatusCode, Response> {
    let session = host
        .builder
        .get(id)
        .ok_or_else(|| builder_error(StatusCode::NOT_FOUND, "no such builder session"))?;
    host.builder.stop(&session);
    Ok(StatusCode::ACCEPTED)
}

#[derive(serde::Deserialize)]
struct EventsQuery {
    #[serde(default)]
    after: u64,
}

/// The builder's events: everything after `after`, then live.
async fn builder_events(
    State(host): State<LocalHost>,
    axum::extract::Path(id): axum::extract::Path<Uuid>,
    axum::extract::Query(query): axum::extract::Query<EventsQuery>,
) -> Result<
    axum::response::Sse<
        impl tokio_stream::Stream<Item = Result<axum::response::sse::Event, std::convert::Infallible>>,
    >,
    Response,
> {
    let session = host
        .builder
        .get(id)
        .ok_or_else(|| builder_error(StatusCode::NOT_FOUND, "no such builder session"))?;
    let (replay, mut live) = session.follow(query.after);
    let (sender, receiver) = tokio::sync::mpsc::channel(64);
    tokio::spawn(async move {
        let as_event = |event: &crate::builder::BuilderEvent| {
            serde_json::to_string(event).ok().map(|data| {
                axum::response::sse::Event::default()
                    .event("builder")
                    .id(event.sequence.to_string())
                    .data(data)
            })
        };
        let mut last = query.after;
        for event in &replay {
            last = event.sequence;
            if let Some(event) = as_event(event)
                && sender.send(Ok(event)).await.is_err()
            {
                return;
            }
        }
        loop {
            match live.recv().await {
                Ok(event) => {
                    // Already replayed: it was emitted between the two reads.
                    if event.sequence <= last {
                        continue;
                    }
                    last = event.sequence;
                    if let Some(event) = as_event(&event)
                        && sender.send(Ok(event)).await.is_err()
                    {
                        return;
                    }
                }
                // Dropped events are fetched again when the client reconnects
                // with the last id it saw.
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => return,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            }
        }
    });
    Ok(
        axum::response::Sse::new(tokio_stream::wrappers::ReceiverStream::new(receiver))
            .keep_alive(axum::response::sse::KeepAlive::default()),
    )
}

/// Read the workspace as it is on disk right now.
pub async fn describe_workspace(files: &FileStore) -> WorkspaceInfo {
    use crate::store::{PageRequest, RevisionedProjectStore};
    let mut projects = Vec::new();
    let mut page = PageRequest {
        cursor: None,
        limit: Some(crate::store::MAX_PAGE_SIZE),
    };
    loop {
        let Ok(listed) = files.list_revisioned(WorkspaceScope::local(), &page).await else {
            break;
        };
        projects.extend(listed.items.into_iter().map(|project| WorkspaceProject {
            path: files.project_path(project.id),
            id: project.id,
            name: project.name,
            revision: project.current_revision,
        }));
        match listed.next_cursor {
            Some(cursor) if listed.has_more => page.cursor = Some(cursor),
            _ => break,
        }
    }
    projects.sort_by(|left, right| left.name.cmp(&right.name));
    WorkspaceInfo {
        root: files.root().display().to_string(),
        version: env!("CARGO_PKG_VERSION"),
        project_file: crate::workspace_store::PROJECT_FILE,
        layout_file: crate::workspace_store::LAYOUT_FILE,
        projects,
        problems: files.problems(),
    }
}

/// The one place a standalone Studio deploys to. The id is fixed, so a
/// deployment names the same environment after Studio restarts.
pub const LOCAL_ENVIRONMENT_ID: Uuid = Uuid::from_u128(1);

/// `GET /api/v1/environments`, in the page shape of the platform's list: where
/// this Studio can deploy. Standalone, that is this machine, and a deployment
/// keeps running for as long as Studio does.
async fn local_environments() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "items": [{
            "id": LOCAL_ENVIRONMENT_ID,
            "name": "This machine",
            "slug": "local",
            "status": "active",
            "promotion_order": 0,
        }],
        "next_cursor": null,
        "has_more": false,
    }))
}

async fn workspace_info(State(host): State<LocalHost>) -> Json<WorkspaceInfo> {
    Json(describe_workspace(&host.files).await)
}

/// Server-sent events for changes made to project files outside the API.
async fn workspace_events(
    State(host): State<LocalHost>,
) -> axum::response::Sse<
    impl tokio_stream::Stream<Item = Result<axum::response::sse::Event, std::convert::Infallible>>,
> {
    let mut changes = host.files.subscribe();
    let (sender, receiver) = tokio::sync::mpsc::channel(32);
    tokio::spawn(async move {
        loop {
            let change: DiskChange = match changes.recv().await {
                Ok(change) => change,
                // A slow reader missed some: tell it to reload rather than
                // pretend the stream is complete.
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    let event = axum::response::sse::Event::default()
                        .event("resync")
                        .data("{}");
                    if sender.send(Ok(event)).await.is_err() {
                        break;
                    }
                    continue;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            };
            let Ok(data) = serde_json::to_string(&change) else {
                continue;
            };
            let event = axum::response::sse::Event::default()
                .event("change")
                .data(data);
            if sender.send(Ok(event)).await.is_err() {
                break;
            }
        }
    });
    axum::response::Sse::new(tokio_stream::wrappers::ReceiverStream::new(receiver))
        .keep_alive(axum::response::sse::KeepAlive::default())
}

/// Serve the embedded UI, falling back to the app shell so a deep link renders
/// the app instead of a 404. `ADK_STUDIO_UI` points at a built UI on disk for
/// UI development.
async fn serve_ui(request: Request) -> Response {
    let path = request.uri().path().trim_start_matches('/');
    if path.starts_with("api/") || path.starts_with("studio-next/api/") {
        return (StatusCode::NOT_FOUND, "no such API route").into_response();
    }
    let path = if path.is_empty() { "index.html" } else { path };
    if let Some(dir) = std::env::var_os("ADK_STUDIO_UI") {
        let dir = PathBuf::from(dir);
        // Refuse anything that would leave the UI folder.
        if !path.split('/').any(|part| part == "..") {
            let wanted = dir.join(path);
            let file = if wanted.is_file() {
                wanted
            } else {
                dir.join("index.html")
            };
            if let Ok(bytes) = tokio::fs::read(&file).await {
                return asset_response(&file.to_string_lossy(), bytes);
            }
        }
        return (StatusCode::NOT_FOUND, "the UI folder has no index.html").into_response();
    }
    match EmbeddedUi::get(path).or_else(|| EmbeddedUi::get("index.html")) {
        Some(file) => {
            let served = if EmbeddedUi::get(path).is_some() {
                path
            } else {
                "index.html"
            };
            asset_response(served, file.data.into_owned())
        }
        None => (
            StatusCode::NOT_FOUND,
            "this build has no UI embedded; build `ui/` first or set ADK_STUDIO_UI",
        )
            .into_response(),
    }
}

fn asset_response(path: &str, bytes: Vec<u8>) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let mut response = bytes.into_response();
    if let Ok(value) = HeaderValue::from_str(mime.as_ref()) {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    // Hashed assets never change; the shell must always be fresh.
    let cache = if path.contains("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    response
}

/// Hosts a loopback server answers to. `ADK_STUDIO_ALLOWED_HOSTS` adds more,
/// comma separated, for a forwarded port or a dev container.
fn host_is_allowed(host: &str) -> bool {
    let name = host
        .rsplit_once(':')
        .filter(|(_, port)| port.chars().all(|ch| ch.is_ascii_digit()))
        .map_or(host, |(name, _)| name);
    let name = name.trim_start_matches('[').trim_end_matches(']');
    if matches!(name, "localhost" | "127.0.0.1" | "::1") || name.ends_with(".localhost") {
        return true;
    }
    std::env::var("ADK_STUDIO_ALLOWED_HOSTS")
        .ok()
        .is_some_and(|allowed| allowed.split(',').any(|entry| entry.trim() == name))
}

pub(crate) async fn loopback_host_only(request: Request, next: Next) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if !host_is_allowed(host) {
        return (
            StatusCode::FORBIDDEN,
            "ADK Studio only answers on a loopback host name. Set ADK_STUDIO_ALLOWED_HOSTS to \
             allow another.",
        )
            .into_response();
    }
    if !same_site_or_tool(request.method(), request.headers()) {
        return (
            StatusCode::FORBIDDEN,
            "ADK Studio does not take changes from other websites.",
        )
            .into_response();
    }
    next.run(request).await
}

/// Whether a request may change something. A page on another site, or on
/// another port of this machine (a dev server, a notebook), can make a
/// browser send a plain POST to Studio (a form needs no permission). So a
/// request that changes anything must come from Studio's own pages (its
/// `Origin` is exactly the address it was sent to) or from a tool (an editor
/// extension, the CLI, a coding agent), which sends no `Origin`. Reading is
/// left to CORS, which keeps other sites from seeing the answer.
pub(crate) fn same_site_or_tool(method: &axum::http::Method, headers: &axum::http::HeaderMap) -> bool {
    if matches!(*method, axum::http::Method::GET | axum::http::Method::HEAD | axum::http::Method::OPTIONS) {
        return true;
    }
    if headers
        .get("sec-fetch-site")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|site| site == "cross-site")
    {
        return false;
    }
    let Some(origin) = headers.get(header::ORIGIN).and_then(|value| value.to_str().ok()) else {
        return true;
    };
    let Some((_, origin_host)) = origin.split_once("://") else {
        // `null` (a sandboxed frame, a file) and anything unreadable.
        return false;
    };
    let origin_host = origin_host.trim_end_matches('/').to_ascii_lowercase();
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if origin_host == host {
        return true;
    }
    // A name someone allowed on purpose (a forwarded port, a dev container).
    let name = origin_host
        .rsplit_once(':')
        .filter(|(_, port)| port.chars().all(|ch| ch.is_ascii_digit()))
        .map_or(origin_host.as_str(), |(name, _)| name);
    std::env::var("ADK_STUDIO_ALLOWED_HOSTS")
        .ok()
        .is_some_and(|allowed| allowed.split(',').any(|entry| entry.trim().eq_ignore_ascii_case(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_sites_cannot_change_anything() {
        use axum::http::{HeaderMap, HeaderValue, Method};
        let with = |pairs: &[(&'static str, &'static str)]| {
            let mut headers = HeaderMap::new();
            for (name, value) in pairs {
                headers.insert(*name, HeaderValue::from_static(value));
            }
            headers
        };
        let studio = ("host", "127.0.0.1:8788");
        // Studio's own pages, the editor extension and the CLI.
        assert!(same_site_or_tool(&Method::POST, &with(&[studio, ("origin", "http://127.0.0.1:8788")])));
        assert!(same_site_or_tool(&Method::POST, &with(&[("host", "localhost:51234"), ("origin", "http://localhost:51234"), ("sec-fetch-site", "same-origin")])));
        assert!(same_site_or_tool(&Method::POST, &with(&[studio])));
        // Another website, by its origin or by the browser's own word.
        assert!(!same_site_or_tool(&Method::POST, &with(&[studio, ("origin", "https://evil.example")])));
        assert!(!same_site_or_tool(&Method::DELETE, &with(&[studio, ("origin", "null")])));
        assert!(!same_site_or_tool(&Method::POST, &with(&[studio, ("sec-fetch-site", "cross-site")])));
        // Another program on this machine: same name, another port.
        assert!(!same_site_or_tool(&Method::POST, &with(&[studio, ("origin", "http://127.0.0.1:3000"), ("sec-fetch-site", "same-site")])));
        assert!(!same_site_or_tool(&Method::PUT, &with(&[("host", "localhost:8788"), ("origin", "http://localhost:5173")])));
        // Reading is CORS's business.
        assert!(same_site_or_tool(&Method::GET, &with(&[studio, ("origin", "https://evil.example")])));
    }

    #[tokio::test]
    async fn this_machine_is_where_deployments_run_and_runs_can_reach_them() {
        use tower::ServiceExt;
        let dir = std::env::temp_dir().join(format!("adk-studio-host-{}", Uuid::now_v7().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let host = LocalHost::open(&dir).await.unwrap();
        // A deployment's agent starts through Preview; the console, the runs
        // list and its invocations read runs. Both must be one manager.
        assert!(Arc::ptr_eq(host.studio.previews.runs(), &host.studio.runs));

        let response = host
            .router()
            .oneshot(
                axum::http::Request::get("/api/v1/environments?limit=100")
                    .header("host", "localhost:8788")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let page: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(page["has_more"], false);
        assert_eq!(page["items"][0]["id"], LOCAL_ENVIRONMENT_ID.to_string());
        assert_eq!(page["items"][0]["name"], "This machine");
        assert_eq!(page["items"][0]["status"], "active");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_loopback_names_are_served() {
        assert!(host_is_allowed("localhost:8788"));
        assert!(host_is_allowed("127.0.0.1:8788"));
        assert!(host_is_allowed("[::1]:8788"));
        assert!(host_is_allowed("studio.localhost"));
        assert!(!host_is_allowed("evil.example:8788"));
        assert!(!host_is_allowed("127.0.0.1.evil.example"));
        assert!(!host_is_allowed(""));
    }
}
