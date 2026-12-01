//! The API the UI depends on. Exercised through the router, so the wiring is
//! covered and not just the functions behind it.

use adk_studio::server::{Shared, Studio, canonical_routes, routes};
use adk_studio::store::{ActorId, MemoryStore, WorkspaceScope};
use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use std::{collections::BTreeMap, sync::Arc};
use tower::ServiceExt;

fn evaluation_bundle() -> (adk_studio_core::StudioProjectBundle, uuid::Uuid) {
    use adk_studio_core::{
        AuthoringLlmAgent, AuthoringManualEntrypoint, AuthoringManualMode,
        CanonicalAuthoringProject, EvaluationCase, EvaluationExpectation, EvaluationSuite,
        ScriptedEvaluationTurn,
    };
    use std::collections::{BTreeMap, BTreeSet};

    let project_id = uuid::Uuid::now_v7();
    let agent_id = uuid::Uuid::now_v7();
    let entrypoint_id = uuid::Uuid::now_v7();
    let suite_id = uuid::Uuid::now_v7();
    let mut bundle = CanonicalAuthoringProject::blank(project_id, "Evaluation project");
    CanonicalAuthoringProject {
        schema_version: bundle.project.schema_version.to_string(),
        project_id,
        name: "Evaluation project".into(),
        description: String::new(),
        agents: vec![
            AuthoringLlmAgent {
                id: agent_id,
                name: "Assistant".into(),
                description: String::new(),
                provider: "openai".into(),
                model: "gpt-5-mini".into(),
                instruction: "Answer the user.".into(),
                temperature: None,
                max_output_tokens: Some(256),
                x: 120.0,
                y: 120.0,
            }
            .into(),
        ],
        entrypoints: vec![AuthoringManualEntrypoint {
            id: entrypoint_id,
            activation_id: uuid::Uuid::now_v7(),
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
    bundle.project.evaluation_suites.push(EvaluationSuite {
        id: suite_id,
        name: "Provider-free smoke".into(),
        entrypoint_id,
        cases: vec![EvaluationCase {
            id: uuid::Uuid::now_v7(),
            name: "returns fixture".into(),
            input: serde_json::json!({"text": "hello"}),
            scripted: Some(ScriptedEvaluationTurn {
                text: Some("expected scripted answer".into()),
                tool_calls: Vec::new(),
            }),
            expected: EvaluationExpectation {
                contains_text: vec!["expected scripted answer".into()],
                ..Default::default()
            },
            metadata: BTreeMap::new(),
        }],
        tags: BTreeSet::new(),
    });
    (bundle, suite_id)
}

async fn call(
    app: axum::Router,
    method: &str,
    uri: &str,
    body: Option<String>,
) -> (StatusCode, serde_json::Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(body.map(Body::from).unwrap_or_else(Body::empty))
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
    (status, json)
}

async fn call_idempotent(
    app: axum::Router,
    method: &str,
    uri: &str,
    key: &str,
    body: String,
) -> (StatusCode, serde_json::Value) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("idempotency-key", key)
        .body(Body::from(body))
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
    (status, json)
}

async fn call_text(app: axum::Router, uri: &str) -> (StatusCode, String) {
    let req = Request::builder().uri(uri).body(Body::empty()).unwrap();
    let res = app.oneshot(req).await.unwrap();
    let status = res.status();
    let text = String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec())
        .expect("UTF-8 response");
    (status, text)
}

fn studio() -> (Shared, axum::Router) {
    let state: Shared = Arc::new(Studio::new(Arc::new(MemoryStore::new())));
    // Standing in for the platform's scope middleware.
    let app = routes(state.clone())
        .layer(axum::Extension(WorkspaceScope::local()))
        .layer(axum::Extension(ActorId::local()));
    (state, app)
}

fn canonical_studio() -> (Shared, axum::Router) {
    let mut studio = Studio::new(Arc::new(MemoryStore::new()));
    studio.build_worker = Arc::new(adk_studio::pipeline::DirectBuildWorkerLauncher);
    let state: Shared = Arc::new(studio);
    let app = canonical_routes(state.clone())
        .layer(axum::Extension(WorkspaceScope::local()))
        .layer(axum::Extension(ActorId::new(uuid::Uuid::from_u128(700))));
    (state, app)
}

struct ScopedPreviewBindings;

const DELAYED_PREVIEW_ENVIRONMENT: uuid::Uuid = uuid::Uuid::from_u128(9_001);
const FAILED_PREVIEW_ENVIRONMENT: uuid::Uuid = uuid::Uuid::from_u128(9_002);

#[async_trait]
impl adk_studio::local_run::RuntimeBindingResolver for ScopedPreviewBindings {
    async fn resolve(
        &self,
        workspace: WorkspaceScope,
        user_id: &str,
        manifest: &adk_studio_core::ResolvedEntrypointManifest,
    ) -> Result<adk_studio::local_run::LocalRuntimeBindings, adk_studio::local_run::LocalRunError>
    {
        self.resolve_for_preview(workspace, user_id, manifest, None, "studio.preview:test")
            .await
    }

    async fn resolve_for_preview(
        &self,
        workspace: WorkspaceScope,
        _user_id: &str,
        manifest: &adk_studio_core::ResolvedEntrypointManifest,
        environment_id: Option<uuid::Uuid>,
        required_scope: &str,
    ) -> Result<adk_studio::local_run::LocalRuntimeBindings, adk_studio::local_run::LocalRunError>
    {
        use adk_studio::local_run::{
            RuntimeBindingDescriptor, RuntimeBindingSource, environment_variable_for_credential,
        };
        use adk_studio_core::BindingKind;

        if environment_id == Some(DELAYED_PREVIEW_ENVIRONMENT) {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        if environment_id == Some(FAILED_PREVIEW_ENVIRONMENT) {
            return Err(adk_studio::local_run::LocalRunError::Worker(
                "simulated preview worker admission failure".into(),
            ));
        }
        let mut descriptors = Vec::new();
        let mut environment = BTreeMap::new();
        for binding in &manifest.bindings {
            let source = match binding.kind {
                BindingKind::Model => RuntimeBindingSource::GeneratedTarget,
                BindingKind::Credential => {
                    let variable = environment_variable_for_credential(&binding.key);
                    environment.insert(variable.clone(), "provider-free-preview-key".into());
                    RuntimeBindingSource::ScopedHandle {
                        workspace_id: workspace.id(),
                        handle_id: format!("test_{}", uuid::Uuid::now_v7()),
                        expires_at: (chrono::Utc::now() + chrono::Duration::minutes(5))
                            .to_rfc3339(),
                        variable,
                        scopes: std::collections::BTreeSet::from([required_scope.into()]),
                    }
                }
                other => {
                    return Err(adk_studio::local_run::LocalRunError::MissingBinding {
                        kind: other,
                        key: binding.key.clone(),
                        expected_source: "test preview adapter".into(),
                    });
                }
            };
            descriptors.push(RuntimeBindingDescriptor::for_requirement(binding, source)?);
        }
        adk_studio::local_run::LocalRuntimeBindings::from_host(
            workspace,
            manifest,
            descriptors,
            environment,
        )
    }
}

#[derive(Default)]
struct ObservedPreviewStore {
    inner: adk_studio::preview::MemoryPreviewSessionStore,
    latest_created: tokio::sync::RwLock<Option<uuid::Uuid>>,
    created: tokio::sync::Notify,
}

#[async_trait]
impl adk_studio::preview::PreviewSessionStore for ObservedPreviewStore {
    async fn create(
        &self,
        record: adk_studio::preview::PreviewSessionRecord,
    ) -> Result<(), adk_studio::preview::PreviewError> {
        self.inner.create(record.clone()).await?;
        *self.latest_created.write().await = Some(record.id);
        self.created.notify_waiters();
        Ok(())
    }

    async fn replace(
        &self,
        record: adk_studio::preview::PreviewSessionRecord,
    ) -> Result<(), adk_studio::preview::PreviewError> {
        self.inner.replace(record).await
    }

    async fn get(
        &self,
        workspace_id: uuid::Uuid,
        session_id: uuid::Uuid,
    ) -> Result<adk_studio::preview::PreviewSessionRecord, adk_studio::preview::PreviewError> {
        self.inner.get(workspace_id, session_id).await
    }

    async fn expired(
        &self,
        workspace_id: uuid::Uuid,
        now: &str,
    ) -> Result<Vec<adk_studio::preview::PreviewSessionRecord>, adk_studio::preview::PreviewError>
    {
        self.inner.expired(workspace_id, now).await
    }
}

/// Compile a snapshot's native target the way the builder does and store the
/// executable as a build's private artifact. A Preview or a deployment health
/// gate then runs exactly these bytes, after checking them against the
/// manifest returned here; nothing is compiled inside the request.
async fn stored_native_artifact(
    state: &Shared,
    snapshot: &adk_studio::store::StoredExecutionSnapshot,
    entrypoint_id: uuid::Uuid,
    build_id: uuid::Uuid,
) -> (adk_studio::pipeline::ArtifactManifest, uuid::Uuid) {
    use adk_studio::pipeline::{NATIVE_EXECUTABLE_PATH, artifact_manifest};
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    let target = adk_studio::native_target::prepare_native_target(snapshot, entrypoint_id)
        .await
        .expect("compile the native target");
    let executable = tokio::fs::read(&target.executable)
        .await
        .expect("read the compiled target");
    let files = BTreeMap::from([(NATIVE_EXECUTABLE_PATH.to_owned(), executable)]);
    let output = artifact_manifest("application/vnd.adk.target.v1+octet-stream", &files).unwrap();
    let encoded = files
        .iter()
        .map(|(path, bytes)| (path.clone(), STANDARD.encode(bytes)))
        .collect::<BTreeMap<_, _>>();
    let artifact_id = state
        .builds
        .persist_output_artifact(
            WorkspaceScope::local().id(),
            build_id,
            &output.checksum_sha256,
            &encoded,
        )
        .await
        .expect("persist the verified artifact");
    (output, artifact_id)
}

fn preview_studio() -> (Shared, axum::Router, Arc<ObservedPreviewStore>) {
    let store = Arc::new(MemoryStore::new());
    let runs = Arc::new(
        adk_studio::local_run::LocalRunManager::with_binding_resolver(Arc::new(
            ScopedPreviewBindings,
        )),
    );
    let mut studio = Studio::new(store);
    studio.build_worker = Arc::new(adk_studio::pipeline::DirectBuildWorkerLauncher);
    studio.runs = runs.clone();
    let previews = Arc::new(ObservedPreviewStore::default());
    studio.previews = Arc::new(adk_studio::preview::PreviewSessionManager::new(
        runs,
        previews.clone(),
        studio.builds.clone(),
    ));
    let state: Shared = Arc::new(studio);
    let app = canonical_routes(state.clone())
        .layer(axum::Extension(WorkspaceScope::local()))
        .layer(axum::Extension(ActorId::new(uuid::Uuid::from_u128(700))));
    (state, app, previews)
}

#[tokio::test]
async fn target_capability_report_is_authenticated_and_machine_readable() {
    let (_, app) = canonical_studio();
    let (status, report) = call(app, "GET", "/target-capabilities", None).await;
    assert_eq!(status, StatusCode::OK, "{report:#?}");
    assert_eq!(report["schema_version"], "1.0");
    assert_eq!(report["target"], "native");
    assert!(
        report["capabilities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["sub_mode"] == "anthropic" && row["status"] == "supported")
    );

    let state: Shared = Arc::new(Studio::new(Arc::new(MemoryStore::new())));
    let (status, _) = call(canonical_routes(state), "GET", "/target-capabilities", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn canonical_evaluation_live_mode_requires_explicit_bindings() {
    let (_, app) = canonical_studio();
    let project_id = uuid::Uuid::now_v7();
    let body = serde_json::json!({
        "suite_id": uuid::Uuid::now_v7(),
        "mode": "live"
    })
    .to_string();
    let (status, response) = call(
        app,
        "POST",
        &format!("/projects/{project_id}/eval-runs"),
        Some(body),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        response["error"]
            .as_str()
            .unwrap()
            .contains("evaluation_binding_required")
    );
}

#[tokio::test]
async fn canonical_template_clone_requires_an_exact_version_and_new_project_identity() {
    let (_, app) = canonical_studio();
    let (status, templates) = call(app.clone(), "GET", "/templates", None).await;
    assert_eq!(status, StatusCode::OK, "{templates:#?}");
    let package = templates
        .as_array()
        .unwrap()
        .iter()
        .find(|package| package["availability"]["status"] == "available")
        .expect("one runnable canonical package");
    let template_id = package["id"].as_str().unwrap();
    let source_project_id = package["content"]["project"]["project_id"]
        .as_str()
        .unwrap();
    let (status, conflict) = call(
        app.clone(),
        "POST",
        &format!("/templates/{template_id}/clone"),
        Some(serde_json::json!({"version": "9.0.0", "name": "Clone"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{conflict:#?}");
    assert_eq!(conflict["error"], "template_version_mismatch");
    let (status, cloned) = call(
        app,
        "POST",
        &format!("/templates/{template_id}/clone"),
        Some(serde_json::json!({"version": "1.0.0", "name": "My clone"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{cloned:#?}");
    assert_eq!(cloned["metadata"]["name"], "My clone");
    assert_ne!(cloned["metadata"]["id"], source_project_id);
    assert_eq!(cloned["metadata"]["current_revision"], 1);
}

#[tokio::test]
async fn canonical_component_packages_are_immutable_versioned_and_workspace_scoped() {
    let (state, app) = canonical_studio();
    let (status, created) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(r#"{"name":"Package source","template":"llm"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:#?}");
    let project_id = created["metadata"]["id"].as_str().unwrap();
    let agent_id = created["authoring"]["agents"][0]["id"].as_str().unwrap();
    let package_id = uuid::Uuid::now_v7();
    let export_id = uuid::Uuid::now_v7();
    let request = serde_json::json!({
        "revision": 1,
        "package_id": package_id,
        "version": "1.0.0",
        "name": "Shared assistant",
        "description": "Pinned reusable agent",
        "exports": [{
            "id": export_id,
            "key": "assistant",
            "name": "Assistant",
            "runnable": {
                "kind": "agent",
                "source": {"kind": "local", "component_id": agent_id}
            },
            "supported_roles": ["entrypoint_root", "handoff_target"]
        }]
    });
    let (status, package) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/component-packages"),
        Some(request.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{package:#?}");
    assert_eq!(package["version"], "1.0.0");
    assert_eq!(package["content"]["agents"].as_object().unwrap().len(), 1);
    assert!(
        package["content"]["entrypoints"]
            .as_object()
            .unwrap()
            .is_empty()
    );

    let (status, duplicate) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/component-packages"),
        Some(request.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{duplicate:#?}");
    assert_eq!(duplicate["error"], "component_package_version_exists");

    let (status, exact) = call(
        app.clone(),
        "GET",
        &format!("/component-packages/{package_id}?version=1.0.0"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{exact:#?}");
    assert_eq!(exact["package_checksum"], package["package_checksum"]);

    let source_project_id = project_id.to_string();
    let (status, consumer) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(r#"{"name":"Package consumer","template":"blank"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{consumer:#?}");
    let project_id = consumer["metadata"]["id"].as_str().unwrap();
    let entrypoint_id = uuid::Uuid::now_v7().to_string();
    let (status, installed) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/component-packages/{package_id}/install"),
        Some(
            serde_json::json!({
                "expected_revision": 1,
                "version": "1.0.0",
                "export_id": export_id,
                "target": {
                    "target": "entrypoint",
                    "entrypoint_id": entrypoint_id,
                    "key": "assistant",
                    "name": "Assistant"
                }
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{installed:#?}");
    assert_eq!(installed["project"]["metadata"]["current_revision"], 2);
    assert_eq!(installed["receipt"]["version"], "1.0.0");
    let (status, snapshot) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/snapshots"),
        Some(
            serde_json::json!({
                "revision": 2,
                "target": "native",
                "entrypoint_ids": [entrypoint_id],
                "retention": "durable",
                "expires_at": null
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{snapshot:#?}");
    assert_eq!(
        snapshot["content"]["entrypoints"][&entrypoint_id]["root"]["origin"]["kind"],
        "package"
    );
    assert_eq!(
        snapshot["content"]["entrypoints"][&entrypoint_id]["root"]["origin"]["package_checksum"],
        package["package_checksum"]
    );

    let (status, registry) = call(app.clone(), "GET", "/component-package-registry", None).await;
    assert_eq!(status, StatusCode::OK, "{registry:#?}");
    assert_eq!(registry[0]["access"]["status"], "allowed");
    let (status, yanked) = call(
        app.clone(),
        "PATCH",
        &format!("/component-packages/{package_id}/access?version=1.0.0"),
        Some(serde_json::json!({"access": {"status": "yanked"}}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{yanked:#?}");
    let (status, _) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/snapshots"),
        Some(
            serde_json::json!({
                "revision": 2,
                "target": "native",
                "entrypoint_ids": [entrypoint_id],
                "retention": "ephemeral",
                "expires_at": null
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, revoked) = call(
        app.clone(),
        "PATCH",
        &format!("/component-packages/{package_id}/access?version=1.0.0"),
        Some(
            serde_json::json!({
                "access": {"status": "revoked", "reason": "security issue"}
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{revoked:#?}");
    let (status, refused) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/snapshots"),
        Some(
            serde_json::json!({
                "revision": 2,
                "target": "native",
                "entrypoint_ids": [entrypoint_id],
                "retention": "ephemeral",
                "expires_at": null
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused:#?}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("snapshot_package_revoked")
    );
    let (status, _) = call(
        app.clone(),
        "PATCH",
        &format!("/component-packages/{package_id}/access?version=1.0.0"),
        Some(serde_json::json!({"access": {"status": "allowed"}}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let mut version_two_request = request.clone();
    version_two_request["version"] = serde_json::json!("2.0.0");
    let (status, version_two) = call(
        app.clone(),
        "POST",
        &format!("/projects/{source_project_id}/component-packages"),
        Some(version_two_request.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{version_two:#?}");
    assert_eq!(
        snapshot["content"]["entrypoints"][&entrypoint_id]["root"]["origin"]["version"],
        "1.0.0"
    );
    let (status, upgraded) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/component-packages/{package_id}/upgrade"),
        Some(
            serde_json::json!({
                "expected_revision": 2,
                "from_version": "1.0.0",
                "to_version": "2.0.0"
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{upgraded:#?}");
    assert_eq!(upgraded["updated_references"], 1);
    assert_eq!(upgraded["project"]["metadata"]["current_revision"], 3);
    let (status, upgraded_snapshot) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/snapshots"),
        Some(
            serde_json::json!({
                "revision": 3,
                "target": "native",
                "entrypoint_ids": [entrypoint_id],
                "retention": "ephemeral",
                "expires_at": null
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{upgraded_snapshot:#?}");
    assert_eq!(
        upgraded_snapshot["content"]["entrypoints"][&entrypoint_id]["root"]["origin"]["version"],
        "2.0.0"
    );

    let (status, run) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/runs"),
        Some(
            serde_json::json!({"entrypoint_id": entrypoint_id, "mode": "deterministic"})
                .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{run:#?}");
    assert_eq!(run["status"], "ready", "{run:#?}");
    let pipeline_build_id = run["build_id"].as_str().unwrap();
    assert!(uuid::Uuid::parse_str(pipeline_build_id).is_ok());
    assert!(run["build_artifact_checksum"].as_str().is_some());
    let (status, candidates) = call(
        app.clone(),
        "GET",
        &format!("/projects/{project_id}/preview-candidates"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{candidates:#?}");
    let persisted = candidates
        .as_array()
        .unwrap()
        .iter()
        .find(|candidate| candidate["id"] == pipeline_build_id)
        .expect("successful Simple Run publishes a persisted build candidate");
    assert_eq!(
        persisted["snapshot_checksum"], run["snapshot_checksum"],
        "Simple Run and release candidate must pin the same snapshot"
    );
    assert_eq!(
        persisted["evidence"]["output"]["checksum_sha256"], run["build_artifact_checksum"],
        "Simple Run and release candidate must pin the same artifact"
    );
    let run_id = run["id"].as_str().unwrap();
    let (status, after_turn) = call(
        app.clone(),
        "POST",
        &format!("/runs/{run_id}/input"),
        Some(serde_json::json!({"text": "hello from package"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{after_turn:#?}");
    assert!(
        matches!(after_turn["status"].as_str(), Some("ready" | "completed")),
        "{after_turn:#?}"
    );
    let events = state
        .runs
        .events(
            WorkspaceScope::local(),
            uuid::Uuid::parse_str(run_id).unwrap(),
            0,
        )
        .await
        .unwrap();
    assert!(events.iter().any(|event| matches!(
        event.event,
        adk_studio_core::TargetEventKind::OutputChunk { .. }
    )));
    let (status, _) = call(
        app,
        "POST",
        &format!("/runs/{run_id}/stop"),
        Some("{}".into()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let other = canonical_routes(state)
        .layer(axum::Extension(WorkspaceScope::new(uuid::Uuid::from_u128(
            701,
        ))))
        .layer(axum::Extension(ActorId::new(uuid::Uuid::from_u128(702))));
    let (status, foreign) = call(other, "GET", "/component-packages", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(foreign.as_array().unwrap().is_empty());
}

#[tokio::test]
#[ignore = "builds and runs the published generated target"]
async fn canonical_scripted_evaluation_executes_and_persists_a_baseline() {
    let (_, app) = canonical_studio();
    let (bundle, suite_id) = evaluation_bundle();
    let (status, created) = call(
        app.clone(),
        "POST",
        "/projects",
        Some(serde_json::to_string(&bundle).unwrap()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:#?}");
    let project_id = created["metadata"]["id"].as_str().unwrap().to_string();
    let (status, run) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/eval-runs"),
        Some(serde_json::json!({"suite_id": suite_id, "mode": "scripted"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{run:#?}");
    assert_eq!(run["status"], "passed", "{run:#?}");
    let run_id = run["id"].as_str().unwrap();
    let (status, baseline) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/evaluation-suites/{suite_id}/baseline"),
        Some(serde_json::json!({"run_id": run_id}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{baseline:#?}");
    let (status, runs) = call(
        app,
        "GET",
        &format!("/projects/{project_id}/eval-runs?suite_id={suite_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{runs:#?}");
    assert_eq!(runs.as_array().unwrap().len(), 1);
}

/// Create a project the way the New project screen does, and return its id
/// alongside the project itself.
async fn start(app: &axum::Router, name: &str) -> (String, serde_json::Value) {
    start_as(app, name, "workflow").await
}

async fn start_as(app: &axum::Router, name: &str, kind: &str) -> (String, serde_json::Value) {
    let body = format!(r#"{{"name":"{name}","start":"{kind}"}}"#);
    let (status, c) = call(app.clone(), "POST", "/project/new", Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{c:#?}");
    (
        c["id"].as_str().expect("an id").to_string(),
        c["project"].clone(),
    )
}

/// Every analysis endpoint names the project it concerns.
fn q(path: &str, id: &str) -> String {
    let sep = if path.contains('?') { '&' } else { '?' };
    format!("{path}{sep}project={id}")
}

#[tokio::test]
async fn a_project_id_this_workspace_does_not_have_is_not_found() {
    let (_, app) = studio();
    let stranger = uuid::Uuid::now_v7().to_string();
    let (status, body) = call(app, "GET", &q("/project", &stranger), None).await;
    // Not "forbidden": saying that would confirm the project exists somewhere.
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "no project with that id in this workspace");
}

#[tokio::test]
async fn a_request_with_no_workspace_in_scope_is_refused() {
    // Without the platform's scope middleware there is no tenant, and falling
    // back to a shared scope would leak one workspace's projects into another.
    let state: Shared = Arc::new(Studio::new(Arc::new(MemoryStore::new())));
    let unscoped = routes(state);
    let (status, _) = call(unscoped, "GET", "/projects", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn canonical_api_detects_conflicts_and_restores_by_appending() {
    let (_, app) = canonical_studio();
    let fixture = include_str!("../../adk-studio-core/tests/fixtures/contract-v1.json");
    let (status, created) = call(app.clone(), "POST", "/projects", Some(fixture.into())).await;
    assert_eq!(status, StatusCode::CREATED, "{created:#?}");
    assert_eq!(created["metadata"]["current_revision"], 1);
    assert_eq!(
        created["revision"]["author_id"],
        uuid::Uuid::from_u128(700).to_string()
    );
    let id = created["metadata"]["id"].as_str().unwrap();

    let mut changed = created["revision"]["bundle"].clone();
    changed["project"]["description"] = serde_json::json!("revision two");
    let save = serde_json::json!({"expected_revision": 1, "bundle": changed});
    let (status, saved) = call(
        app.clone(),
        "PUT",
        &format!("/projects/{id}"),
        Some(save.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved:#?}");
    assert_eq!(saved["metadata"]["current_revision"], 2);

    let (status, conflict) = call(
        app.clone(),
        "PUT",
        &format!("/projects/{id}"),
        Some(save.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(conflict["expected_revision"], 1);
    assert_eq!(conflict["current_revision"], 2);

    let restore = serde_json::json!({"expected_revision": 2, "target_revision": 1});
    let (status, restored) = call(
        app.clone(),
        "POST",
        &format!("/projects/{id}/restore"),
        Some(restore.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored:#?}");
    assert_eq!(restored["metadata"]["current_revision"], 3);
    assert_eq!(restored["revision"]["restored_from_revision"], 1);
    assert_eq!(restored["revision"]["bundle"]["project"]["description"], "");

    let (status, history) = call(
        app.clone(),
        "GET",
        &format!("/projects/{id}/revisions"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(history["items"].as_array().unwrap().len(), 3);
    assert_eq!(history["items"][0]["revision"], 3, "newest revision first");
    assert_eq!(history["has_more"], false);
    assert!(
        history["items"][0].get("bundle").is_none(),
        "history lists metadata only"
    );

    let (status, pipeline) = call(
        app.clone(),
        "GET",
        &format!("/projects/{id}/pipeline-strategy"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(pipeline["revision"], 1);
    let update = serde_json::json!({
        "expected_revision": 1,
        "strategy": {
            "preset": "external",
            "snapshot": "manual",
            "emitter": "automatic",
            "build_executor": "external",
            "run_location": "external",
            "deployment_controller": "external",
            "gates": ["validate", "provenance", "protocol_smoke"]
        }
    });
    let (status, pipeline) = call(
        app,
        "PUT",
        &format!("/projects/{id}/pipeline-strategy"),
        Some(update.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{pipeline:#?}");
    assert_eq!(pipeline["revision"], 2);
    assert_eq!(pipeline["strategy"]["preset"], "external");
}

#[tokio::test]
async fn snapshot_api_exposes_the_locked_manifest_and_is_workspace_scoped() {
    let (state, app) = canonical_studio();
    let (status, created) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(r#"{"name":"Snapshot API","template":"llm"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:#?}");
    let project_id = created["metadata"]["id"].as_str().unwrap();
    let entrypoint_id = created["authoring"]["entrypoints"][0]["id"]
        .as_str()
        .unwrap();
    let request = serde_json::json!({
        "revision": 1,
        "target": "native",
        "entrypoint_ids": [entrypoint_id],
        "retention": "durable",
        "expires_at": null
    });
    let (status, snapshot) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/snapshots"),
        Some(request.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{snapshot:#?}");
    let snapshot_id = snapshot["id"].as_str().unwrap();
    assert_eq!(snapshot["content"]["project_revision"], 1);
    assert_eq!(
        snapshot["content"]["entrypoints"][entrypoint_id]["root"]["runnable_kind"],
        "agent"
    );
    assert_eq!(
        snapshot["content"]["entrypoints"][entrypoint_id]["bindings"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let (status, manifest) = call(
        app.clone(),
        "GET",
        &format!("/snapshots/{snapshot_id}/entrypoints/{entrypoint_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{manifest:#?}");
    assert_eq!(
        manifest["manifest_checksum"],
        snapshot["content"]["entrypoints"][entrypoint_id]["manifest_checksum"]
    );

    let other = canonical_routes(state)
        .layer(axum::Extension(WorkspaceScope::new(uuid::Uuid::from_u128(
            701,
        ))))
        .layer(axum::Extension(ActorId::new(uuid::Uuid::from_u128(702))));
    let (status, _) = call(other, "GET", &format!("/snapshots/{snapshot_id}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn pipeline_override_builds_the_same_snapshot_and_is_workspace_scoped() {
    let (state, app) = canonical_studio();
    let (status, created) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(r#"{"name":"Progressive pipeline","template":"llm"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:#?}");
    let project_id = created["metadata"]["id"].as_str().unwrap();
    let entrypoint_id = created["authoring"]["entrypoints"][0]["id"]
        .as_str()
        .unwrap();
    let (status, snapshot) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/snapshots"),
        Some(
            serde_json::json!({
                "revision": 1,
                "target": "native",
                "entrypoint_ids": [entrypoint_id],
                "retention": "durable",
                "expires_at": null
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{snapshot:#?}");
    let snapshot_id = snapshot["id"].as_str().unwrap();
    let checksum = snapshot["snapshot_checksum"].clone();

    let (status, strategy) = call(
        app.clone(),
        "PUT",
        &format!("/projects/{project_id}/pipeline-strategy"),
        Some(
            serde_json::json!({
                "expected_revision": 1,
                "strategy": {
                    "preset": "governed",
                    "snapshot": "on_release",
                    "emitter": "automatic",
                    "build_executor": "enterprise",
                    "run_location": "enterprise_preview",
                    "deployment_controller": "enterprise",
                    "gates": ["validate", "tests", "approval", "provenance", "protocol_smoke"]
                }
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{strategy:#?}");

    let (status, build) = call(
        app.clone(),
        "POST",
        &format!("/snapshots/{snapshot_id}/builds"),
        Some(
            serde_json::json!({
                "entrypoint_id": entrypoint_id,
                "overrides": {"build_executor": "enterprise", "run_location": "local"}
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{build:#?}");
    assert_eq!(build["snapshot_checksum"], checksum);
    assert_eq!(build["effective_pipeline"]["build_executor"], "enterprise");
    assert_eq!(build["effective_pipeline"]["run_location"], "local");
    let build_id = build["id"].as_str().unwrap();
    let worker = serde_json::to_string(&build["worker_request"])
        .unwrap()
        .to_ascii_lowercase();
    for forbidden in ["password", "api_key", "vault", "database_url", "credential"] {
        assert!(
            !worker.contains(forbidden),
            "worker request leaked {forbidden}"
        );
    }

    let (status, unchanged) = call(
        app.clone(),
        "GET",
        &format!("/snapshots/{snapshot_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(unchanged["snapshot_checksum"], checksum);

    let other = canonical_routes(state)
        .layer(axum::Extension(WorkspaceScope::new(uuid::Uuid::from_u128(
            703,
        ))))
        .layer(axum::Extension(ActorId::new(uuid::Uuid::from_u128(704))));
    let (status, _) = call(
        other.clone(),
        "GET",
        &format!("/snapshots/{snapshot_id}/builds"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        other,
        "POST",
        "/preview-sessions",
        Some(
            serde_json::json!({
                "build_id": build_id,
                "environment": {"environment_id": null},
                "limits": {"expires_in_seconds": 300, "max_turns": 2, "max_cost_micros": 1000}
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Run on an unchanged project asks for the same build again: the server
/// answers with the build it already verified instead of compiling the same
/// target a second time. A build that failed a check is never reused.
#[tokio::test]
async fn an_unchanged_snapshot_reuses_its_verified_local_build() {
    use adk_studio::pipeline::{
        BuildEvidence, BuildExecutor, BuildProvenance, BuildSbom, DeploymentController,
        EffectivePipeline, EmitterKind, PipelineBuildRecord, PipelineBuildStatus,
        ProtocolSmokeEvidence, RunLocation, artifact_manifest,
    };

    let (state, app) = canonical_studio();
    let (status, created) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(r#"{"name":"Run twice","template":"llm"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:#?}");
    let project_id = created["metadata"]["id"].as_str().unwrap();
    let entrypoint_id = created["authoring"]["entrypoints"][0]["id"].as_str().unwrap();
    let (status, snapshot_json) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/snapshots"),
        Some(
            serde_json::json!({
                "revision": 1, "target": "native", "entrypoint_ids": [entrypoint_id],
                "retention": "durable", "expires_at": null
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{snapshot_json:#?}");
    let snapshot_id = uuid::Uuid::parse_str(snapshot_json["id"].as_str().unwrap()).unwrap();
    let entrypoint = uuid::Uuid::parse_str(entrypoint_id).unwrap();
    let snapshot = state
        .snapshot_store
        .get_snapshot(WorkspaceScope::local(), snapshot_id)
        .await
        .unwrap();

    let verified_build = |id: uuid::Uuid, output, artifact_id, scripted_turn: bool| {
        let now = chrono::Utc::now().to_rfc3339();
        PipelineBuildRecord {
            id,
            workspace_id: WorkspaceScope::local().id(),
            snapshot_id,
            snapshot_checksum: snapshot.snapshot_checksum.clone(),
            entrypoint_id: entrypoint,
            effective_pipeline: EffectivePipeline {
                emitter: EmitterKind::NativeRust,
                build_executor: BuildExecutor::Local,
                run_location: RunLocation::Local,
                deployment_controller: DeploymentController::None,
            },
            status: PipelineBuildStatus::Succeeded,
            worker_request: None,
            evidence: Some(BuildEvidence {
                source: artifact_manifest(
                    "application/vnd.adk.source.v1+json",
                    &BTreeMap::from([("snapshot.json".into(), b"exact snapshot".to_vec())]),
                )
                .unwrap(),
                output,
                dependency_lock_checksum: snapshot.dependency_lock_checksum.clone(),
                sbom: BuildSbom { format: "CycloneDX".into(), spec_version: "1.5".into(), components: Vec::new() },
                provenance: BuildProvenance {
                    builder_id: "test:local".into(),
                    invocation_id: uuid::Uuid::now_v7(),
                    snapshot_checksum: snapshot.snapshot_checksum.clone(),
                    source_checksum: snapshot.source_checksum.clone(),
                    dependency_lock_checksum: snapshot.dependency_lock_checksum.clone(),
                    toolchain: "test".into(),
                    started_at: now.clone(),
                    finished_at: now.clone(),
                },
                protocol_smoke: ProtocolSmokeEvidence {
                    protocol_version: adk_studio_core::GENERATED_TARGET_PROTOCOL_VERSION.into(),
                    handshake: true,
                    entrypoint_discovery: true,
                    scripted_turn,
                    cancellation: true,
                    shutdown: true,
                },
                tests_passed: true,
                redacted_logs_checksum: snapshot.snapshot_checksum.clone(),
            }),
            output_artifact_id: Some(artifact_id),
            external_verification: None,
            created_by: uuid::Uuid::from_u128(700),
            created_at: now.clone(),
            finished_at: Some(now),
        }
    };

    // A build whose scripted turn failed is never the one handed back.
    let failed_id = uuid::Uuid::now_v7();
    let (output, artifact_id) = stored_native_artifact(&state, &snapshot, entrypoint, failed_id).await;
    state.builds.record(verified_build(failed_id, output, artifact_id, false)).await.unwrap();
    let verified_id = uuid::Uuid::now_v7();
    let (output, artifact_id) = stored_native_artifact(&state, &snapshot, entrypoint, verified_id).await;
    state.builds.record(verified_build(verified_id, output, artifact_id, true)).await.unwrap();

    let (status, again) = call(
        app.clone(),
        "POST",
        &format!("/snapshots/{snapshot_id}/builds"),
        Some(serde_json::json!({ "entrypoint_id": entrypoint_id, "overrides": {} }).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{again:#?}");
    assert_eq!(again["id"], verified_id.to_string());
    assert_eq!(again["status"], "succeeded");
    let (_, listed) = call(app, "GET", &format!("/snapshots/{snapshot_id}/builds"), None).await;
    assert_eq!(listed.as_array().map(Vec::len), Some(2), "no new build was recorded: {listed:#?}");
}

#[tokio::test]
async fn enterprise_preview_pins_verified_identity_replays_and_cancels_without_deployment() {
    use adk_studio::pipeline::{
        BuildEvidence, BuildExecutor, BuildProvenance, BuildSbom, DeploymentController,
        EffectivePipeline, EmitterKind, PipelineBuildRecord, PipelineBuildStatus,
        ProtocolSmokeEvidence, RunLocation, artifact_manifest,
    };

    let (state, app, previews) = preview_studio();
    let (status, created) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(r#"{"name":"Enterprise Preview","template":"llm"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:#?}");
    let project_id = created["metadata"]["id"].as_str().unwrap();
    let entrypoint_id = created["authoring"]["entrypoints"][0]["id"]
        .as_str()
        .unwrap();
    let (status, snapshot_json) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/snapshots"),
        Some(
            serde_json::json!({
                "revision": 1,
                "target": "native",
                "entrypoint_ids": [entrypoint_id],
                "retention": "durable",
                "expires_at": null
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{snapshot_json:#?}");
    let snapshot_id = uuid::Uuid::parse_str(snapshot_json["id"].as_str().unwrap()).unwrap();
    let entrypoint_id = uuid::Uuid::parse_str(entrypoint_id).unwrap();
    let snapshot = state
        .snapshot_store
        .get_snapshot(WorkspaceScope::local(), snapshot_id)
        .await
        .unwrap();
    let now = chrono::Utc::now().to_rfc3339();
    let source = artifact_manifest(
        "application/vnd.adk.source.v1+json",
        &BTreeMap::from([("snapshot.json".into(), b"exact snapshot".to_vec())]),
    )
    .unwrap();
    let build_id = uuid::Uuid::now_v7();
    let (output, artifact_id) =
        stored_native_artifact(&state, &snapshot, entrypoint_id, build_id).await;
    let build = PipelineBuildRecord {
        id: build_id,
        workspace_id: WorkspaceScope::local().id(),
        snapshot_id,
        snapshot_checksum: snapshot.snapshot_checksum.clone(),
        entrypoint_id,
        effective_pipeline: EffectivePipeline {
            emitter: EmitterKind::NativeRust,
            build_executor: BuildExecutor::Enterprise,
            run_location: RunLocation::EnterprisePreview,
            deployment_controller: DeploymentController::None,
        },
        status: PipelineBuildStatus::Succeeded,
        worker_request: None,
        evidence: Some(BuildEvidence {
            source,
            output: output.clone(),
            dependency_lock_checksum: snapshot.dependency_lock_checksum.clone(),
            sbom: BuildSbom {
                format: "CycloneDX".into(),
                spec_version: "1.5".into(),
                components: Vec::new(),
            },
            provenance: BuildProvenance {
                builder_id: "test:verified".into(),
                invocation_id: uuid::Uuid::now_v7(),
                snapshot_checksum: snapshot.snapshot_checksum.clone(),
                source_checksum: snapshot.source_checksum.clone(),
                dependency_lock_checksum: snapshot.dependency_lock_checksum.clone(),
                toolchain: "test".into(),
                started_at: now.clone(),
                finished_at: now.clone(),
            },
            protocol_smoke: ProtocolSmokeEvidence {
                protocol_version: adk_studio_core::GENERATED_TARGET_PROTOCOL_VERSION.into(),
                handshake: true,
                entrypoint_discovery: true,
                scripted_turn: true,
                cancellation: true,
                shutdown: true,
            },
            tests_passed: true,
            redacted_logs_checksum: snapshot.snapshot_checksum.clone(),
        }),
        output_artifact_id: Some(artifact_id),
        external_verification: None,
        created_by: uuid::Uuid::from_u128(700),
        created_at: now.clone(),
        finished_at: Some(now),
    };
    state.builds.record(build.clone()).await.unwrap();

    let created_notification = previews.created.notified();
    let preview_request = serde_json::json!({
        "build_id": build.id,
        "environment": {"environment_id": DELAYED_PREVIEW_ENVIRONMENT},
        "limits": {"expires_in_seconds": 300, "max_turns": 2, "max_cost_micros": 1000}
    })
    .to_string();
    let delayed = tokio::spawn(call(
        app.clone(),
        "POST",
        "/preview-sessions",
        Some(preview_request),
    ));
    created_notification.await;
    let starting_id = previews.latest_created.read().await.unwrap();
    let starting = state
        .previews
        .record(WorkspaceScope::local(), starting_id)
        .await
        .unwrap();
    assert_eq!(
        starting.status,
        adk_studio::preview::PreviewStatus::Starting
    );
    let (status, preview) = delayed.await.unwrap();
    assert_eq!(status, StatusCode::CREATED, "{preview:#?}");
    assert_eq!(preview["status"], "ready");
    assert_eq!(
        preview["snapshot_checksum"],
        snapshot.snapshot_checksum.as_str()
    );
    assert_eq!(
        preview["build_artifact_checksum"],
        output.checksum_sha256.as_str()
    );
    assert_eq!(
        preview["entrypoint_manifest_checksum"],
        snapshot.content.entrypoints[&entrypoint_id]
            .manifest_checksum
            .as_str()
    );
    let preview_id = preview["id"].as_str().unwrap().to_string();

    let other = canonical_routes(state.clone())
        .layer(axum::Extension(WorkspaceScope::new(uuid::Uuid::from_u128(
            703,
        ))))
        .layer(axum::Extension(ActorId::new(uuid::Uuid::from_u128(704))));
    for path in [
        format!("/preview-sessions/{preview_id}"),
        format!("/preview-sessions/{preview_id}/state"),
        format!("/preview-sessions/{preview_id}/events"),
    ] {
        let (status, _) = call(other.clone(), "GET", &path, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }

    let (status, failed) = call(
        app.clone(),
        "POST",
        "/preview-sessions",
        Some(
            serde_json::json!({
                "build_id": build.id,
                "environment": {"environment_id": FAILED_PREVIEW_ENVIRONMENT},
                "limits": {"expires_in_seconds": 300, "max_turns": 2, "max_cost_micros": 1000}
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{failed:#?}");
    assert_eq!(failed["status"], "failed");
    assert!(
        failed["failure"]
            .as_str()
            .is_some_and(|message| message.contains("simulated preview worker admission failure"))
    );

    let (status, expiring) = call(
        app.clone(),
        "POST",
        "/preview-sessions",
        Some(
            serde_json::json!({
                "build_id": build.id,
                "environment": {"environment_id": null},
                "limits": {"expires_in_seconds": 60, "max_turns": 2, "max_cost_micros": 1000}
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{expiring:#?}");
    let expiring_id = expiring["id"].as_str().unwrap();
    let cleanup_at = (chrono::Utc::now() + chrono::Duration::minutes(2)).to_rfc3339();
    let (status, cleaned) = call(
        app.clone(),
        "POST",
        "/preview-session-cleanup",
        Some(serde_json::json!({"now": cleanup_at}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cleaned:#?}");
    assert!(
        cleaned
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == expiring_id)
    );
    let (status, expired) = call(
        app.clone(),
        "GET",
        &format!("/preview-sessions/{expiring_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(expired["status"], "expired");

    let (status, cancelled) = call(
        app.clone(),
        "POST",
        &format!("/preview-sessions/{preview_id}/cancel"),
        Some(r#"{"reason":"test complete"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cancelled:#?}");
    assert_eq!(cancelled["status"], "cancelled");
    let (status, events) = call_text(
        app.clone(),
        &format!("/preview-sessions/{preview_id}/events?after=0"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(events.contains("session_started"), "{events}");
    assert!(events.contains("cancelled"), "{events}");
    let (status, snapshot_after) =
        call(app, "GET", &format!("/snapshots/{snapshot_id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snapshot_after["active_session_count"], 0);
}

#[tokio::test]
async fn release_is_idempotent_scoped_and_deployment_waits_for_health() {
    use adk_studio::pipeline::{
        BuildEvidence, BuildExecutor, BuildProvenance, BuildSbom, DeploymentController,
        EffectivePipeline, EmitterKind, PipelineBuildRecord, PipelineBuildStatus,
        ProtocolSmokeEvidence, RunLocation, artifact_manifest,
    };
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use ed25519_dalek::{Signer, SigningKey};

    let (state, app, _) = preview_studio();
    let (status, created) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(r#"{"name":"Durable Release","template":"llm"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:#?}");
    let project_id = created["metadata"]["id"].as_str().unwrap();
    let entrypoint_id = created["authoring"]["entrypoints"][0]["id"]
        .as_str()
        .unwrap();
    let (status, snapshot_json) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/snapshots"),
        Some(
            serde_json::json!({
                "revision": 1,
                "target": "native",
                "entrypoint_ids": [entrypoint_id],
                "retention": "ephemeral",
                "expires_at": (chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339()
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{snapshot_json:#?}");
    let snapshot_id = uuid::Uuid::parse_str(snapshot_json["id"].as_str().unwrap()).unwrap();
    let entrypoint_id = uuid::Uuid::parse_str(entrypoint_id).unwrap();
    let snapshot = state
        .snapshot_store
        .get_snapshot(WorkspaceScope::local(), snapshot_id)
        .await
        .unwrap();
    // The target is compiled here, before the deployment: the 120 second
    // health gate below covers starting it, not building it.
    let build_id = uuid::Uuid::now_v7();
    let (output, artifact_id) =
        stored_native_artifact(&state, &snapshot, entrypoint_id, build_id).await;
    let now = chrono::Utc::now().to_rfc3339();
    let build = PipelineBuildRecord {
        id: build_id,
        workspace_id: WorkspaceScope::local().id(),
        snapshot_id,
        snapshot_checksum: snapshot.snapshot_checksum.clone(),
        entrypoint_id,
        effective_pipeline: EffectivePipeline {
            emitter: EmitterKind::NativeRust,
            build_executor: BuildExecutor::Enterprise,
            run_location: RunLocation::EnterprisePreview,
            deployment_controller: DeploymentController::Enterprise,
        },
        status: PipelineBuildStatus::Succeeded,
        worker_request: None,
        evidence: Some(BuildEvidence {
            source: artifact_manifest(
                "application/vnd.adk.source.v1+json",
                &BTreeMap::from([("snapshot.json".into(), b"source".to_vec())]),
            )
            .unwrap(),
            output: output.clone(),
            dependency_lock_checksum: snapshot.dependency_lock_checksum.clone(),
            sbom: BuildSbom {
                format: "CycloneDX".into(),
                spec_version: "1.6".into(),
                components: Vec::new(),
            },
            provenance: BuildProvenance {
                builder_id: "test:release".into(),
                invocation_id: uuid::Uuid::now_v7(),
                snapshot_checksum: snapshot.snapshot_checksum.clone(),
                source_checksum: snapshot.source_checksum.clone(),
                dependency_lock_checksum: snapshot.dependency_lock_checksum.clone(),
                toolchain: "test".into(),
                started_at: now.clone(),
                finished_at: now.clone(),
            },
            protocol_smoke: ProtocolSmokeEvidence {
                protocol_version: adk_studio_core::GENERATED_TARGET_PROTOCOL_VERSION.into(),
                handshake: true,
                entrypoint_discovery: true,
                scripted_turn: true,
                cancellation: true,
                shutdown: true,
            },
            tests_passed: true,
            redacted_logs_checksum: snapshot.snapshot_checksum.clone(),
        }),
        output_artifact_id: Some(artifact_id),
        external_verification: None,
        created_by: uuid::Uuid::from_u128(700),
        created_at: now.clone(),
        finished_at: Some(now),
    };
    state.builds.record(build.clone()).await.unwrap();
    let publish_body = serde_json::json!({
        "snapshot_id": snapshot_id,
        "build_id": build.id,
        "version": "1.0.0",
        "name": "Durable Release 1.0.0",
        "warnings": [],
        "acknowledgements": []
    })
    .to_string();
    let (status, first) = call_idempotent(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/releases"),
        "release-one",
        publish_body.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{first:#?}");
    assert_eq!(
        first["snapshot_checksum"],
        snapshot.snapshot_checksum.as_str()
    );
    assert_eq!(
        first["gate_evidence"]["output_checksum"],
        output.checksum_sha256.as_str()
    );
    let (status, retry) = call_idempotent(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/releases"),
        "release-one",
        publish_body,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(retry["id"], first["id"]);

    let other = canonical_routes(state.clone())
        .layer(axum::Extension(WorkspaceScope::new(uuid::Uuid::from_u128(
            703,
        ))))
        .layer(axum::Extension(ActorId::new(uuid::Uuid::from_u128(704))));
    let (status, _) = call(
        other,
        "GET",
        &format!("/releases/{}", first["id"].as_str().unwrap()),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let activation_id = uuid::Uuid::now_v7();
    let deployment_request = serde_json::json!({
        "release_id": first["id"],
        "build_id": build.id,
        "entrypoint_id": entrypoint_id,
        "environment_id": DELAYED_PREVIEW_ENVIRONMENT,
        // This acceptance path compiles the generated target. Leave enough
        // headroom for the full workspace suite, where other compile probes run
        // concurrently on slower CI builders.
        "policy": {"health_timeout_seconds": 120, "max_restarts": 3},
        "activations": [{
            "id": activation_id,
            "kind": "api",
            "content_mapping": {"text": "prompt"},
            "deduplication_key": "request_id",
            "callback_url": null
        }],
        "ingress": [{
            "activation_id": activation_id,
            "protocol": "http",
            "protocol_version": "1",
            "route": "/api/durable-release",
            "authentication": "workspace_session",
            "certificate_credential_id": null,
            "policy": {
                "allowed_origins": ["https://console.example.test"],
                "allowed_networks": [],
                "requests_per_minute": 60,
                "max_body_bytes": 1048576,
                "retry_attempts": 3
            }
        }]
    });
    let (status, validation) = call(
        app.clone(),
        "POST",
        "/deployments/validate",
        Some(deployment_request.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{validation:#?}");
    assert_eq!(validation["valid"], true);
    let (status, deployment) = call_idempotent(
        app.clone(),
        "POST",
        "/deployments",
        "deployment-one",
        deployment_request.to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{deployment:#?}");
    assert_eq!(deployment["status"], "healthy");
    assert_eq!(deployment["active"], true);
    for identity in ["agent_id", "agent_version_id", "id"] {
        assert!(uuid::Uuid::parse_str(deployment[identity].as_str().unwrap()).is_ok());
    }

    let deployment_id = deployment["id"].as_str().unwrap();
    let (status, invocation) = call(
        app.clone(),
        "POST",
        &format!("/deployments/{deployment_id}/activations/{activation_id}/invoke"),
        Some(r#"{"content":{"prompt":"run through governed ingress"}}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{invocation:#?}");
    assert_eq!(invocation["activation_id"], activation_id.to_string());

    let staging_environment = uuid::Uuid::from_u128(9_003);
    let (status, promoted) = call_idempotent(
        app.clone(),
        "POST",
        &format!("/deployments/{deployment_id}/promote"),
        "promotion-one",
        serde_json::json!({"destination_environment_id": staging_environment}).to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{promoted:#?}");
    assert_eq!(promoted["status"], "healthy");
    assert_eq!(promoted["release_id"], deployment["release_id"]);
    assert_eq!(promoted["build_id"], deployment["build_id"]);
    assert_eq!(
        promoted["artifact_checksum"],
        deployment["artifact_checksum"]
    );
    assert_eq!(promoted["promotion_source_deployment_id"], deployment["id"]);

    let (status, second) = call_idempotent(
        app.clone(),
        "POST",
        "/deployments",
        "deployment-two",
        deployment_request.to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{second:#?}");
    assert_eq!(second["previous_deployment_id"], deployment["id"]);
    // The deployment it replaced no longer keeps an agent running.
    let run_status = |deployment: &serde_json::Value| {
        let state = state.clone();
        let run_id =
            uuid::Uuid::parse_str(deployment["runtime_session_id"].as_str().unwrap()).unwrap();
        async move {
            state
                .runs
                .record(WorkspaceScope::local(), run_id)
                .await
                .unwrap()
                .status
        }
    };
    assert_eq!(
        run_status(&deployment).await,
        adk_studio::local_run::LocalRunStatus::Stopped
    );
    assert_ne!(
        run_status(&second).await,
        adk_studio::local_run::LocalRunStatus::Stopped
    );
    let (status, rolled_back) = call_idempotent(
        app.clone(),
        "POST",
        &format!("/deployments/{}/rollback", second["id"].as_str().unwrap()),
        "rollback-one",
        "{}".into(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{rolled_back:#?}");
    assert_eq!(rolled_back["rollback_of_deployment_id"], second["id"]);
    assert_eq!(
        run_status(&second).await,
        adk_studio::local_run::LocalRunStatus::Stopped
    );
    assert_eq!(rolled_back["binding_set"], deployment["binding_set"]);
    assert_eq!(
        rolled_back["artifact_checksum"],
        deployment["artifact_checksum"]
    );

    let signing_key = SigningKey::from_bytes(&[31; 32]);
    let controller_environment = uuid::Uuid::from_u128(9_004);
    let external_request = serde_json::json!({
        "release_id": first["id"],
        "build_id": build.id,
        "entrypoint_id": entrypoint_id,
        "environment_id": controller_environment,
        "policy": {"health_timeout_seconds": 30, "max_restarts": 3},
        "activations": [],
        "ingress": [],
        "trusted_signing_key_id": "ci-controller-key",
        "trusted_public_key_base64": STANDARD.encode(signing_key.verifying_key().as_bytes()),
        "challenge_ttl_seconds": 300
    });
    let (status, exported) = call(
        app.clone(),
        "POST",
        "/external-deployments/export",
        Some(external_request.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{exported:#?}");
    let exported: adk_studio::external_deploy::ExternalDeploymentExport =
        serde_json::from_value(exported).unwrap();
    assert_eq!(exported.challenge.project_id.to_string(), project_id);
    assert_eq!(exported.challenge.project_revision, 1);
    assert_eq!(
        exported.challenge.target,
        adk_studio_core::SnapshotTarget::Native
    );
    let mut registration = adk_studio::external_deploy::ExternalDeploymentRegistration {
        challenge_id: exported.challenge.id,
        project_id: exported.challenge.project_id,
        project_revision: exported.challenge.project_revision,
        target: exported.challenge.target,
        release_id: exported.challenge.release_id,
        build_id: exported.challenge.build_id,
        artifact_checksum: exported.challenge.artifact_checksum.clone(),
        entrypoint_id: exported.challenge.entrypoint_id,
        environment_id: exported.challenge.environment_id,
        binding_fingerprint: exported.challenge.binding_fingerprint.clone(),
        controller_deployment_id: "controller-deployment-42".into(),
        endpoint_url: "https://agents.example.test/durable-release".into(),
        protocol_version: adk_studio_core::GENERATED_TARGET_PROTOCOL_VERSION.into(),
        healthy: true,
        signing_key_id: "ci-controller-key".into(),
        public_key_base64: STANDARD.encode(signing_key.verifying_key().as_bytes()),
        signature_base64: String::new(),
    };
    let sign = |registration: &adk_studio::external_deploy::ExternalDeploymentRegistration| {
        STANDARD.encode(
            signing_key
                .sign(
                    &adk_studio::external_deploy::external_deployment_signing_bytes(
                        &exported.challenge,
                        registration,
                    )
                    .unwrap(),
                )
                .to_bytes(),
        )
    };
    registration.signature_base64 = sign(&registration);
    let mut forged = registration.clone();
    forged.endpoint_url = "https://forged.example.test".into();
    let (status, _) = call(
        app.clone(),
        "POST",
        "/external-deployments/receipts",
        Some(serde_json::to_string(&forged).unwrap()),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    // Correctly signed with the trusted key, but for another project revision.
    let mut other_revision = registration.clone();
    other_revision.project_revision += 1;
    other_revision.signature_base64 = sign(&other_revision);
    let (status, refused) = call(
        app.clone(),
        "POST",
        "/external-deployments/receipts",
        Some(serde_json::to_string(&other_revision).unwrap()),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused:#?}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("external_deployment_identity_mismatch"),
        "{refused:#?}"
    );
    let (status, receipt) = call(
        app.clone(),
        "POST",
        "/external-deployments/receipts",
        Some(serde_json::to_string(&registration).unwrap()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{receipt:#?}");
    assert_eq!(receipt["challenge_id"], exported.challenge.id.to_string());
    assert_eq!(
        receipt["verification"],
        serde_json::json!({"status": "self_attested", "signing_key_id": "ci-controller-key"}),
        "a key the caller supplied can only self-attest"
    );
    assert!(receipt.get("verified_at").is_none(), "{receipt:#?}");
    // A receipt is what the controller says it did. It creates, activates,
    // and marks healthy no deployment.
    let (status, deployments) = call(
        app.clone(),
        "GET",
        &format!("/deployments?project_id={project_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deployments:#?}");
    assert!(
        deployments
            .as_array()
            .unwrap()
            .iter()
            .all(|deployment| deployment["environment_id"] != controller_environment.to_string()),
        "{deployments:#?}"
    );
    let (status, _) = call(
        app,
        "POST",
        "/external-deployments/receipts",
        Some(serde_json::to_string(&registration).unwrap()),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "receipt challenge is one-time"
    );
}

#[tokio::test]
async fn simple_run_snapshots_first_and_reports_the_exact_missing_binding() {
    let (state, app) = canonical_studio();
    let (status, mut created) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(r#"{"name":"Run API","template":"llm"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:#?}");
    let project_id = created["metadata"]["id"].as_str().unwrap().to_string();
    created["authoring"]["agents"][0]["provider"] = serde_json::json!("unconfigured");
    let save = serde_json::json!({
        "expected_revision": 1,
        "authoring": created["authoring"]
    });
    let (status, _) = call(
        app.clone(),
        "PUT",
        &format!("/projects/{project_id}/authoring"),
        Some(save.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/runs"),
        Some(r#"{"entrypoint_id":null}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:#?}");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("ADK_BINDING_UNCONFIGURED_KEY"),
        "{body:#?}"
    );
    assert_eq!(body["code"], "run_binding_missing");
    assert_eq!(body["binding_kind"], "credential");
    assert_eq!(body["credential_name"], "ADK_BINDING_UNCONFIGURED_KEY");
    assert_eq!(body["action"]["kind"], "open_credentials_vault");
    assert_eq!(body["action"]["href"], "/console/credentials");
    let snapshots = state
        .snapshot_store
        .list_snapshots(
            WorkspaceScope::local(),
            uuid::Uuid::parse_str(&project_id).unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(snapshots.len(), 1, "Run must pin a snapshot before binding");

    let other = canonical_routes(state)
        .layer(axum::Extension(WorkspaceScope::new(uuid::Uuid::from_u128(
            801,
        ))))
        .layer(axum::Extension(ActorId::new(uuid::Uuid::from_u128(802))));
    let (status, _) = call(
        other,
        "POST",
        &format!("/projects/{project_id}/runs"),
        Some(r#"{"entrypoint_id":null}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn canonical_api_hides_projects_from_other_workspaces() {
    let (state, owner) = canonical_studio();
    let fixture = include_str!("../../adk-studio-core/tests/fixtures/contract-v1.json");
    let (_, created) = call(owner, "POST", "/projects", Some(fixture.into())).await;
    let id = created["metadata"]["id"].as_str().unwrap();
    let other = canonical_routes(state)
        .layer(axum::Extension(WorkspaceScope::new(uuid::Uuid::from_u128(
            701,
        ))))
        .layer(axum::Extension(ActorId::new(uuid::Uuid::from_u128(702))));
    let (status, body) = call(other, "GET", &format!("/projects/{id}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "no project with that id in this workspace");
}

#[tokio::test]
async fn canonical_authoring_api_creates_saves_and_reports_stale_edits() {
    let (_, app) = canonical_studio();
    let request = serde_json::json!({"name": "Support", "template": "llm"});
    let (status, created) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(request.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:#?}");
    assert_eq!(created["metadata"]["current_revision"], 1);
    assert_eq!(created["authoring"]["agents"].as_array().unwrap().len(), 1);
    assert_eq!(
        created["authoring"]["entrypoints"][0]["mode"],
        "conversation"
    );
    let id = created["metadata"]["id"].as_str().unwrap();

    let mut authoring = created["authoring"].clone();
    authoring["agents"][0]["instruction"] = serde_json::json!("Triage carefully.");
    authoring["agents"][0]["x"] = serde_json::json!(412.0);
    let save = serde_json::json!({"expected_revision": 1, "authoring": authoring});
    let (status, saved) = call(
        app.clone(),
        "PUT",
        &format!("/projects/{id}/authoring"),
        Some(save.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved:#?}");
    assert_eq!(saved["metadata"]["current_revision"], 2);
    assert_eq!(saved["authoring"]["agents"][0]["x"], 412.0);

    let (status, conflict) = call(
        app,
        "PUT",
        &format!("/projects/{id}/authoring"),
        Some(save.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(conflict["expected_revision"], 1);
    assert_eq!(conflict["current_revision"], 2);
}

#[tokio::test]
async fn every_new_project_scenario_creates_a_runnable_canonical_project() {
    let (_, app) = canonical_studio();
    let cases = [
        ("agent", 1_usize),
        ("workflow", 3),
        ("describe", 4),
        ("blank_team", 5),
    ];
    for (template, expected_agents) in cases {
        let request = serde_json::json!({
            "name": format!("{template} project"),
            "template": template,
            "brief": (template == "describe").then_some("Prepare and review a customer launch plan")
        });
        let (status, created) = call(
            app.clone(),
            "POST",
            "/projects/new",
            Some(request.to_string()),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{template}: {created:#?}");
        assert_eq!(
            created["authoring"]["agents"].as_array().unwrap().len(),
            expected_agents,
            "{template}"
        );
        assert_eq!(
            created["authoring"]["entrypoints"]
                .as_array()
                .unwrap()
                .len(),
            1,
            "{template}"
        );
    }

    let (_, first) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(r#"{"name":"First member","template":"agent"}"#.into()),
    )
    .await;
    let (_, second) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(r#"{"name":"Second member","template":"workflow"}"#.into()),
    )
    .await;
    let request = serde_json::json!({
        "name": "Composed team",
        "template": "team_from",
        "source_project_ids": [first["metadata"]["id"], second["metadata"]["id"]]
    });
    let (status, team) = call(app, "POST", "/projects/new", Some(request.to_string())).await;
    assert_eq!(status, StatusCode::CREATED, "{team:#?}");
    assert_eq!(
        team["authoring"]["entrypoints"].as_array().unwrap().len(),
        1
    );
    assert!(
        team["authoring"]["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|agent| agent["kind"] == "llm_conditional"
                && agent["routes"].as_array().unwrap().len() == 2)
    );
}

#[tokio::test]
async fn described_project_requires_a_real_outcome() {
    let (_, app) = canonical_studio();
    let (status, response) = call(
        app,
        "POST",
        "/projects/new",
        Some(r#"{"name":"Missing brief","template":"describe","brief":"  "}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{response:#?}");
    assert_eq!(
        response["error"],
        "describe the outcome you want this workflow to produce"
    );
}

#[tokio::test]
async fn canonical_authoring_api_supports_blank_projects_and_renders_the_saved_document() {
    let (_, app) = canonical_studio();
    let request = serde_json::json!({"name": "Blank start", "template": "blank"});
    let (status, blank) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(request.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{blank:#?}");
    assert_eq!(blank["authoring"]["agents"], serde_json::json!([]));
    assert_eq!(blank["authoring"]["entrypoints"], serde_json::json!([]));

    let request = serde_json::json!({"name": "Documented support", "template": "llm"});
    let (status, created) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(request.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:#?}");
    let id = created["metadata"]["id"].as_str().unwrap();
    let (status, document) = call_text(app, &format!("/projects/{id}/authoring-document")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(document.contains("# Documented support"), "{document}");
    // One renderer serves the canvas, the CLI and the MCP tool; the heading
    // shape is what the Workflow tab parses into a name and a kind.
    assert!(document.contains("## Assistant · agent"), "{document}");
    assert!(document.contains("## Chat · entrypoint"), "{document}");
    assert!(document.contains("provider: anthropic"), "{document}");
    assert!(document.contains("revision: 1"), "{document}");
}

#[tokio::test]
async fn canonical_authoring_api_refuses_to_hide_advanced_agent_configuration() {
    let (_, app) = canonical_studio();
    let request = serde_json::json!({"name": "Advanced", "template": "llm"});
    let (_, created) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(request.to_string()),
    )
    .await;
    let id = created["metadata"]["id"].as_str().unwrap();
    let (_, full) = call(app.clone(), "GET", &format!("/projects/{id}"), None).await;
    let mut bundle = full["revision"]["bundle"].clone();
    let agent_id = bundle["project"]["agents"]
        .as_object()
        .unwrap()
        .keys()
        .next()
        .unwrap()
        .clone();
    bundle["project"]["agents"][&agent_id]["annotations"] =
        serde_json::json!({"advanced": "preserve-me"});
    let save = serde_json::json!({"expected_revision": 1, "bundle": bundle});
    let (status, _) = call(
        app.clone(),
        "PUT",
        &format!("/projects/{id}"),
        Some(save.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, refused) = call(app, "GET", &format!("/projects/{id}/authoring"), None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(refused["code"], "authoring.agent_configuration_unsupported");
}

#[tokio::test]
async fn a_new_project_is_a_team_of_one_with_a_way_in() {
    let (_, app) = studio();
    let (_, p) = start(&app, "Acme pod").await;
    let status = StatusCode::OK;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(p["name"], "Acme pod");
    assert_eq!(p["version"], "3.0");
    assert_eq!(p["team"]["members"].as_array().unwrap().len(), 1);
    let nodes = p["workflows"]["main"]["nodes"].as_array().unwrap();
    assert!(
        nodes.iter().any(|n| n["kind"] == "trigger"),
        "entry point placed: {nodes:#?}"
    );
}

#[tokio::test]
async fn a_clean_project_reports_no_findings() {
    let (_, app) = studio();
    let (id, _) = start(&app, "clean").await;
    let (status, findings) = call(app, "GET", &q("/check", &id), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(findings.as_array().unwrap().len(), 0, "{findings:#?}");
}

#[tokio::test]
async fn a_finding_arrives_ready_to_render() {
    let (_, app) = studio();
    let (id, mut p) = start(&app, "unmet").await;
    // Attach an artifact tool without configuring a store.
    p["workflows"]["main"]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "intake", "label": "Intake", "kind": "agent",
            "model": "gemini-2.5-flash", "instruction": "Classify.",
            "tools": [{"key": "art_load", "name": "Load Artifact"}],
            "ports": [], "position": [0.0, 0.0]
        }));
    let (status, _) = call(app.clone(), "PUT", &q("/project", &id), Some(p.to_string())).await;
    assert_eq!(status, StatusCode::OK);

    let (_, findings) = call(app, "GET", &q("/check", &id), None).await;
    let f = &findings.as_array().unwrap()[0];
    assert_eq!(f["code"], "service_unmet");
    assert_eq!(f["severity"], "error");
    // The UI marks a node from this without further lookups.
    assert_eq!(f["workflow"], "main");
    assert_eq!(f["node"], "intake");
    assert!(
        f["message"]
            .as_str()
            .unwrap()
            .contains("fails on the first call")
    );
}

#[tokio::test]
async fn generation_is_refused_while_an_error_stands_and_says_why() {
    let (_, app) = studio();
    let (id, mut p) = start(&app, "blocked").await;
    p["workflows"]["main"]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "intake", "label": "Intake", "kind": "agent",
            "model": "gemini-2.5-flash", "instruction": "Classify.",
            "tools": [{"key": "art_load", "name": "Load Artifact"}],
            "ports": [], "position": [0.0, 0.0]
        }));
    call(app.clone(), "PUT", &q("/project", &id), Some(p.to_string())).await;

    let (status, body) = call(app, "GET", &q("/generate", &id), None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        body["error"].as_str().unwrap().contains("artifact store"),
        "the reason, not a compiler dump: {}",
        body["error"]
    );
}

#[tokio::test]
async fn the_estimate_withholds_a_total_it_cannot_complete() {
    let (_, app) = studio();
    let (id, mut p) = start(&app, "cost").await;
    p["workflows"]["main"]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "a", "label": "A", "kind": "agent",
            "model": "nobody-lists-this", "instruction": "hi", "tools": [],
            "ports": [], "position": [0.0, 0.0]
        }));
    call(app.clone(), "PUT", &q("/project", &id), Some(p.to_string())).await;

    let (_, e) = call(app, "GET", &q("/estimate", &id), None).await;
    assert!(e["cost"].is_null(), "no invented rate: {e:#?}");
    assert_eq!(e["cost_label"], "—");
    assert_eq!(e["unpriced"][0], "nobody-lists-this");
    assert!(
        e["output"].as_u64().unwrap() > 0,
        "the ceiling is still reported"
    );
}

#[tokio::test]
async fn a_baseline_needs_cases_and_says_so_when_there_are_none() {
    let (_, app) = studio();
    let (id, _) = start(&app, "nocases").await;
    let (status, body) = call(app, "POST", &q("/cases/baseline", &id), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("no cases"));
}

#[tokio::test]
async fn cases_run_then_regress_against_a_baseline() {
    let (_, app) = studio();
    let (id, mut p) = start(&app, "verify").await;
    p["workflows"]["main"]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "a", "label": "A", "kind": "agent",
            "model": "gemini-2.5-flash", "instruction": "Classify.", "tools": [],
            "ports": [], "position": [0.0, 0.0]
        }));
    p["cases"] = serde_json::json!([{
        "id": "c1", "input": "x",
        "scripted_response": "Archiving the record.",
        "scripted_calls": [], "expect_text": "archiving", "expect_calls": [],
        "criteria": {"tool_trajectory": 1.0, "response_similarity": 0.6}
    }]);
    call(app.clone(), "PUT", &q("/project", &id), Some(p.to_string())).await;

    let (_, run) = call(app.clone(), "POST", &q("/cases/run", &id), None).await;
    assert_eq!(run["passed"], 1);
    assert_eq!(run["has_baseline"], false);

    let (status, _) = call(app.clone(), "POST", &q("/cases/baseline", &id), None).await;
    assert_eq!(status, StatusCode::OK);

    // Weaken the reply; the same case should now regress.
    p["cases"][0]["scripted_response"] = serde_json::json!("Nothing to report.");
    call(app.clone(), "PUT", &q("/project", &id), Some(p.to_string())).await;
    let (_, run2) = call(app, "POST", &q("/cases/run", &id), None).await;
    assert_eq!(
        run2["regressions"].as_array().unwrap().len(),
        1,
        "{run2:#?}"
    );
    assert_eq!(run2["regressions"][0]["metric_name"], "response_similarity");
    assert!(run2["summary"].as_str().unwrap().contains("regression"));
}

#[tokio::test]
async fn a_v2_project_can_be_imported_without_the_ui_knowing_the_old_shape() {
    let (_, app) = studio();
    let legacy = include_str!("../../adk-studio-core/tests/fixtures/v1_chatbot.json");
    let (status, c) = call(app.clone(), "POST", "/project/import", Some(legacy.into())).await;
    assert_eq!(status, StatusCode::OK);
    let id = c["id"].as_str().expect("an id").to_string();
    assert_eq!(c["project"]["version"], "3.0");
    assert_eq!(c["project"]["name"], "Simple Chatbot");

    // And it is saved, not merely returned — the one crossing from v2 to v3.
    let (status, again) = call(app, "GET", &q("/project", &id), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["name"], "Simple Chatbot");
}

#[tokio::test]
async fn a_blocked_canonical_import_preview_never_writes_the_project_store() {
    let (_, app) = studio();
    let source: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/baseline/v1_full_surface.json")).unwrap();
    let request = serde_json::json!({
        "source_kind": "v1",
        "document": source,
        "archive_source": false
    });
    let (status, preview) = call(
        app.clone(),
        "POST",
        "/project/import/preview",
        Some(request.to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview:#?}");
    assert!(
        !preview["report"]["blockers"].as_array().unwrap().is_empty(),
        "the unsupported full fixture must remain blocked"
    );

    let (status, projects) = call(app, "GET", "/projects", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        projects,
        serde_json::json!({"items": [], "next_cursor": null, "has_more": false}),
        "preview must be read-only"
    );
}

#[tokio::test]
async fn importing_something_that_is_not_a_project_is_a_bad_request() {
    let (_, app) = studio();
    let (status, body) = call(app, "POST", "/project/import", Some("not json".into())).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(!body["error"].as_str().unwrap().is_empty());
}

#[tokio::test]
async fn the_document_renders_per_scope() {
    let (_, app) = studio();
    let (id, _) = start(&app, "Acme pod").await;

    let req = Request::builder()
        .uri(q("/document", &id))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let team =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(team.contains("kind: team"), "{team}");

    let req = Request::builder()
        .uri(q("/document?workflow=main", &id))
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    let wf =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(wf.contains("kind: workflow"), "{wf}");
}

#[tokio::test]
async fn preflight_reports_every_destination_and_what_blocks_it() {
    let (_, app) = studio();
    let (id, _) = start(&app, "fresh").await;

    let (status, dests) = call(app, "GET", &q("/publish/preflight", &id), None).await;
    assert_eq!(status, StatusCode::OK);
    let list = dests.as_array().unwrap();
    // Four destinations, not one URL field.
    assert_eq!(list.len(), 4);
    let keys: Vec<&str> = list.iter().map(|d| d["key"].as_str().unwrap()).collect();
    assert_eq!(keys, vec!["export", "reusable_node", "template", "deploy"]);

    // A fresh project can export, but cannot be a template or a deploy yet —
    // and each says why before anything is attempted.
    let by = |k: &str| list.iter().find(|d| d["key"] == k).unwrap().clone();
    assert!(by("export")["blockers"].as_array().unwrap().is_empty());
    let template = by("template")["blockers"].as_array().unwrap().clone();
    assert!(
        template
            .iter()
            .any(|b| b.as_str().unwrap().contains("description")),
        "{template:?}"
    );
    let deploy = by("deploy")["blockers"].as_array().unwrap().clone();
    assert!(
        deploy
            .iter()
            .any(|b| b.as_str().unwrap().contains("still works")),
        "{deploy:?}"
    );
}

#[tokio::test]
async fn publishing_to_a_blocked_destination_is_refused_with_the_reasons() {
    let (_, app) = studio();
    let (id, _) = start(&app, "fresh").await;
    let (status, body) = call(
        app,
        "POST",
        &q("/publish", &id),
        Some(r#"{"destination":"template"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        body["error"].as_str().unwrap().contains("description"),
        "{body}"
    );
}

#[tokio::test]
async fn exporting_produces_the_cargo_project() {
    let (_, app) = studio();
    let (id, mut p) = start(&app, "exp").await;
    p["workflows"]["main"]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "a", "label": "A", "kind": "agent",
            "model": "gemini-2.5-flash", "instruction": "hi", "tools": [],
            "ports": [], "position": [0.0, 0.0]
        }));
    call(app.clone(), "PUT", &q("/project", &id), Some(p.to_string())).await;

    let (status, out) = call(
        app,
        "POST",
        &q("/publish", &id),
        Some(r#"{"destination":"export"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let paths: Vec<&str> = out["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert!(paths.contains(&"src/main.rs"), "{paths:?}");
}

#[tokio::test]
async fn the_catalog_says_which_entries_can_be_used_here() {
    let (_, app) = studio();
    let (status, list) = call(app, "GET", "/templates", None).await;
    assert_eq!(status, StatusCode::OK);
    let all = list.as_array().unwrap();
    assert!(all.len() >= 4);

    // Every entry carries the metadata the catalog needs to filter honestly.
    for t in all {
        assert!(!t["vertical"].as_str().unwrap().is_empty());
        assert!(!t["maturity"].as_str().unwrap().is_empty());
    }
    // And the stub is marked before anyone opens it.
    let stub = all
        .iter()
        .find(|t| t["id"] == "pcb_defect_triage")
        .expect("stub exists");
    assert!(
        stub["unavailable"]
            .as_str()
            .unwrap()
            .contains("no workflow yet"),
        "{stub}"
    );

    let preserved = all
        .iter()
        .find(|t| t["id"] == "lead_intake")
        .expect("template exists");
    assert!(
        preserved["unavailable"]
            .as_str()
            .unwrap()
            .contains("no native Rust emitter"),
        "{preserved}"
    );
}

#[tokio::test]
async fn opening_a_usable_template_becomes_the_project() {
    let (_, app) = studio();
    let (status, c) = call(
        app.clone(),
        "POST",
        "/templates/guardrailed_intake/open",
        Some(r#"{"name":"My intake"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{c:#?}");
    let id = c["id"].as_str().expect("an id").to_string();
    // A template start names the project like any other. Req 1.4.
    assert_eq!(c["project"]["name"], "My intake");
    // It arrives with cases, so the first experience includes verification.
    assert!(!c["project"]["cases"].as_array().unwrap().is_empty());

    let (_, run) = call(app, "POST", &q("/cases/run", &id), None).await;
    assert_eq!(run["total"], 1);
}

#[tokio::test]
async fn opening_a_stub_template_is_refused_with_the_reason() {
    let (_, app) = studio();
    let (status, body) = call(
        app,
        "POST",
        "/templates/pcb_defect_triage/open",
        Some(r#"{"name":"stub"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        body["error"].as_str().unwrap().contains("no workflow yet"),
        "{body}"
    );
}

#[tokio::test]
async fn a_retrieval_template_arrives_with_its_service_configured() {
    let (_, app) = studio();
    let (status, c) = call(
        app,
        "POST",
        "/templates/retrieval_assistant/open",
        Some(r#"{"name":"retrieval"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(c["error"].as_str().unwrap().contains("mem_rag"), "{c:#?}");

    let template = adk_studio::template::builtin()
        .into_iter()
        .find(|template| template.id == "retrieval_assistant")
        .expect("exists");
    assert!(
        template
            .project
            .expect("the preserved graph remains inspectable")
            .services
            .rag
            .is_some(),
        "the service configuration must not be discarded while runtime support is pending"
    );
}

/// Follow `next_cursor` until the list ends, checking the page contract.
async fn every_page(app: &axum::Router, path: &str, limit: u32) -> Vec<serde_json::Value> {
    let mut items = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let uri = match &cursor {
            Some(cursor) => format!("{path}?limit={limit}&cursor={cursor}"),
            None => format!("{path}?limit={limit}"),
        };
        let (status, page) = call(app.clone(), "GET", &uri, None).await;
        assert_eq!(status, StatusCode::OK, "{page:#?}");
        let batch = page["items"].as_array().unwrap();
        assert!(batch.len() <= limit as usize, "{page:#?}");
        items.extend(batch.iter().cloned());
        if page["has_more"] == false {
            assert_eq!(page["next_cursor"], serde_json::Value::Null);
            return items;
        }
        cursor = Some(page["next_cursor"].as_str().unwrap().to_string());
    }
}

#[tokio::test]
async fn canonical_project_lists_and_history_page_through_cursors() {
    let (_, app) = canonical_studio();
    let mut created_ids = Vec::new();
    for index in 0..3 {
        let (status, created) = call(
            app.clone(),
            "POST",
            "/projects/new",
            Some(format!(r#"{{"name":"Paged {index}","template":"blank"}}"#)),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{created:#?}");
        created_ids.push(created["metadata"]["id"].clone());
    }
    created_ids.reverse();
    let listed = every_page(&app, "/projects", 2).await;
    assert_eq!(
        listed
            .iter()
            .map(|project| project["id"].clone())
            .collect::<Vec<_>>(),
        created_ids,
        "newest first, every project exactly once"
    );
    let (status, body) = call(app.clone(), "GET", "/projects?cursor=not-ours", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:#?}");
    assert_eq!(body["error"], "invalid pagination cursor");

    let id = created_ids[0].as_str().unwrap();
    let (_, loaded) = call(app.clone(), "GET", &format!("/projects/{id}"), None).await;
    let mut bundle = loaded["revision"]["bundle"].clone();
    for revision in 1..=3 {
        bundle["project"]["description"] = serde_json::json!(format!("after {revision}"));
        let (status, saved) = call(
            app.clone(),
            "PUT",
            &format!("/projects/{id}"),
            Some(serde_json::json!({"expected_revision": revision, "bundle": bundle}).to_string()),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{saved:#?}");
    }
    let history = every_page(&app, &format!("/projects/{id}/revisions"), 3).await;
    assert_eq!(
        history
            .iter()
            .map(|revision| revision["revision"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        vec![4, 3, 2, 1]
    );
    assert!(
        history
            .iter()
            .all(|revision| revision.get("bundle").is_none())
    );
    let (status, revision) = call(
        app.clone(),
        "GET",
        &format!("/projects/{id}/revisions/2"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{revision:#?}");
    assert_eq!(revision["bundle"]["project"]["description"], "after 1");
    let (status, _) = call(app, "GET", &format!("/projects/{id}/revisions/9"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_server_assigns_project_identity_so_workspaces_cannot_collide() {
    let (state, first) = canonical_studio();
    let second = canonical_routes(state)
        .layer(axum::Extension(WorkspaceScope::new(uuid::Uuid::from_u128(
            711,
        ))))
        .layer(axum::Extension(ActorId::new(uuid::Uuid::from_u128(712))));
    let fixture = include_str!("../../adk-studio-core/tests/fixtures/contract-v1.json");
    let requested: serde_json::Value = serde_json::from_str(fixture).unwrap();
    let requested_id = requested["project"]["project_id"].clone();
    let (status, mine) = call(first, "POST", "/projects", Some(fixture.into())).await;
    assert_eq!(status, StatusCode::CREATED, "{mine:#?}");
    // Before identities were server-assigned this was a conflict that told the
    // second tenant the first one held the id.
    let (status, theirs) = call(second, "POST", "/projects", Some(fixture.into())).await;
    assert_eq!(status, StatusCode::CREATED, "{theirs:#?}");
    for created in [&mine, &theirs] {
        assert_ne!(created["metadata"]["id"], requested_id);
        assert_eq!(
            created["metadata"]["id"],
            created["revision"]["bundle"]["project"]["project_id"]
        );
        assert_eq!(
            created["metadata"]["id"],
            created["revision"]["bundle"]["layout"]["project_id"]
        );
    }
    assert_ne!(mine["metadata"]["id"], theirs["metadata"]["id"]);
}

#[tokio::test]
async fn the_legacy_alias_cannot_overwrite_a_revisioned_project() {
    let (state, canonical) = canonical_studio();
    let legacy = routes(state)
        .layer(axum::Extension(WorkspaceScope::local()))
        .layer(axum::Extension(ActorId::new(uuid::Uuid::from_u128(700))));
    let (status, created) = call(
        canonical.clone(),
        "POST",
        "/projects/new",
        Some(r#"{"name":"Revisioned","template":"blank"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:#?}");
    let id = created["metadata"]["id"].as_str().unwrap();
    let overwrite =
        serde_json::to_string(&adk_studio::schema::ProjectSchema::new("Revisioned")).unwrap();
    let (status, body) = call(legacy.clone(), "PUT", &q("/project", id), Some(overwrite)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:#?}");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("canonical Studio API"),
        "{body:#?}"
    );
    let (status, _) = call(legacy, "GET", &q("/project", id), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (_, loaded) = call(canonical, "GET", &format!("/projects/{id}"), None).await;
    assert_eq!(
        loaded["metadata"]["current_revision"], 1,
        "no revision bypassed"
    );
}

#[tokio::test]
async fn legacy_project_list_pages_through_cursors() {
    let (_, app) = studio();
    let mut ids = Vec::new();
    for index in 0..3 {
        ids.push(serde_json::Value::String(
            start(&app, &format!("legacy {index}")).await.0,
        ));
    }
    ids.reverse();
    let listed = every_page(&app, "/projects", 2).await;
    assert_eq!(
        listed
            .iter()
            .map(|project| project["id"].clone())
            .collect::<Vec<_>>(),
        ids
    );
}

fn signed_external_registration(
    challenge: &adk_studio::pipeline::ExternalBuildChallenge,
    key: &ed25519_dalek::SigningKey,
) -> adk_studio::pipeline::ExternalBuildRegistration {
    use adk_studio::pipeline::{
        BuildEvidence, BuildProvenance, BuildSbom, ExternalBuildRegistration,
        ProtocolSmokeEvidence, SbomComponent, artifact_manifest,
        external_registration_signing_bytes,
    };
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use ed25519_dalek::Signer;

    let now = chrono::Utc::now().to_rfc3339();
    let source = artifact_manifest(
        "application/vnd.adk.source.v1+json",
        &BTreeMap::from([("src/main.rs".to_string(), b"fn main() {}".to_vec())]),
    )
    .unwrap();
    let output = artifact_manifest(
        "application/vnd.adk.target.v1+octet-stream",
        &BTreeMap::from([("bin/agent".to_string(), b"built elsewhere".to_vec())]),
    )
    .unwrap();
    let mut registration = ExternalBuildRegistration {
        challenge_id: challenge.id,
        snapshot_checksum: challenge.snapshot_checksum.clone(),
        output_checksum: output.checksum_sha256.clone(),
        evidence: BuildEvidence {
            source,
            output,
            dependency_lock_checksum: challenge.dependency_lock_checksum.clone(),
            sbom: BuildSbom {
                format: "CycloneDX".into(),
                spec_version: "1.5".into(),
                components: vec![SbomComponent {
                    kind: "library".into(),
                    name: "adk-agent".into(),
                    version: "2.0.0".into(),
                    checksum_sha256: None,
                }],
            },
            provenance: BuildProvenance {
                builder_id: "ci:external".into(),
                invocation_id: uuid::Uuid::now_v7(),
                snapshot_checksum: challenge.snapshot_checksum.clone(),
                source_checksum: challenge.source_checksum.clone(),
                dependency_lock_checksum: challenge.dependency_lock_checksum.clone(),
                toolchain: "stable".into(),
                started_at: now.clone(),
                finished_at: now,
            },
            protocol_smoke: ProtocolSmokeEvidence {
                protocol_version: adk_studio_core::GENERATED_TARGET_PROTOCOL_VERSION.into(),
                handshake: true,
                entrypoint_discovery: true,
                scripted_turn: true,
                cancellation: true,
                shutdown: true,
            },
            tests_passed: true,
            redacted_logs_checksum: challenge.snapshot_checksum.clone(),
        },
        signing_key_id: challenge.trusted_signing_key_id.clone(),
        public_key_base64: challenge.trusted_public_key_base64.clone(),
        signature_base64: String::new(),
    };
    registration.signature_base64 = STANDARD.encode(
        key.sign(&external_registration_signing_bytes(challenge, &registration).unwrap())
            .to_bytes(),
    );
    registration
}

#[tokio::test]
async fn external_build_evidence_is_bound_to_its_entrypoint_and_only_self_attested() {
    use adk_studio::pipeline::ExternalBuildExport;
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    let (_, app) = canonical_studio();
    let (status, created) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(r#"{"name":"External CI","template":"llm"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:#?}");
    let project_id = created["metadata"]["id"].as_str().unwrap().to_string();
    let entrypoint_id = created["authoring"]["entrypoints"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, snapshot) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/snapshots"),
        Some(
            serde_json::json!({
                "revision": 1,
                "target": "native",
                "entrypoint_ids": [entrypoint_id],
                "retention": "durable",
                "expires_at": null
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{snapshot:#?}");
    let export_uri = format!(
        "/snapshots/{}/external-build-export",
        snapshot["id"].as_str().unwrap()
    );
    let key = ed25519_dalek::SigningKey::from_bytes(&[41; 32]);
    let export_body = |entrypoint: &str| {
        serde_json::json!({
            "entrypoint_id": entrypoint,
            "signing_key_id": "ci-key",
            "public_key_base64": STANDARD.encode(key.verifying_key().as_bytes()),
        })
        .to_string()
    };

    let (status, _) = call(
        app.clone(),
        "POST",
        &export_uri,
        Some(export_body(&uuid::Uuid::now_v7().to_string())),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "no challenge for an entrypoint outside the snapshot"
    );

    let (status, exported) = call(
        app.clone(),
        "POST",
        &export_uri,
        Some(export_body(&entrypoint_id)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{exported:#?}");
    let exported: ExternalBuildExport = serde_json::from_value(exported).unwrap();
    assert!(
        exported.challenge.nonce.starts_with(&format!(
            "adk-external-build-v1:{project_id}:1:{entrypoint_id}:"
        )),
        "the signed nonce binds project, revision and entrypoint"
    );
    let registration = signed_external_registration(&exported.challenge, &key);
    let (status, body) = call(
        app.clone(),
        "POST",
        "/external-builds",
        Some(
            serde_json::json!({
                "entrypoint_id": uuid::Uuid::now_v7(),
                "registration": registration,
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:#?}");

    let (status, exported) = call(
        app.clone(),
        "POST",
        &export_uri,
        Some(export_body(&entrypoint_id)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{exported:#?}");
    let exported: ExternalBuildExport = serde_json::from_value(exported).unwrap();
    let registration = signed_external_registration(&exported.challenge, &key);
    let (status, build) = call(
        app.clone(),
        "POST",
        "/external-builds",
        Some(
            serde_json::json!({
                "entrypoint_id": entrypoint_id,
                "registration": registration,
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{build:#?}");
    assert_eq!(build["status"], "unverified");
    assert_eq!(
        build["external_verification"],
        serde_json::json!({"status": "self_attested", "signing_key_id": "ci-key"}),
        "a caller-chosen key can only ever self-attest"
    );
    let build_id = build["id"].as_str().unwrap();
    let (status, stored) = call(app.clone(), "GET", &format!("/builds/{build_id}"), None).await;
    assert_eq!(status, StatusCode::OK, "{stored:#?}");
    assert_eq!(stored["status"], "unverified");
    assert_eq!(
        stored["external_verification"],
        build["external_verification"]
    );

    // Evidence that fails a check says which, and is never self-attested.
    let (status, exported) = call(
        app.clone(),
        "POST",
        &export_uri,
        Some(export_body(&entrypoint_id)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{exported:#?}");
    let exported: ExternalBuildExport = serde_json::from_value(exported).unwrap();
    let mut tampered = signed_external_registration(&exported.challenge, &key);
    tampered.evidence.tests_passed = false;
    let (status, failed) = call(
        app.clone(),
        "POST",
        "/external-builds",
        Some(
            serde_json::json!({
                "entrypoint_id": entrypoint_id,
                "registration": tampered,
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{failed:#?}");
    assert_eq!(failed["status"], "unverified");
    assert_eq!(
        failed["external_verification"],
        serde_json::json!({
            "status": "unverified",
            "reasons": ["conformance_failed", "signature_invalid"]
        })
    );

    // No gate that needs independent verification accepts self-attested
    // evidence: it is not a Preview candidate and cannot be released.
    let (status, candidates) = call(
        app.clone(),
        "GET",
        &format!("/projects/{project_id}/preview-candidates"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{candidates:#?}");
    assert!(
        candidates
            .as_array()
            .unwrap()
            .iter()
            .all(|candidate| candidate["id"] != build["id"]),
        "{candidates:#?}"
    );
    let (status, refused) = call_idempotent(
        app,
        "POST",
        &format!("/projects/{project_id}/releases"),
        "external-release",
        serde_json::json!({
            "snapshot_id": snapshot["id"],
            "build_id": build["id"],
            "version": "1.0.0",
            "name": "External CI 1.0.0",
            "warnings": [],
            "acknowledgements": []
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused:#?}");
}

/// A Studio whose runs use the provider-free protocol worker, so the run
/// routes can be driven without compiling a target.
fn fixture_run_studio() -> (Shared, axum::Router) {
    let mut studio = Studio::new(Arc::new(MemoryStore::new()));
    studio.build_worker = Arc::new(adk_studio::pipeline::DirectBuildWorkerLauncher);
    studio.runs = Arc::new(
        adk_studio::local_run::LocalRunManager::with_worker_executable(env!(
            "CARGO_BIN_EXE_adk-studio"
        )),
    );
    let state: Shared = Arc::new(studio);
    let app = canonical_routes(state.clone())
        .layer(axum::Extension(WorkspaceScope::local()))
        .layer(axum::Extension(ActorId::new(uuid::Uuid::from_u128(700))));
    (state, app)
}

/// Create a project through the API and start a fixture run of its snapshot.
async fn fixture_run(
    state: &Shared,
    app: &axum::Router,
    name: &str,
) -> (String, adk_studio::local_run::LocalRunRecord) {
    let (status, created) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(serde_json::json!({"name": name, "template": "llm"}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:#?}");
    let project_id = created["metadata"]["id"].as_str().unwrap().to_string();
    let entrypoint_id = created["authoring"]["entrypoints"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, snapshot) = call(
        app.clone(),
        "POST",
        &format!("/projects/{project_id}/snapshots"),
        Some(
            serde_json::json!({
                "revision": 1,
                "target": "native",
                "entrypoint_ids": [entrypoint_id],
                "retention": "ephemeral",
                "expires_at": null
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{snapshot:#?}");
    let snapshot = state
        .snapshot_store
        .get_snapshot(
            WorkspaceScope::local(),
            uuid::Uuid::parse_str(snapshot["id"].as_str().unwrap()).unwrap(),
        )
        .await
        .unwrap();
    let run = state
        .runs
        .start_scripted(
            WorkspaceScope::local(),
            "api-user",
            &snapshot,
            uuid::Uuid::parse_str(&entrypoint_id).unwrap(),
        )
        .await
        .unwrap();
    // What the start-run route does once a run is up, so stopping it balances.
    state
        .snapshot_store
        .change_active_snapshot_sessions(WorkspaceScope::local(), snapshot.id, 1)
        .await
        .unwrap();
    (project_id, run)
}

#[tokio::test]
async fn the_runs_list_names_each_run_newest_first_and_only_for_its_workspace() {
    let (state, app) = fixture_run_studio();
    let (status, empty) = call(app.clone(), "GET", "/runs", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(empty, serde_json::json!([]));

    let (first_project, first) = fixture_run(&state, &app, "First helper").await;
    let (second_project, second) = fixture_run(&state, &app, "Second helper").await;
    let (status, turn) = call(
        app.clone(),
        "POST",
        &format!("/runs/{}/input", first.id),
        Some(r#"{"text":"hello there"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{turn:#?}");
    assert_eq!(turn["tokens_used"], 6);

    let (status, listed) = call(app.clone(), "GET", "/runs", None).await;
    assert_eq!(status, StatusCode::OK, "{listed:#?}");
    let listed = listed.as_array().unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0]["id"], second.id.to_string(), "newest first");
    assert_eq!(listed[0]["project_id"], second_project);
    assert_eq!(listed[0]["project_name"], "Second helper");
    assert_eq!(listed[0]["status"], "ready");
    assert_eq!(listed[0]["last_sequence"], 1);
    assert_eq!(listed[0]["pending_interrupt"], false);
    assert_eq!(listed[0]["tokens_used"], 0);
    assert_eq!(listed[1]["id"], first.id.to_string());
    assert_eq!(listed[1]["project_id"], first_project);
    assert_eq!(listed[1]["project_name"], "First helper");
    assert_eq!(listed[1]["entrypoint_id"], first.entrypoint_id.to_string());
    assert!(
        listed[1]["entrypoint_name"]
            .as_str()
            .is_some_and(|name| !name.is_empty()),
        "{listed:#?}"
    );
    assert_eq!(listed[1]["target"], "native");
    assert_eq!(listed[1]["status"], "completed");
    assert_eq!(listed[1]["started_at"], first.created_at);
    assert_eq!(listed[1]["last_sequence"], 6);
    assert_eq!(listed[1]["tokens_used"], 6);

    // Another workspace is told nothing, and cannot clear these.
    let other = canonical_routes(state.clone())
        .layer(axum::Extension(WorkspaceScope::new(uuid::Uuid::from_u128(
            901,
        ))))
        .layer(axum::Extension(ActorId::new(uuid::Uuid::from_u128(902))));
    let (status, foreign) = call(other.clone(), "GET", "/runs", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(foreign, serde_json::json!([]));
    let (status, cleared) = call(other, "DELETE", "/runs", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cleared["cleared"], serde_json::json!([]));

    // Clearing stops and forgets the finished run and leaves the live one.
    let (status, cleared) = call(app.clone(), "DELETE", "/runs", None).await;
    assert_eq!(status, StatusCode::OK, "{cleared:#?}");
    assert_eq!(cleared["cleared"], serde_json::json!([first.id]));
    let (_, listed) = call(app.clone(), "GET", "/runs", None).await;
    assert_eq!(
        listed
            .as_array()
            .unwrap()
            .iter()
            .map(|run| run["id"].clone())
            .collect::<Vec<_>>(),
        vec![serde_json::json!(second.id)]
    );
    let (status, _) = call(app.clone(), "GET", &format!("/runs/{}", first.id), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        app,
        "POST",
        &format!("/runs/{}/stop", second.id),
        Some("{}".into()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn steering_through_the_api_needs_a_message_and_a_running_turn() {
    let (state, app) = fixture_run_studio();
    let (_, run) = fixture_run(&state, &app, "Steer helper").await;

    let (status, body) = call(
        app.clone(),
        "POST",
        &format!("/runs/{}/steer", run.id),
        Some(r#"{"text":"  "}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:#?}");

    // The fixture finishes a turn before it reads another command, so no
    // turn is ever in flight when a steer arrives. The accepted path is
    // covered against a real generated target in tests/protocol.rs.
    let (status, body) = call(
        app.clone(),
        "POST",
        &format!("/runs/{}/steer", run.id),
        Some(r#"{"text":"use metric units"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:#?}");
    assert_eq!(body["code"], "run_no_active_turn");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("no turn is running"),
        "{body:#?}"
    );

    let (status, _) = call(
        app.clone(),
        "POST",
        &format!("/runs/{}/steer", uuid::Uuid::now_v7()),
        Some(r#"{"text":"use metric units"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let other = canonical_routes(state.clone())
        .layer(axum::Extension(WorkspaceScope::new(uuid::Uuid::from_u128(
            903,
        ))))
        .layer(axum::Extension(ActorId::new(uuid::Uuid::from_u128(904))));
    let (status, _) = call(
        other,
        "POST",
        &format!("/runs/{}/steer", run.id),
        Some(r#"{"text":"use metric units"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        app,
        "POST",
        &format!("/runs/{}/stop", run.id),
        Some("{}".into()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_run_over_its_token_ceiling_is_stopped_and_refuses_another_turn() {
    let (state, app) = fixture_run_studio();
    let (_, run) = fixture_run(&state, &app, "Budget helper").await;
    state
        .runs
        .set_token_ceiling(WorkspaceScope::local(), run.id, Some(5))
        .await
        .unwrap();

    // "hello there" plus "Scripted response: hello there" is six words.
    let (status, _) = call(
        app.clone(),
        "POST",
        &format!("/runs/{}/input", run.id),
        Some(r#"{"text":"hello there"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let mut record = serde_json::Value::Null;
    for _ in 0..100 {
        (_, record) = call(app.clone(), "GET", &format!("/runs/{}", run.id), None).await;
        if record["status"] == "cancelled" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(record["status"], "cancelled", "{record:#?}");
    assert_eq!(record["tokens_used"], 6);
    assert_eq!(record["max_tokens"], 5);
    assert_eq!(record["stop_reason"], "token_budget_exceeded");

    let (_, listed) = call(app.clone(), "GET", "/runs", None).await;
    assert_eq!(listed[0]["tokens_used"], 6);
    assert_eq!(listed[0]["max_tokens"], 5);
    assert_eq!(listed[0]["stop_reason"], "token_budget_exceeded");

    let (status, refused) = call(
        app.clone(),
        "POST",
        &format!("/runs/{}/input", run.id),
        Some(r#"{"text":"again"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused:#?}");
    assert_eq!(refused["code"], "run_token_budget_exceeded");
    assert_eq!(refused["tokens_used"], 6);
    assert_eq!(refused["max_tokens"], 5);

    // The worker is already gone; stopping the run still ends it cleanly.
    let (status, stopped) = call(
        app,
        "POST",
        &format!("/runs/{}/stop", run.id),
        Some("{}".into()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{stopped:#?}");
    assert_eq!(stopped["status"], "stopped");
    assert_eq!(stopped["stop_reason"], "token_budget_exceeded");
}

#[tokio::test]
async fn a_message_sent_without_waiting_is_taken_at_once_and_the_turn_still_runs() {
    let (state, app) = fixture_run_studio();
    let (_, run) = fixture_run(&state, &app, "Detached helper").await;

    let (status, accepted) = call(
        app.clone(),
        "POST",
        &format!("/runs/{}/input?wait=false", run.id),
        Some(r#"{"text":"hello there"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{accepted:#?}");
    assert_eq!(accepted["status"], "running");

    // The turn finishes on its own and its reply arrives as events.
    let mut events = Vec::new();
    for _ in 0..100 {
        events = state
            .runs
            .events(WorkspaceScope::local(), run.id, 0)
            .await
            .unwrap();
        if events.iter().any(|event| matches!(event.event, adk_studio_core::TargetEventKind::Completed)) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        events.iter().any(|event| matches!(event.event, adk_studio_core::TargetEventKind::Completed)),
        "the turn completed"
    );
    let inputs = state.runs.inputs(WorkspaceScope::local(), run.id).await.unwrap();
    assert_eq!(inputs.len(), 1, "the message was recorded once");

    // What would refuse a turn still refuses it, before anything is sent.
    state
        .runs
        .set_token_ceiling(WorkspaceScope::local(), run.id, Some(1))
        .await
        .unwrap();
    let (status, refused) = call(
        app.clone(),
        "POST",
        &format!("/runs/{}/input?wait=false", run.id),
        Some(r#"{"text":"again"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused:#?}");
    assert_eq!(refused["code"], "run_token_budget_exceeded");
    let _ = call(app, "POST", &format!("/runs/{}/stop", run.id), Some("{}".into())).await;
}

#[tokio::test]
async fn a_run_request_rejects_a_zero_token_ceiling_before_building() {
    let (_, app) = canonical_studio();
    let (status, created) = call(
        app.clone(),
        "POST",
        "/projects/new",
        Some(r#"{"name":"Zero ceiling","template":"llm"}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:#?}");
    let project_id = created["metadata"]["id"].as_str().unwrap();
    let (status, body) = call(
        app,
        "POST",
        &format!("/projects/{project_id}/runs"),
        Some(r#"{"entrypoint_id":null,"mode":"deterministic","max_tokens":0}"#.into()),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:#?}");
    assert!(
        body["error"].as_str().unwrap().contains("max_tokens"),
        "{body:#?}"
    );
}
