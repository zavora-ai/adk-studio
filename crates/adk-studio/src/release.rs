//! Immutable Studio releases and health-gated Enterprise deployments.
//!
//! A release points at an existing execution snapshot and verified build. It
//! never regenerates source or target content. Deployments create revisions;
//! only a revision that passes its real target health gate may become active.

use crate::{
    local_run::RuntimeBindingSet,
    pipeline::{BuildProvenance, PipelineBuildRecord, PipelineBuildStatus},
    store::{StoredExecutionSnapshot, WorkspaceScope},
};
use adk_studio_core::{Sha256Digest, SnapshotTarget};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::RwLock};
use uuid::Uuid;

/// Evidence copied from the exact build used to publish a release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseGateEvidence {
    pub build_id: Uuid,
    pub tests_passed: bool,
    pub protocol_smoke_passed: bool,
    pub output_checksum: Sha256Digest,
    pub provenance: BuildProvenance,
}

/// Immutable, durable publication of one execution snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioReleaseRecord {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub project_id: Uuid,
    pub snapshot_id: Uuid,
    pub snapshot_checksum: Sha256Digest,
    pub source_checksum: Sha256Digest,
    pub dependency_lock_checksum: Sha256Digest,
    pub version: semver::Version,
    pub name: String,
    pub provenance: BuildProvenance,
    pub gate_evidence: ReleaseGateEvidence,
    pub warnings: Vec<String>,
    pub acknowledgements: Vec<String>,
    pub compatible_build_ids: Vec<Uuid>,
    pub created_by: Uuid,
    pub created_at: String,
}

/// Idempotent publication request after the API has resolved all evidence.
#[derive(Debug, Clone)]
pub struct PublishRelease {
    pub idempotency_key: String,
    pub release: StudioReleaseRecord,
}

/// Environment-independent policy values recorded on a deployment revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeploymentPolicyOverrides {
    pub health_timeout_seconds: u32,
    pub max_restarts: u32,
}

impl Default for DeploymentPolicyOverrides {
    fn default() -> Self {
        Self {
            health_timeout_seconds: 30,
            max_restarts: 3,
        }
    }
}

impl DeploymentPolicyOverrides {
    pub fn validate(&self) -> Result<(), ReleaseError> {
        if !(1..=300).contains(&self.health_timeout_seconds) {
            return Err(ReleaseError::Invalid(
                "health_timeout_seconds must be between 1 and 300".into(),
            ));
        }
        if self.max_restarts > 20 {
            return Err(ReleaseError::Invalid(
                "max_restarts must not exceed 20".into(),
            ));
        }
        Ok(())
    }
}

/// How an immutable entrypoint is activated after deployment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivationKind {
    Manual,
    Api,
    Webhook,
    Schedule,
    Event,
    FileWatch,
    Realtime,
}

/// Stable activation identity and content projection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivationBinding {
    pub id: Uuid,
    pub kind: ActivationKind,
    /// JSON object mapping canonical input fields to transport fields.
    pub content_mapping: BTreeMap<String, String>,
    pub deduplication_key: Option<String>,
    pub callback_url: Option<String>,
}

/// Supported ingress protocol exposed by the Enterprise edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IngressProtocol {
    Http,
    Sse,
    WebSocket,
    A2a,
    Acp,
    Awp,
    GeneratedTarget,
}

impl IngressProtocol {
    fn supported_version(self) -> &'static str {
        match self {
            Self::Http | Self::Sse | Self::WebSocket => "1",
            Self::A2a => "0.3",
            Self::Acp => "1",
            Self::Awp => "1",
            Self::GeneratedTarget => adk_studio_core::GENERATED_TARGET_PROTOCOL_VERSION,
        }
    }
}

/// Authentication performed before ingress reaches the runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IngressAuthenticationClass {
    WorkspaceSession,
    ApiKey,
    OAuth2,
    WorkloadIdentity,
    MutualTls,
    SignedWebhook,
}

/// Limits and network controls validated before reserving a route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IngressPolicy {
    pub allowed_origins: Vec<String>,
    pub allowed_networks: Vec<String>,
    pub requests_per_minute: u32,
    pub max_body_bytes: u64,
    pub retry_attempts: u16,
}

impl Default for IngressPolicy {
    fn default() -> Self {
        Self {
            allowed_origins: Vec::new(),
            allowed_networks: Vec::new(),
            requests_per_minute: 60,
            max_body_bytes: 1_048_576,
            retry_attempts: 3,
        }
    }
}

/// Typed, secret-free ingress attached to one activation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IngressBinding {
    pub activation_id: Uuid,
    pub protocol: IngressProtocol,
    pub protocol_version: String,
    pub route: String,
    pub authentication: IngressAuthenticationClass,
    /// Vault credential containing the certificate/key material when the edge
    /// cannot use the environment's managed certificate.
    #[serde(default)]
    pub certificate_credential_id: Option<Uuid>,
    pub policy: IngressPolicy,
}

/// Complete secret-free binding record for one deployment revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeploymentBindingSet {
    pub schema_version: u16,
    pub runtime: RuntimeBindingSet,
    pub release_id: Uuid,
    pub environment_id: Uuid,
    pub activations: Vec<ActivationBinding>,
    pub ingress: Vec<IngressBinding>,
    pub policy: DeploymentPolicyOverrides,
    pub fingerprint: Sha256Digest,
}

impl DeploymentBindingSet {
    /// Build and checksum a deployment binding set. Secret values are absent
    /// because `RuntimeBindingSet` contains only vault/service references.
    pub fn new(
        runtime: RuntimeBindingSet,
        release_id: Uuid,
        environment_id: Uuid,
        policy: DeploymentPolicyOverrides,
    ) -> Result<Self, ReleaseError> {
        policy.validate()?;
        let mut value = Self {
            schema_version: 1,
            runtime,
            release_id,
            environment_id,
            activations: Vec::new(),
            ingress: Vec::new(),
            policy,
            fingerprint: empty_digest(),
        };
        value.fingerprint = digest(&(
            value.schema_version,
            &value.runtime,
            value.release_id,
            value.environment_id,
            &value.activations,
            &value.ingress,
            &value.policy,
        ))?;
        Ok(value)
    }

    /// Add and validate activation/ingress configuration before deployment.
    pub fn with_ingress(
        mut self,
        mut activations: Vec<ActivationBinding>,
        mut ingress: Vec<IngressBinding>,
    ) -> Result<Self, ReleaseError> {
        activations.sort_by_key(|activation| activation.id);
        ingress.sort_by(|left, right| {
            (left.protocol, &left.route, left.activation_id).cmp(&(
                right.protocol,
                &right.route,
                right.activation_id,
            ))
        });
        let activation_ids = activations
            .iter()
            .map(|activation| activation.id)
            .collect::<std::collections::BTreeSet<_>>();
        if activation_ids.len() != activations.len() {
            return Err(ReleaseError::Invalid("activation_id_duplicate".into()));
        }
        for activation in &activations {
            if activation
                .callback_url
                .as_deref()
                .is_some_and(|url| !url.starts_with("https://"))
            {
                return Err(ReleaseError::Invalid("callback_url_must_use_https".into()));
            }
            if matches!(
                activation.kind,
                ActivationKind::Webhook | ActivationKind::Event
            ) && activation
                .deduplication_key
                .as_deref()
                .is_none_or(str::is_empty)
            {
                return Err(ReleaseError::Invalid(
                    "activation_deduplication_key_required".into(),
                ));
            }
        }
        let mut routes = std::collections::BTreeSet::new();
        for binding in &ingress {
            if !activation_ids.contains(&binding.activation_id) {
                return Err(ReleaseError::Invalid("ingress_activation_not_found".into()));
            }
            if !binding.route.starts_with('/')
                || binding.route.contains("..")
                || binding.route.contains('?')
                || binding.route.contains('#')
            {
                return Err(ReleaseError::Invalid("ingress_route_invalid".into()));
            }
            if binding.protocol_version != binding.protocol.supported_version() {
                return Err(ReleaseError::Invalid(
                    "ingress_protocol_version_unsupported".into(),
                ));
            }
            if !routes.insert((binding.protocol, binding.route.clone())) {
                return Err(ReleaseError::Invalid("ingress_route_duplicate".into()));
            }
            if binding.policy.requests_per_minute == 0
                || binding.policy.requests_per_minute > 100_000
                || binding.policy.max_body_bytes == 0
                || binding.policy.max_body_bytes > 100 * 1024 * 1024
                || binding.policy.retry_attempts > 20
            {
                return Err(ReleaseError::Invalid("ingress_limits_invalid".into()));
            }
            if binding
                .policy
                .allowed_origins
                .iter()
                .any(|origin| !origin.starts_with("https://"))
            {
                return Err(ReleaseError::Invalid("ingress_origin_invalid".into()));
            }
            if binding
                .policy
                .allowed_networks
                .iter()
                .any(|network| !valid_network(network))
            {
                return Err(ReleaseError::Invalid("ingress_network_invalid".into()));
            }
            let activation = activations
                .iter()
                .find(|activation| activation.id == binding.activation_id)
                .expect("activation identity checked");
            let compatible = matches!(
                (activation.kind, binding.protocol),
                (
                    ActivationKind::Api,
                    IngressProtocol::Http | IngressProtocol::Sse
                ) | (ActivationKind::Webhook, IngressProtocol::Http)
                    | (ActivationKind::Realtime, IngressProtocol::WebSocket)
                    | (
                        _,
                        IngressProtocol::A2a
                            | IngressProtocol::Acp
                            | IngressProtocol::Awp
                            | IngressProtocol::GeneratedTarget
                    )
            );
            if !compatible {
                return Err(ReleaseError::Invalid(
                    "activation_ingress_protocol_incompatible".into(),
                ));
            }
            if binding.authentication == IngressAuthenticationClass::MutualTls
                && binding.certificate_credential_id.is_none()
            {
                return Err(ReleaseError::Invalid(
                    "ingress_mutual_tls_certificate_required".into(),
                ));
            }
            if binding.authentication == IngressAuthenticationClass::SignedWebhook
                && activation.kind != ActivationKind::Webhook
            {
                return Err(ReleaseError::Invalid(
                    "ingress_signed_webhook_activation_required".into(),
                ));
            }
        }
        self.activations = activations;
        self.ingress = ingress;
        self.fingerprint = digest(&(
            self.schema_version,
            &self.runtime,
            self.release_id,
            self.environment_id,
            &self.activations,
            &self.ingress,
            &self.policy,
        ))?;
        Ok(self)
    }
}

fn valid_network(value: &str) -> bool {
    let Some((address, prefix)) = value.split_once('/') else {
        return false;
    };
    let Ok(address) = address.parse::<std::net::IpAddr>() else {
        return false;
    };
    let Ok(prefix) = prefix.parse::<u8>() else {
        return false;
    };
    match address {
        std::net::IpAddr::V4(_) => prefix <= 32,
        std::net::IpAddr::V6(_) => prefix <= 128,
    }
}

/// Durable deployment revision lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudioDeploymentStatus {
    Pending,
    Activating,
    Healthy,
    Failed,
}

/// Registry and immutable version identities created for a deployment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioDeploymentRecord {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub release_id: Uuid,
    pub build_id: Uuid,
    pub project_id: Uuid,
    pub entrypoint_id: Uuid,
    pub entrypoint_manifest_checksum: Sha256Digest,
    pub environment_id: Uuid,
    pub agent_id: Uuid,
    pub agent_version_id: Uuid,
    pub artifact_id: Uuid,
    pub artifact_checksum: Sha256Digest,
    pub target: SnapshotTarget,
    pub binding_set: DeploymentBindingSet,
    pub deployment_revision: u64,
    pub previous_deployment_id: Option<Uuid>,
    #[serde(default)]
    pub promotion_source_deployment_id: Option<Uuid>,
    #[serde(default)]
    pub rollback_of_deployment_id: Option<Uuid>,
    pub runtime_session_id: Option<Uuid>,
    pub status: StudioDeploymentStatus,
    pub active: bool,
    pub failure: Option<String>,
    pub deployed_by: Uuid,
    pub deployed_at: String,
    pub updated_at: String,
}

/// Transactional input for creating registry, version, and pending deployment rows.
#[derive(Debug, Clone)]
pub struct CreatePendingDeployment {
    pub idempotency_key: String,
    pub record: StudioDeploymentRecord,
    pub registry_name: String,
    pub registry_description: String,
    pub release_version: semver::Version,
}

/// Result of validation without changing registry or environment state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeploymentValidation {
    pub valid: bool,
    pub release_id: Uuid,
    pub build_id: Uuid,
    pub entrypoint_id: Uuid,
    pub environment_id: Uuid,
    pub binding_set: DeploymentBindingSet,
    pub warnings: Vec<String>,
}

/// Persistence boundary implemented by memory in standalone Studio and one
/// workspace-scoped PostgreSQL transaction in Enterprise.
#[async_trait]
pub trait ReleaseDeploymentStore: Send + Sync {
    async fn publish(&self, request: PublishRelease) -> Result<StudioReleaseRecord, ReleaseError>;
    async fn get_release(
        &self,
        workspace_id: Uuid,
        release_id: Uuid,
    ) -> Result<StudioReleaseRecord, ReleaseError>;
    async fn list_releases(
        &self,
        workspace_id: Uuid,
        project_id: Uuid,
    ) -> Result<Vec<StudioReleaseRecord>, ReleaseError>;
    async fn validate_environment(
        &self,
        workspace_id: Uuid,
        environment_id: Uuid,
    ) -> Result<(), ReleaseError>;
    async fn validate_target_entitlement(
        &self,
        workspace_id: Uuid,
        target: SnapshotTarget,
    ) -> Result<(), ReleaseError>;
    async fn validate_ingress_credentials(
        &self,
        workspace_id: Uuid,
        environment_id: Uuid,
        bindings: &[IngressBinding],
    ) -> Result<(), ReleaseError>;
    async fn validate_promotion_order(
        &self,
        workspace_id: Uuid,
        source_environment_id: Uuid,
        destination_environment_id: Uuid,
    ) -> Result<(), ReleaseError>;
    async fn create_pending(
        &self,
        request: CreatePendingDeployment,
    ) -> Result<StudioDeploymentRecord, ReleaseError>;
    async fn mark_activating(
        &self,
        workspace_id: Uuid,
        deployment_id: Uuid,
        runtime_session_id: Uuid,
    ) -> Result<StudioDeploymentRecord, ReleaseError>;
    async fn mark_healthy(
        &self,
        workspace_id: Uuid,
        deployment_id: Uuid,
    ) -> Result<StudioDeploymentRecord, ReleaseError>;
    async fn mark_failed(
        &self,
        workspace_id: Uuid,
        deployment_id: Uuid,
        reason: String,
    ) -> Result<StudioDeploymentRecord, ReleaseError>;
    async fn get_deployment(
        &self,
        workspace_id: Uuid,
        deployment_id: Uuid,
    ) -> Result<StudioDeploymentRecord, ReleaseError>;
    async fn list_deployments(
        &self,
        workspace_id: Uuid,
        project_id: Option<Uuid>,
    ) -> Result<Vec<StudioDeploymentRecord>, ReleaseError>;
    async fn issue_external_deployment_challenge(
        &self,
        challenge: crate::external_deploy::ExternalDeploymentChallenge,
    ) -> Result<(), ReleaseError>;
    async fn get_external_deployment_challenge(
        &self,
        workspace_id: Uuid,
        challenge_id: Uuid,
    ) -> Result<crate::external_deploy::ExternalDeploymentChallenge, ReleaseError>;
    async fn record_external_deployment_receipt(
        &self,
        receipt: crate::external_deploy::ExternalDeploymentReceipt,
    ) -> Result<crate::external_deploy::ExternalDeploymentReceipt, ReleaseError>;
}

/// In-memory standalone persistence with the same isolation/idempotency rules.
#[derive(Default)]
pub struct MemoryReleaseDeploymentStore {
    state: RwLock<MemoryState>,
}

#[derive(Default)]
struct MemoryState {
    releases: BTreeMap<(Uuid, Uuid), StudioReleaseRecord>,
    release_keys: BTreeMap<(Uuid, String), Uuid>,
    deployments: BTreeMap<(Uuid, Uuid), StudioDeploymentRecord>,
    deployment_keys: BTreeMap<(Uuid, String), Uuid>,
    registry: BTreeMap<(Uuid, Uuid, Uuid), Uuid>,
    versions: BTreeMap<(Uuid, semver::Version), (Uuid, Uuid, Uuid, Sha256Digest)>,
    external_challenges:
        BTreeMap<(Uuid, Uuid), crate::external_deploy::ExternalDeploymentChallenge>,
    external_receipts: BTreeMap<(Uuid, Uuid), crate::external_deploy::ExternalDeploymentReceipt>,
}

#[async_trait]
impl ReleaseDeploymentStore for MemoryReleaseDeploymentStore {
    async fn publish(&self, request: PublishRelease) -> Result<StudioReleaseRecord, ReleaseError> {
        let mut state = self.state.write().expect("release store lock");
        let workspace = request.release.workspace_id;
        if let Some(id) = state
            .release_keys
            .get(&(workspace, request.idempotency_key.clone()))
        {
            let existing = state
                .releases
                .get(&(workspace, *id))
                .expect("idempotency release exists");
            return if release_identity(existing) == release_identity(&request.release) {
                Ok(existing.clone())
            } else {
                Err(ReleaseError::IdempotencyConflict)
            };
        }
        if let Some(existing) = state.releases.values().find(|existing| {
            existing.workspace_id == workspace
                && existing.project_id == request.release.project_id
                && existing.version == request.release.version
        }) {
            return if release_identity(existing) == release_identity(&request.release) {
                Ok(existing.clone())
            } else {
                Err(ReleaseError::VersionConflict)
            };
        }
        state
            .release_keys
            .insert((workspace, request.idempotency_key), request.release.id);
        state
            .releases
            .insert((workspace, request.release.id), request.release.clone());
        Ok(request.release)
    }

    async fn get_release(
        &self,
        workspace_id: Uuid,
        release_id: Uuid,
    ) -> Result<StudioReleaseRecord, ReleaseError> {
        self.state
            .read()
            .expect("release store lock")
            .releases
            .get(&(workspace_id, release_id))
            .cloned()
            .ok_or(ReleaseError::NotFound)
    }

    async fn list_releases(
        &self,
        workspace_id: Uuid,
        project_id: Uuid,
    ) -> Result<Vec<StudioReleaseRecord>, ReleaseError> {
        let mut releases = self
            .state
            .read()
            .expect("release store lock")
            .releases
            .values()
            .filter(|release| {
                release.workspace_id == workspace_id && release.project_id == project_id
            })
            .cloned()
            .collect::<Vec<_>>();
        releases.sort_by(|left, right| right.version.cmp(&left.version));
        Ok(releases)
    }

    async fn validate_environment(
        &self,
        _workspace_id: Uuid,
        _environment_id: Uuid,
    ) -> Result<(), ReleaseError> {
        Ok(())
    }

    async fn validate_target_entitlement(
        &self,
        _workspace_id: Uuid,
        _target: SnapshotTarget,
    ) -> Result<(), ReleaseError> {
        Ok(())
    }

    async fn validate_ingress_credentials(
        &self,
        _workspace_id: Uuid,
        _environment_id: Uuid,
        bindings: &[IngressBinding],
    ) -> Result<(), ReleaseError> {
        if bindings
            .iter()
            .any(|binding| binding.certificate_credential_id.is_some())
        {
            Err(ReleaseError::Invalid(
                "ingress_certificate_vault_unavailable".into(),
            ))
        } else {
            Ok(())
        }
    }

    async fn validate_promotion_order(
        &self,
        _workspace_id: Uuid,
        source_environment_id: Uuid,
        destination_environment_id: Uuid,
    ) -> Result<(), ReleaseError> {
        if source_environment_id == destination_environment_id {
            Err(ReleaseError::Invalid(
                "promotion_destination_must_differ".into(),
            ))
        } else {
            Ok(())
        }
    }

    async fn create_pending(
        &self,
        request: CreatePendingDeployment,
    ) -> Result<StudioDeploymentRecord, ReleaseError> {
        let mut state = self.state.write().expect("release store lock");
        let workspace = request.record.workspace_id;
        if let Some(id) = state
            .deployment_keys
            .get(&(workspace, request.idempotency_key.clone()))
        {
            let existing = state
                .deployments
                .get(&(workspace, *id))
                .expect("idempotency deployment exists");
            return if deployment_identity(existing) == deployment_identity(&request.record) {
                Ok(existing.clone())
            } else {
                Err(ReleaseError::IdempotencyConflict)
            };
        }
        let mut record = request.record;
        let registry_key = (workspace, record.project_id, record.entrypoint_id);
        record.agent_id = *state
            .registry
            .entry(registry_key)
            .or_insert(record.agent_id);
        for candidate in state.deployments.values() {
            if candidate.workspace_id != workspace
                || candidate.environment_id != record.environment_id
                || candidate.agent_id == record.agent_id
                || !(matches!(
                    candidate.status,
                    StudioDeploymentStatus::Pending | StudioDeploymentStatus::Activating
                ) || (candidate.status == StudioDeploymentStatus::Healthy && candidate.active))
            {
                continue;
            }
            for ingress in &record.binding_set.ingress {
                if candidate.binding_set.ingress.iter().any(|existing| {
                    existing.protocol == ingress.protocol && existing.route == ingress.route
                }) {
                    return Err(ReleaseError::Invalid("ingress_route_collision".into()));
                }
            }
        }
        let version_key = (record.agent_id, request.release_version);
        if let Some((version_id, release_id, build_id, artifact_checksum)) =
            state.versions.get(&version_key)
        {
            if *release_id != record.release_id
                || *build_id != record.build_id
                || *artifact_checksum != record.artifact_checksum
            {
                return Err(ReleaseError::VersionConflict);
            }
            record.agent_version_id = *version_id;
        } else {
            state.versions.insert(
                version_key,
                (
                    record.agent_version_id,
                    record.release_id,
                    record.build_id,
                    record.artifact_checksum.clone(),
                ),
            );
        }
        let previous = state
            .deployments
            .values()
            .filter(|deployment| {
                deployment.workspace_id == workspace
                    && deployment.agent_id == record.agent_id
                    && deployment.environment_id == record.environment_id
                    && deployment.active
            })
            .max_by_key(|deployment| deployment.deployment_revision);
        record.previous_deployment_id = previous.map(|deployment| deployment.id);
        record.deployment_revision = state
            .deployments
            .values()
            .filter(|deployment| {
                deployment.workspace_id == workspace
                    && deployment.agent_id == record.agent_id
                    && deployment.environment_id == record.environment_id
            })
            .map(|deployment| deployment.deployment_revision)
            .max()
            .unwrap_or(0)
            + 1;
        state
            .deployment_keys
            .insert((workspace, request.idempotency_key), record.id);
        state
            .deployments
            .insert((workspace, record.id), record.clone());
        Ok(record)
    }

    async fn mark_activating(
        &self,
        workspace_id: Uuid,
        deployment_id: Uuid,
        runtime_session_id: Uuid,
    ) -> Result<StudioDeploymentRecord, ReleaseError> {
        self.update_deployment(workspace_id, deployment_id, |record| {
            if record.status != StudioDeploymentStatus::Pending {
                return Err(ReleaseError::InvalidTransition);
            }
            record.status = StudioDeploymentStatus::Activating;
            record.runtime_session_id = Some(runtime_session_id);
            Ok(())
        })
    }

    async fn mark_healthy(
        &self,
        workspace_id: Uuid,
        deployment_id: Uuid,
    ) -> Result<StudioDeploymentRecord, ReleaseError> {
        let mut state = self.state.write().expect("release store lock");
        let identity = {
            let record = state
                .deployments
                .get(&(workspace_id, deployment_id))
                .ok_or(ReleaseError::NotFound)?;
            if record.status != StudioDeploymentStatus::Activating {
                return Err(ReleaseError::InvalidTransition);
            }
            (record.agent_id, record.environment_id)
        };
        for deployment in state.deployments.values_mut() {
            if deployment.workspace_id == workspace_id
                && deployment.agent_id == identity.0
                && deployment.environment_id == identity.1
            {
                deployment.active = deployment.id == deployment_id;
            }
        }
        let record = state
            .deployments
            .get_mut(&(workspace_id, deployment_id))
            .expect("deployment remains present");
        record.status = StudioDeploymentStatus::Healthy;
        record.updated_at = chrono::Utc::now().to_rfc3339();
        Ok(record.clone())
    }

    async fn mark_failed(
        &self,
        workspace_id: Uuid,
        deployment_id: Uuid,
        reason: String,
    ) -> Result<StudioDeploymentRecord, ReleaseError> {
        self.update_deployment(workspace_id, deployment_id, |record| {
            if !matches!(
                record.status,
                StudioDeploymentStatus::Pending | StudioDeploymentStatus::Activating
            ) {
                return Err(ReleaseError::InvalidTransition);
            }
            record.status = StudioDeploymentStatus::Failed;
            record.failure = Some(reason);
            record.active = false;
            Ok(())
        })
    }

    async fn get_deployment(
        &self,
        workspace_id: Uuid,
        deployment_id: Uuid,
    ) -> Result<StudioDeploymentRecord, ReleaseError> {
        self.state
            .read()
            .expect("release store lock")
            .deployments
            .get(&(workspace_id, deployment_id))
            .cloned()
            .ok_or(ReleaseError::NotFound)
    }

    async fn list_deployments(
        &self,
        workspace_id: Uuid,
        project_id: Option<Uuid>,
    ) -> Result<Vec<StudioDeploymentRecord>, ReleaseError> {
        let mut deployments = self
            .state
            .read()
            .expect("release store lock")
            .deployments
            .values()
            .filter(|deployment| {
                deployment.workspace_id == workspace_id
                    && project_id.is_none_or(|id| deployment.project_id == id)
            })
            .cloned()
            .collect::<Vec<_>>();
        deployments.sort_by(|left, right| right.deployed_at.cmp(&left.deployed_at));
        Ok(deployments)
    }

    async fn issue_external_deployment_challenge(
        &self,
        challenge: crate::external_deploy::ExternalDeploymentChallenge,
    ) -> Result<(), ReleaseError> {
        self.state
            .write()
            .expect("release store lock")
            .external_challenges
            .insert((challenge.workspace_id, challenge.id), challenge);
        Ok(())
    }

    async fn get_external_deployment_challenge(
        &self,
        workspace_id: Uuid,
        challenge_id: Uuid,
    ) -> Result<crate::external_deploy::ExternalDeploymentChallenge, ReleaseError> {
        self.state
            .read()
            .expect("release store lock")
            .external_challenges
            .get(&(workspace_id, challenge_id))
            .cloned()
            .ok_or(ReleaseError::NotFound)
    }

    async fn record_external_deployment_receipt(
        &self,
        receipt: crate::external_deploy::ExternalDeploymentReceipt,
    ) -> Result<crate::external_deploy::ExternalDeploymentReceipt, ReleaseError> {
        let mut state = self.state.write().expect("release store lock");
        if !state
            .external_challenges
            .contains_key(&(receipt.workspace_id, receipt.challenge_id))
        {
            return Err(ReleaseError::NotFound);
        }
        if state.external_receipts.values().any(|existing| {
            existing.workspace_id == receipt.workspace_id
                && existing.challenge_id == receipt.challenge_id
        }) {
            return Err(ReleaseError::IdempotencyConflict);
        }
        state
            .external_receipts
            .insert((receipt.workspace_id, receipt.id), receipt.clone());
        state
            .external_challenges
            .remove(&(receipt.workspace_id, receipt.challenge_id));
        Ok(receipt)
    }
}

impl MemoryReleaseDeploymentStore {
    fn update_deployment(
        &self,
        workspace_id: Uuid,
        deployment_id: Uuid,
        update: impl FnOnce(&mut StudioDeploymentRecord) -> Result<(), ReleaseError>,
    ) -> Result<StudioDeploymentRecord, ReleaseError> {
        let mut state = self.state.write().expect("release store lock");
        let record = state
            .deployments
            .get_mut(&(workspace_id, deployment_id))
            .ok_or(ReleaseError::NotFound)?;
        update(record)?;
        record.updated_at = chrono::Utc::now().to_rfc3339();
        Ok(record.clone())
    }
}

/// Caller-supplied release metadata after project/build selection.
#[derive(Debug, Clone)]
pub struct CreateReleaseFromBuild {
    pub version: semver::Version,
    pub name: String,
    pub warnings: Vec<String>,
    pub acknowledgements: Vec<String>,
    pub compatible_build_ids: Vec<Uuid>,
}

/// Validate that publication preserves the exact snapshot/build identity.
pub fn release_from_build(
    workspace: WorkspaceScope,
    actor_id: Uuid,
    snapshot: &StoredExecutionSnapshot,
    build: &PipelineBuildRecord,
    request: CreateReleaseFromBuild,
) -> Result<StudioReleaseRecord, ReleaseError> {
    let CreateReleaseFromBuild {
        version,
        name,
        warnings,
        acknowledgements,
        compatible_build_ids,
    } = request;
    if snapshot.workspace_id != workspace.id()
        || build.workspace_id != workspace.id()
        || build.snapshot_id != snapshot.id
        || build.snapshot_checksum != snapshot.snapshot_checksum
    {
        return Err(ReleaseError::NotFound);
    }
    let evidence = build
        .evidence
        .as_ref()
        .ok_or_else(|| ReleaseError::Invalid("build has no verification evidence".into()))?;
    if build.status != PipelineBuildStatus::Succeeded
        || !evidence.tests_passed
        || !evidence.protocol_smoke.passed()
    {
        return Err(ReleaseError::Invalid(
            "release requires a successful conformant build".into(),
        ));
    }
    if evidence.provenance.snapshot_checksum != snapshot.snapshot_checksum
        || evidence.provenance.source_checksum != snapshot.source_checksum
        || evidence.dependency_lock_checksum != snapshot.dependency_lock_checksum
    {
        return Err(ReleaseError::Invalid(
            "build provenance does not match the immutable snapshot".into(),
        ));
    }
    if name.trim().is_empty() {
        return Err(ReleaseError::Invalid("release name is required".into()));
    }
    if warnings.iter().any(|warning| {
        !acknowledgements
            .iter()
            .any(|acknowledgement| acknowledgement == warning)
    }) {
        return Err(ReleaseError::Invalid(
            "every release warning must be explicitly acknowledged".into(),
        ));
    }
    if !compatible_build_ids.contains(&build.id) {
        return Err(ReleaseError::Invalid(
            "selected release build is not in the compatible build set".into(),
        ));
    }
    Ok(StudioReleaseRecord {
        id: Uuid::now_v7(),
        workspace_id: workspace.id(),
        project_id: snapshot.project_id,
        snapshot_id: snapshot.id,
        snapshot_checksum: snapshot.snapshot_checksum.clone(),
        source_checksum: snapshot.source_checksum.clone(),
        dependency_lock_checksum: snapshot.dependency_lock_checksum.clone(),
        version,
        name,
        provenance: evidence.provenance.clone(),
        gate_evidence: ReleaseGateEvidence {
            build_id: build.id,
            tests_passed: evidence.tests_passed,
            protocol_smoke_passed: evidence.protocol_smoke.passed(),
            output_checksum: evidence.output.checksum_sha256.clone(),
            provenance: evidence.provenance.clone(),
        },
        warnings,
        acknowledgements,
        compatible_build_ids,
        created_by: actor_id,
        created_at: chrono::Utc::now().to_rfc3339(),
    })
}

fn release_identity(release: &StudioReleaseRecord) -> (Uuid, &semver::Version, &Sha256Digest) {
    (
        release.snapshot_id,
        &release.version,
        &release.gate_evidence.output_checksum,
    )
}

fn deployment_identity(record: &StudioDeploymentRecord) -> (Uuid, Uuid, Uuid, &Sha256Digest) {
    (
        record.release_id,
        record.build_id,
        record.environment_id,
        &record.binding_set.fingerprint,
    )
}

fn digest(value: &impl Serialize) -> Result<Sha256Digest, ReleaseError> {
    let bytes =
        serde_json::to_vec(value).map_err(|error| ReleaseError::Invalid(error.to_string()))?;
    Sha256Digest::new(hex::encode(Sha256::digest(bytes))).map_err(ReleaseError::Invalid)
}

fn empty_digest() -> Sha256Digest {
    Sha256Digest::new("0".repeat(64)).expect("fixed SHA-256 shape")
}

/// Stable failures safe to return from the Studio API.
#[derive(Debug, thiserror::Error)]
pub enum ReleaseError {
    #[error("release_or_deployment_not_found")]
    NotFound,
    #[error("release_invalid: {0}")]
    Invalid(String),
    #[error("release_version_already_points_to_different_content")]
    VersionConflict,
    #[error("idempotency_key_already_used_for_different_content")]
    IdempotencyConflict,
    #[error("deployment_state_transition_invalid")]
    InvalidTransition,
    #[error("release_store_error: {0}")]
    Store(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checksum(byte: char) -> Sha256Digest {
        Sha256Digest::new(byte.to_string().repeat(64)).unwrap()
    }

    fn sample_release(workspace_id: Uuid, project_id: Uuid) -> StudioReleaseRecord {
        let provenance = BuildProvenance {
            builder_id: "test-builder".into(),
            invocation_id: Uuid::now_v7(),
            snapshot_checksum: checksum('1'),
            source_checksum: checksum('2'),
            dependency_lock_checksum: checksum('3'),
            toolchain: "rustc-test".into(),
            started_at: "2026-08-23T00:00:00Z".into(),
            finished_at: "2026-08-23T00:01:00Z".into(),
        };
        let build_id = Uuid::now_v7();
        StudioReleaseRecord {
            id: Uuid::now_v7(),
            workspace_id,
            project_id,
            snapshot_id: Uuid::now_v7(),
            snapshot_checksum: checksum('1'),
            source_checksum: checksum('2'),
            dependency_lock_checksum: checksum('3'),
            version: semver::Version::new(1, 0, 0),
            name: "One".into(),
            provenance: provenance.clone(),
            gate_evidence: ReleaseGateEvidence {
                build_id,
                tests_passed: true,
                protocol_smoke_passed: true,
                output_checksum: checksum('4'),
                provenance,
            },
            warnings: Vec::new(),
            acknowledgements: Vec::new(),
            compatible_build_ids: vec![build_id],
            created_by: Uuid::now_v7(),
            created_at: "2026-08-23T00:02:00Z".into(),
        }
    }

    fn sample_deployment(
        release: &StudioReleaseRecord,
        agent_id: Uuid,
        environment_id: Uuid,
    ) -> StudioDeploymentRecord {
        let runtime = RuntimeBindingSet {
            workspace_id: release.workspace_id,
            slots: Vec::new(),
            bindings: Vec::new(),
            fingerprint: checksum('5'),
        };
        StudioDeploymentRecord {
            id: Uuid::now_v7(),
            workspace_id: release.workspace_id,
            release_id: release.id,
            build_id: release.gate_evidence.build_id,
            project_id: release.project_id,
            entrypoint_id: Uuid::now_v7(),
            entrypoint_manifest_checksum: checksum('6'),
            environment_id,
            agent_id,
            agent_version_id: Uuid::now_v7(),
            artifact_id: Uuid::now_v7(),
            artifact_checksum: release.gate_evidence.output_checksum.clone(),
            target: SnapshotTarget::Native,
            binding_set: DeploymentBindingSet::new(
                runtime,
                release.id,
                environment_id,
                DeploymentPolicyOverrides::default(),
            )
            .unwrap(),
            deployment_revision: 1,
            previous_deployment_id: None,
            promotion_source_deployment_id: None,
            rollback_of_deployment_id: None,
            runtime_session_id: None,
            status: StudioDeploymentStatus::Pending,
            active: false,
            failure: None,
            deployed_by: release.created_by,
            deployed_at: "2026-08-23T00:03:00Z".into(),
            updated_at: "2026-08-23T00:03:00Z".into(),
        }
    }

    #[test]
    fn deployment_binding_fingerprint_changes_with_environment() {
        let runtime = RuntimeBindingSet {
            workspace_id: Uuid::from_u128(1),
            slots: Vec::new(),
            bindings: Vec::new(),
            fingerprint: empty_digest(),
        };
        let first = DeploymentBindingSet::new(
            runtime.clone(),
            Uuid::from_u128(2),
            Uuid::from_u128(3),
            DeploymentPolicyOverrides::default(),
        )
        .unwrap();
        let second = DeploymentBindingSet::new(
            runtime,
            Uuid::from_u128(2),
            Uuid::from_u128(4),
            DeploymentPolicyOverrides::default(),
        )
        .unwrap();
        assert_ne!(first.fingerprint, second.fingerprint);
    }

    #[test]
    fn activation_ingress_round_trips_and_rejects_bad_routes_and_versions() {
        let runtime = RuntimeBindingSet {
            workspace_id: Uuid::from_u128(1),
            slots: Vec::new(),
            bindings: Vec::new(),
            fingerprint: empty_digest(),
        };
        let activation_id = Uuid::now_v7();
        let activation = ActivationBinding {
            id: activation_id,
            kind: ActivationKind::Api,
            content_mapping: BTreeMap::from([("text".into(), "message".into())]),
            deduplication_key: Some("request_id".into()),
            callback_url: Some("https://callbacks.example.test/result".into()),
        };
        let ingress = IngressBinding {
            activation_id,
            protocol: IngressProtocol::Http,
            protocol_version: "1".into(),
            route: "/agents/support".into(),
            authentication: IngressAuthenticationClass::ApiKey,
            certificate_credential_id: None,
            policy: IngressPolicy::default(),
        };
        let bindings = DeploymentBindingSet::new(
            runtime.clone(),
            Uuid::from_u128(2),
            Uuid::from_u128(3),
            DeploymentPolicyOverrides::default(),
        )
        .unwrap()
        .with_ingress(vec![activation.clone()], vec![ingress.clone()])
        .unwrap();
        assert_eq!(bindings.activations, vec![activation.clone()]);
        assert_eq!(bindings.ingress, vec![ingress.clone()]);

        let mut invalid = ingress.clone();
        invalid.route = "/../admin".into();
        assert!(
            DeploymentBindingSet::new(
                runtime.clone(),
                Uuid::from_u128(2),
                Uuid::from_u128(3),
                DeploymentPolicyOverrides::default(),
            )
            .unwrap()
            .with_ingress(vec![activation.clone()], vec![invalid])
            .is_err()
        );
        let mut invalid = ingress.clone();
        invalid.policy.allowed_networks = vec!["10.0.0.0/99".into()];
        assert!(
            DeploymentBindingSet::new(
                runtime.clone(),
                Uuid::from_u128(2),
                Uuid::from_u128(3),
                DeploymentPolicyOverrides::default(),
            )
            .unwrap()
            .with_ingress(vec![activation.clone()], vec![invalid])
            .is_err()
        );
        let mut invalid = ingress.clone();
        invalid.authentication = IngressAuthenticationClass::MutualTls;
        assert!(
            DeploymentBindingSet::new(
                runtime.clone(),
                Uuid::from_u128(2),
                Uuid::from_u128(3),
                DeploymentPolicyOverrides::default(),
            )
            .unwrap()
            .with_ingress(vec![activation.clone()], vec![invalid])
            .is_err()
        );
        let mut invalid = ingress;
        invalid.protocol_version = "99".into();
        assert!(
            DeploymentBindingSet::new(
                runtime,
                Uuid::from_u128(2),
                Uuid::from_u128(3),
                DeploymentPolicyOverrides::default(),
            )
            .unwrap()
            .with_ingress(vec![activation], vec![invalid])
            .is_err()
        );
    }

    #[tokio::test]
    async fn memory_store_hides_other_workspaces() {
        let store = MemoryReleaseDeploymentStore::default();
        assert!(matches!(
            store
                .get_release(Uuid::from_u128(2), Uuid::from_u128(3))
                .await,
            Err(ReleaseError::NotFound)
        ));
    }

    #[tokio::test]
    async fn release_retries_are_idempotent_and_versions_are_immutable() {
        let store = MemoryReleaseDeploymentStore::default();
        let workspace = Uuid::now_v7();
        let project = Uuid::now_v7();
        let release = sample_release(workspace, project);
        let first = store
            .publish(PublishRelease {
                idempotency_key: "publish-one".into(),
                release: release.clone(),
            })
            .await
            .unwrap();
        let mut retry = release.clone();
        retry.id = Uuid::now_v7();
        let second = store
            .publish(PublishRelease {
                idempotency_key: "publish-one".into(),
                release: retry,
            })
            .await
            .unwrap();
        assert_eq!(first.id, second.id);

        let mut conflicting = release;
        conflicting.id = Uuid::now_v7();
        conflicting.gate_evidence.output_checksum = checksum('9');
        assert!(matches!(
            store
                .publish(PublishRelease {
                    idempotency_key: "publish-two".into(),
                    release: conflicting,
                })
                .await,
            Err(ReleaseError::VersionConflict)
        ));
    }

    #[tokio::test]
    async fn failed_health_gate_preserves_the_previous_active_revision() {
        let store = MemoryReleaseDeploymentStore::default();
        let release = sample_release(Uuid::now_v7(), Uuid::now_v7());
        let agent = Uuid::now_v7();
        let environment = Uuid::now_v7();
        let first = store
            .create_pending(CreatePendingDeployment {
                idempotency_key: "deploy-one".into(),
                record: sample_deployment(&release, agent, environment),
                registry_name: "Agent".into(),
                registry_description: String::new(),
                release_version: release.version.clone(),
            })
            .await
            .unwrap();
        store
            .mark_activating(release.workspace_id, first.id, Uuid::now_v7())
            .await
            .unwrap();
        store
            .mark_healthy(release.workspace_id, first.id)
            .await
            .unwrap();

        let second = store
            .create_pending(CreatePendingDeployment {
                idempotency_key: "deploy-two".into(),
                record: sample_deployment(&release, agent, environment),
                registry_name: "Agent".into(),
                registry_description: String::new(),
                release_version: release.version.clone(),
            })
            .await
            .unwrap();
        assert_eq!(second.previous_deployment_id, Some(first.id));
        store
            .mark_failed(release.workspace_id, second.id, "unhealthy".into())
            .await
            .unwrap();
        assert!(
            store
                .get_deployment(release.workspace_id, first.id)
                .await
                .unwrap()
                .active
        );
        assert!(
            !store
                .get_deployment(release.workspace_id, second.id)
                .await
                .unwrap()
                .active
        );
    }
}
