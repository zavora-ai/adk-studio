//! Progressive pipeline configuration and verifiable build evidence.
//!
//! Pipeline choices are operational metadata. They deliberately never enter an
//! execution snapshot checksum: every executor receives the same immutable
//! snapshot and must prove which checksum it consumed.

use adk_studio_core::{ExecutionSnapshotContent, Sha256Digest, SnapshotTarget};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    path::Path,
    sync::RwLock,
    time::Duration,
};
use tokio::io::AsyncReadExt;
use uuid::Uuid;

/// Path of the native executable inside a native build's output artifact.
pub const NATIVE_EXECUTABLE_PATH: &str = "bin/studio_generated_target";

/// Largest worker-written result the host will read. A result carries one
/// stripped executable as base64, well under this; a file past the cap is
/// not a build result, whatever wrote it.
const MAX_WORKER_RESULT_BYTES: u64 = 256 * 1024 * 1024;

/// Suggested starting point for an editable pipeline strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PipelinePreset {
    Simple,
    Platform,
    Governed,
    External,
}

/// When Studio should create an immutable execution snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotAutomation {
    OnRun,
    OnRelease,
    Manual,
}

/// Definition/source emitter selected independently from execution location.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmitterKind {
    Automatic,
    ManagedDefinition,
    NativeRust,
}

/// Where a target is built. External means developer-owned CI/CD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildExecutor {
    Local,
    Enterprise,
    External,
}

/// Where an interactive target runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunLocation {
    Local,
    EnterprisePreview,
    External,
}

/// Which system owns deployment after a compatible artifact is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeploymentController {
    None,
    Enterprise,
    External,
}

/// Evidence gate required before a selected operation or destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PipelineGate {
    Validate,
    Tests,
    Evaluation,
    Approval,
    Provenance,
    ProtocolSmoke,
}

fn default_strategy_version() -> u16 {
    1
}

fn default_snapshot_automation() -> SnapshotAutomation {
    SnapshotAutomation::OnRun
}

fn default_emitter() -> EmitterKind {
    EmitterKind::Automatic
}

fn default_build_executor() -> BuildExecutor {
    BuildExecutor::Local
}

fn default_run_location() -> RunLocation {
    RunLocation::Local
}

fn default_deployment_controller() -> DeploymentController {
    DeploymentController::None
}

/// Editable operational defaults for one project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PipelineStrategy {
    #[serde(default = "default_strategy_version")]
    pub schema_version: u16,
    pub preset: PipelinePreset,
    #[serde(default = "default_snapshot_automation")]
    pub snapshot: SnapshotAutomation,
    #[serde(default = "default_emitter")]
    pub emitter: EmitterKind,
    #[serde(default = "default_build_executor")]
    pub build_executor: BuildExecutor,
    #[serde(default = "default_run_location")]
    pub run_location: RunLocation,
    #[serde(default = "default_deployment_controller")]
    pub deployment_controller: DeploymentController,
    #[serde(default)]
    pub gates: BTreeSet<PipelineGate>,
}

impl Default for PipelineStrategy {
    fn default() -> Self {
        Self::for_preset(PipelinePreset::Simple)
    }
}

impl PipelineStrategy {
    /// Initialize editable defaults for a preset.
    pub fn for_preset(preset: PipelinePreset) -> Self {
        let mut strategy = Self {
            schema_version: 1,
            preset,
            snapshot: SnapshotAutomation::OnRun,
            emitter: EmitterKind::Automatic,
            build_executor: BuildExecutor::Local,
            run_location: RunLocation::Local,
            deployment_controller: DeploymentController::None,
            gates: BTreeSet::from([PipelineGate::Validate]),
        };
        match preset {
            PipelinePreset::Simple => {}
            PipelinePreset::Platform => {
                strategy.build_executor = BuildExecutor::Enterprise;
                strategy.run_location = RunLocation::EnterprisePreview;
                strategy.deployment_controller = DeploymentController::Enterprise;
                strategy.gates.insert(PipelineGate::Tests);
                strategy.gates.insert(PipelineGate::ProtocolSmoke);
            }
            PipelinePreset::Governed => {
                strategy.snapshot = SnapshotAutomation::OnRelease;
                strategy.build_executor = BuildExecutor::Enterprise;
                strategy.run_location = RunLocation::EnterprisePreview;
                strategy.deployment_controller = DeploymentController::Enterprise;
                strategy.gates.extend([
                    PipelineGate::Tests,
                    PipelineGate::Evaluation,
                    PipelineGate::Approval,
                    PipelineGate::Provenance,
                    PipelineGate::ProtocolSmoke,
                ]);
            }
            PipelinePreset::External => {
                strategy.snapshot = SnapshotAutomation::Manual;
                strategy.build_executor = BuildExecutor::External;
                strategy.run_location = RunLocation::External;
                strategy.deployment_controller = DeploymentController::External;
                strategy.gates.insert(PipelineGate::Provenance);
                strategy.gates.insert(PipelineGate::ProtocolSmoke);
            }
        }
        strategy
    }

    /// Reject unknown strategy versions and internally inconsistent choices.
    pub fn validate(&self) -> Result<(), PipelineError> {
        if self.schema_version != 1 {
            return Err(PipelineError::InvalidStrategy(format!(
                "unsupported pipeline schema version {}",
                self.schema_version
            )));
        }
        if self.deployment_controller == DeploymentController::Enterprise
            && self.run_location == RunLocation::External
            && !self.gates.contains(&PipelineGate::Provenance)
        {
            return Err(PipelineError::InvalidStrategy(
                "Enterprise deployment of an externally run artifact requires provenance".into(),
            ));
        }
        Ok(())
    }
}

/// One operation may select compatible infrastructure without changing defaults.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PipelineOperationOverrides {
    pub emitter: Option<EmitterKind>,
    pub build_executor: Option<BuildExecutor>,
    pub run_location: Option<RunLocation>,
    pub deployment_controller: Option<DeploymentController>,
}

/// Effective operational choices recorded on a build/run/deployment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectivePipeline {
    pub emitter: EmitterKind,
    pub build_executor: BuildExecutor,
    pub run_location: RunLocation,
    pub deployment_controller: DeploymentController,
}

/// Resolve optional choices after the API has made the authorization decision.
pub fn resolve_operation_pipeline(
    strategy: &PipelineStrategy,
    overrides: &PipelineOperationOverrides,
    overrides_authorized: bool,
) -> Result<EffectivePipeline, PipelineError> {
    strategy.validate()?;
    let has_override = overrides.emitter.is_some()
        || overrides.build_executor.is_some()
        || overrides.run_location.is_some()
        || overrides.deployment_controller.is_some();
    if has_override && !overrides_authorized {
        return Err(PipelineError::OverrideDenied);
    }
    Ok(EffectivePipeline {
        emitter: overrides.emitter.unwrap_or(strategy.emitter),
        build_executor: overrides.build_executor.unwrap_or(strategy.build_executor),
        run_location: overrides.run_location.unwrap_or(strategy.run_location),
        deployment_controller: overrides
            .deployment_controller
            .unwrap_or(strategy.deployment_controller),
    })
}

/// Secret-free command placed on a local process boundary or Enterprise queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildWorkerRequest {
    pub operation_id: Uuid,
    pub workspace_id: Uuid,
    pub snapshot_artifact_id: Uuid,
    pub snapshot_checksum: Sha256Digest,
    pub entrypoint_id: Uuid,
    pub emitter: EmitterKind,
    pub output_prefix: String,
}

/// Result emitted by an isolated local or ephemeral Enterprise build worker.
/// Parsed strictly: a result with fields this host does not know is not one
/// this host wrote the contract for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildWorkerResult {
    pub operation_id: Uuid,
    pub build_id: String,
    pub evidence: BuildEvidence,
    /// Exact output files returned across the isolated worker boundary. The
    /// host persists these in private artifact storage before marking success.
    pub output_files_base64: BTreeMap<String, String>,
}

/// Durable terminal file written by a scale-to-zero build worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum BuildWorkerOutcome {
    Succeeded { result: Box<BuildWorkerResult> },
    Failed { error: String },
}

/// Checksum-addressed file inside a source or output artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactFile {
    pub path: String,
    pub checksum_sha256: Sha256Digest,
    pub size_bytes: u64,
}

/// Content-addressed artifact manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactManifest {
    pub media_type: String,
    pub checksum_sha256: Sha256Digest,
    pub files: Vec<ArtifactFile>,
}

/// One CycloneDX-style dependency component locked by the snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SbomComponent {
    pub kind: String,
    pub name: String,
    pub version: String,
    pub checksum_sha256: Option<Sha256Digest>,
}

/// Minimal machine-readable SBOM tied to the immutable dependency lock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildSbom {
    pub format: String,
    pub spec_version: String,
    pub components: Vec<SbomComponent>,
}

/// Provider-free protocol conformance result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolSmokeEvidence {
    pub protocol_version: String,
    pub handshake: bool,
    pub entrypoint_discovery: bool,
    pub scripted_turn: bool,
    pub cancellation: bool,
    pub shutdown: bool,
}

impl ProtocolSmokeEvidence {
    /// Whether every required generated-target interaction passed.
    pub fn passed(&self) -> bool {
        self.handshake
            && self.entrypoint_discovery
            && self.scripted_turn
            && self.cancellation
            && self.shutdown
    }
}

/// SLSA-shaped provenance without environment bindings or credentials.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildProvenance {
    pub builder_id: String,
    pub invocation_id: Uuid,
    pub snapshot_checksum: Sha256Digest,
    pub source_checksum: Sha256Digest,
    pub dependency_lock_checksum: Sha256Digest,
    pub toolchain: String,
    pub started_at: String,
    pub finished_at: String,
}

/// Evidence required before Enterprise may call a build verified.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildEvidence {
    pub source: ArtifactManifest,
    pub output: ArtifactManifest,
    pub dependency_lock_checksum: Sha256Digest,
    pub sbom: BuildSbom,
    pub provenance: BuildProvenance,
    pub protocol_smoke: ProtocolSmokeEvidence,
    pub tests_passed: bool,
    pub redacted_logs_checksum: Sha256Digest,
}

/// Time-limited expected identity handed to developer-owned CI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalBuildChallenge {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub snapshot_id: Uuid,
    pub snapshot_checksum: Sha256Digest,
    pub source_checksum: Sha256Digest,
    pub dependency_lock_checksum: Sha256Digest,
    pub nonce: String,
    pub trusted_signing_key_id: String,
    pub trusted_public_key_base64: String,
    pub expires_at: String,
}

/// Signed evidence returned by external CI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalBuildRegistration {
    pub challenge_id: Uuid,
    pub snapshot_checksum: Sha256Digest,
    pub output_checksum: Sha256Digest,
    pub evidence: BuildEvidence,
    pub signing_key_id: String,
    pub public_key_base64: String,
    pub signature_base64: String,
}

#[derive(Serialize)]
struct SignedRegistration<'a> {
    challenge_id: Uuid,
    nonce: &'a str,
    snapshot_checksum: &'a Sha256Digest,
    output_checksum: &'a Sha256Digest,
    evidence: &'a BuildEvidence,
    signing_key_id: &'a str,
}

/// Canonical bytes an external CI system signs with Ed25519.
pub fn external_registration_signing_bytes(
    challenge: &ExternalBuildChallenge,
    registration: &ExternalBuildRegistration,
) -> Result<Vec<u8>, PipelineError> {
    serde_json::to_vec(&SignedRegistration {
        challenge_id: registration.challenge_id,
        nonce: &challenge.nonce,
        snapshot_checksum: &registration.snapshot_checksum,
        output_checksum: &registration.output_checksum,
        evidence: &registration.evidence,
        signing_key_id: &registration.signing_key_id,
    })
    .map_err(|error| PipelineError::Evidence(error.to_string()))
}

/// Verification status of evidence that arrived from outside Enterprise:
/// external CI build evidence and external deployment receipts.
///
/// There is deliberately no `verified` status. The key that signs external
/// evidence is supplied by the same caller that submits it, so a valid
/// signature shows only that the evidence was not changed after signing, never
/// that an independent party produced or checked it. External evidence
/// therefore never satisfies a gate that requires independent verification: a
/// build carrying it is never `succeeded` (see
/// [`PipelineBuildRecord::check_external_evidence_status`]), and Run, Preview,
/// release, and deployment all require `succeeded`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ExternalVerification {
    /// Every check passed, under a signing key the caller chose. Records
    /// written before this status existed stored it as `verified`; they read
    /// back as self-attested, which is what they always were.
    #[serde(alias = "verified")]
    SelfAttested { signing_key_id: String },
    /// At least one check failed; each reason names one failed check.
    Unverified { reasons: Vec<String> },
}

/// Lifecycle of one build attempt. Retries create another immutable identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PipelineBuildStatus {
    Queued,
    Building,
    Succeeded,
    Failed,
    /// Registered by developer-owned CI; `external_verification` says whether
    /// its evidence was self-attested or failed a check. No gate accepts it.
    Unverified,
}

/// Durable-shape build record used by local and Enterprise hosts.
///
/// Every read goes through a private stored form, so a record written before
/// external evidence was self-attested reads back as what it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredPipelineBuildRecord")]
pub struct PipelineBuildRecord {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub snapshot_id: Uuid,
    pub snapshot_checksum: Sha256Digest,
    pub entrypoint_id: Uuid,
    pub effective_pipeline: EffectivePipeline,
    pub status: PipelineBuildStatus,
    pub worker_request: Option<BuildWorkerRequest>,
    pub evidence: Option<BuildEvidence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_artifact_id: Option<Uuid>,
    /// Present only on a build registered by developer-owned CI. Such a build
    /// is always `unverified`, whatever this says.
    pub external_verification: Option<ExternalVerification>,
    pub created_by: Uuid,
    pub created_at: String,
    pub finished_at: Option<String>,
}

impl PipelineBuildRecord {
    /// Refuse a record that claims success on external evidence.
    ///
    /// Run, Preview, release, and deployment all require `succeeded`, so this
    /// is what keeps self-attested or failed external evidence from ever
    /// passing a gate that needs independent verification. Every build store
    /// calls it before it writes.
    pub fn check_external_evidence_status(&self) -> Result<(), PipelineError> {
        if self.external_verification.is_some() && self.status == PipelineBuildStatus::Succeeded {
            return Err(PipelineError::Evidence(
                "a build carrying external evidence is self-attested and is never succeeded".into(),
            ));
        }
        Ok(())
    }
}

/// Stored form of [`PipelineBuildRecord`], converted on every read.
#[derive(Deserialize)]
struct StoredPipelineBuildRecord {
    id: Uuid,
    workspace_id: Uuid,
    snapshot_id: Uuid,
    snapshot_checksum: Sha256Digest,
    entrypoint_id: Uuid,
    effective_pipeline: EffectivePipeline,
    status: PipelineBuildStatus,
    worker_request: Option<BuildWorkerRequest>,
    evidence: Option<BuildEvidence>,
    #[serde(default)]
    output_artifact_id: Option<Uuid>,
    external_verification: Option<ExternalVerification>,
    created_by: Uuid,
    created_at: String,
    finished_at: Option<String>,
}

impl From<StoredPipelineBuildRecord> for PipelineBuildRecord {
    fn from(stored: StoredPipelineBuildRecord) -> Self {
        // Before external evidence was self-attested, an external build that
        // passed every check was stored `succeeded` (and `verified`). Its key
        // was chosen by its own caller, so it reads back `unverified` and no
        // gate accepts it.
        let status = if stored.external_verification.is_some()
            && stored.status == PipelineBuildStatus::Succeeded
        {
            PipelineBuildStatus::Unverified
        } else {
            stored.status
        };
        Self {
            id: stored.id,
            workspace_id: stored.workspace_id,
            snapshot_id: stored.snapshot_id,
            snapshot_checksum: stored.snapshot_checksum,
            entrypoint_id: stored.entrypoint_id,
            effective_pipeline: stored.effective_pipeline,
            status,
            worker_request: stored.worker_request,
            evidence: stored.evidence,
            output_artifact_id: stored.output_artifact_id,
            external_verification: stored.external_verification,
            created_by: stored.created_by,
            created_at: stored.created_at,
            finished_at: stored.finished_at,
        }
    }
}

/// Export returned to developer-owned CI. Files are the exact locked source,
/// and the one-time challenge binds any returned evidence to this snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalBuildExport {
    pub challenge: ExternalBuildChallenge,
    pub source_manifest: ArtifactManifest,
    pub files_base64: BTreeMap<String, String>,
}

/// Workspace-scoped orchestration state for the standalone host. The Enterprise
/// adapter persists the same serialized records in PostgreSQL/S3.
#[derive(Default)]
pub struct PipelineBuildManager {
    builds: RwLock<BTreeMap<Uuid, Vec<PipelineBuildRecord>>>,
    challenges: RwLock<BTreeMap<Uuid, ExternalBuildChallenge>>,
    outputs: RwLock<BTreeMap<(Uuid, Uuid), BTreeMap<String, String>>>,
}

/// Persistence boundary shared by standalone memory and Enterprise Postgres.
#[async_trait::async_trait]
pub trait PipelineBuildStore: Send + Sync {
    async fn record(&self, record: PipelineBuildRecord) -> Result<(), PipelineError>;
    async fn replace(&self, record: PipelineBuildRecord) -> Result<(), PipelineError>;
    async fn get(&self, workspace_id: Uuid, id: Uuid)
    -> Result<PipelineBuildRecord, PipelineError>;
    async fn list(
        &self,
        workspace_id: Uuid,
        snapshot_id: Uuid,
    ) -> Result<Vec<PipelineBuildRecord>, PipelineError>;
    async fn persist_output_artifact(
        &self,
        workspace_id: Uuid,
        build_id: Uuid,
        checksum: &Sha256Digest,
        files_base64: &BTreeMap<String, String>,
    ) -> Result<Uuid, PipelineError>;
    async fn load_output_artifact(
        &self,
        workspace_id: Uuid,
        artifact_id: Uuid,
    ) -> Result<BTreeMap<String, String>, PipelineError>;
    async fn issue_challenge(&self, challenge: ExternalBuildChallenge)
    -> Result<(), PipelineError>;
    async fn consume_challenge(
        &self,
        workspace_id: Uuid,
        challenge_id: Uuid,
    ) -> Result<ExternalBuildChallenge, PipelineError>;
}

#[async_trait::async_trait]
impl PipelineBuildStore for PipelineBuildManager {
    /// Record a queued or already completed build attempt.
    async fn record(&self, record: PipelineBuildRecord) -> Result<(), PipelineError> {
        record.check_external_evidence_status()?;
        self.builds
            .write()
            .expect("pipeline build lock")
            .entry(record.workspace_id)
            .or_default()
            .push(record);
        Ok(())
    }

    /// Replace one workspace-scoped build after a worker result arrives.
    async fn replace(&self, record: PipelineBuildRecord) -> Result<(), PipelineError> {
        record.check_external_evidence_status()?;
        let mut all = self.builds.write().expect("pipeline build lock");
        let existing = all
            .get_mut(&record.workspace_id)
            .and_then(|rows| rows.iter_mut().find(|candidate| candidate.id == record.id))
            .ok_or(PipelineError::NotFound)?;
        *existing = record;
        Ok(())
    }

    /// Get one build without disclosing whether it exists in another workspace.
    async fn get(
        &self,
        workspace_id: Uuid,
        id: Uuid,
    ) -> Result<PipelineBuildRecord, PipelineError> {
        self.builds
            .read()
            .expect("pipeline build lock")
            .get(&workspace_id)
            .and_then(|rows| rows.iter().find(|record| record.id == id))
            .cloned()
            .ok_or(PipelineError::NotFound)
    }

    /// List build attempts for one exact snapshot inside one workspace.
    async fn list(
        &self,
        workspace_id: Uuid,
        snapshot_id: Uuid,
    ) -> Result<Vec<PipelineBuildRecord>, PipelineError> {
        Ok(self
            .builds
            .read()
            .expect("pipeline build lock")
            .get(&workspace_id)
            .into_iter()
            .flatten()
            .filter(|record| record.snapshot_id == snapshot_id)
            .cloned()
            .collect())
    }

    async fn persist_output_artifact(
        &self,
        workspace_id: Uuid,
        _build_id: Uuid,
        checksum: &Sha256Digest,
        files_base64: &BTreeMap<String, String>,
    ) -> Result<Uuid, PipelineError> {
        require_output_checksum(checksum, files_base64)?;
        let artifact_id = Uuid::now_v7();
        self.outputs
            .write()
            .expect("pipeline output lock")
            .insert((workspace_id, artifact_id), files_base64.clone());
        Ok(artifact_id)
    }

    async fn load_output_artifact(
        &self,
        workspace_id: Uuid,
        artifact_id: Uuid,
    ) -> Result<BTreeMap<String, String>, PipelineError> {
        self.outputs
            .read()
            .expect("pipeline output lock")
            .get(&(workspace_id, artifact_id))
            .cloned()
            .ok_or(PipelineError::NotFound)
    }

    /// Store a one-time external verification challenge.
    async fn issue_challenge(
        &self,
        challenge: ExternalBuildChallenge,
    ) -> Result<(), PipelineError> {
        self.challenges
            .write()
            .expect("external challenge lock")
            .insert(challenge.id, challenge);
        Ok(())
    }

    /// Consume a challenge. A retry cannot replay the same signed result.
    async fn consume_challenge(
        &self,
        workspace_id: Uuid,
        challenge_id: Uuid,
    ) -> Result<ExternalBuildChallenge, PipelineError> {
        let mut challenges = self.challenges.write().expect("external challenge lock");
        let challenge = challenges
            .get(&challenge_id)
            .filter(|challenge| challenge.workspace_id == workspace_id)
            .cloned()
            .ok_or(PipelineError::NotFound)?;
        challenges.remove(&challenge_id);
        Ok(challenge)
    }
}

/// Check identity, checksum, provenance, conformance, and Ed25519 signature.
/// Evidence that passes every check is self-attested, never verified: the
/// challenge's trusted key is the one its own caller supplied at export.
pub fn verify_external_build(
    challenge: &ExternalBuildChallenge,
    registration: &ExternalBuildRegistration,
    now: &str,
) -> ExternalVerification {
    let mut reasons = Vec::new();
    if registration.challenge_id != challenge.id {
        reasons.push("challenge_mismatch".into());
    }
    if registration.signing_key_id != challenge.trusted_signing_key_id
        || registration.public_key_base64 != challenge.trusted_public_key_base64
    {
        reasons.push("signing_identity_untrusted".into());
    }
    match (
        chrono::DateTime::parse_from_rfc3339(now),
        chrono::DateTime::parse_from_rfc3339(&challenge.expires_at),
    ) {
        (Ok(now), Ok(expires_at)) if now > expires_at => reasons.push("challenge_expired".into()),
        (Ok(_), Ok(_)) => {}
        _ => reasons.push("challenge_time_invalid".into()),
    }
    if registration.snapshot_checksum != challenge.snapshot_checksum
        || registration.evidence.provenance.snapshot_checksum != challenge.snapshot_checksum
    {
        reasons.push("snapshot_checksum_mismatch".into());
    }
    if registration.evidence.provenance.source_checksum != challenge.source_checksum {
        reasons.push("source_checksum_mismatch".into());
    }
    if registration.evidence.dependency_lock_checksum != challenge.dependency_lock_checksum
        || registration.evidence.provenance.dependency_lock_checksum
            != challenge.dependency_lock_checksum
    {
        reasons.push("dependency_lock_mismatch".into());
    }
    if registration.output_checksum != registration.evidence.output.checksum_sha256 {
        reasons.push("output_checksum_mismatch".into());
    }
    if registration.evidence.sbom.components.is_empty() {
        reasons.push("sbom_missing".into());
    }
    if registration
        .evidence
        .provenance
        .builder_id
        .trim()
        .is_empty()
    {
        reasons.push("provenance_missing".into());
    }
    if !registration.evidence.tests_passed || !registration.evidence.protocol_smoke.passed() {
        reasons.push("conformance_failed".into());
    }
    let signature_valid = (|| {
        let key: [u8; 32] = STANDARD
            .decode(&registration.public_key_base64)
            .ok()?
            .try_into()
            .ok()?;
        let signature: [u8; 64] = STANDARD
            .decode(&registration.signature_base64)
            .ok()?
            .try_into()
            .ok()?;
        let key = VerifyingKey::from_bytes(&key).ok()?;
        let signature = Signature::from_bytes(&signature);
        let bytes = external_registration_signing_bytes(challenge, registration).ok()?;
        key.verify(&bytes, &signature).ok()
    })()
    .is_some();
    if !signature_valid {
        reasons.push("signature_invalid".into());
    }
    if reasons.is_empty() {
        ExternalVerification::SelfAttested {
            signing_key_id: registration.signing_key_id.clone(),
        }
    } else {
        ExternalVerification::Unverified { reasons }
    }
}

/// Build a dependency SBOM from the exact snapshot lock.
pub fn snapshot_sbom(snapshot: &ExecutionSnapshotContent) -> BuildSbom {
    let mut components = vec![SbomComponent {
        kind: "library".into(),
        name: "adk-rust".into(),
        version: snapshot.dependency_lock.adk_version.to_string(),
        checksum_sha256: None,
    }];
    components.extend(
        snapshot
            .dependency_lock
            .components
            .values()
            .map(|component| SbomComponent {
                kind: "studio-component".into(),
                name: component.component_id.to_string(),
                version: component.adk_version.to_string(),
                checksum_sha256: Some(component.source_checksum.clone()),
            }),
    );
    components.extend(
        snapshot
            .dependency_lock
            .resources
            .values()
            .map(|resource| SbomComponent {
                kind: format!("{:?}", resource.resource_kind).to_lowercase(),
                name: resource.resource_key.clone(),
                version: resource.version.to_string(),
                checksum_sha256: Some(resource.source_checksum.clone()),
            }),
    );
    BuildSbom {
        format: "CycloneDX".into(),
        spec_version: "1.6".into(),
        components,
    }
}

/// Create a checksum-addressed manifest from named artifact bytes.
pub fn artifact_manifest(
    media_type: impl Into<String>,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<ArtifactManifest, PipelineError> {
    let manifest_files = files
        .iter()
        .map(|(path, bytes)| ArtifactFile {
            path: path.clone(),
            checksum_sha256: digest(bytes),
            size_bytes: bytes.len() as u64,
        })
        .collect::<Vec<_>>();
    Ok(ArtifactManifest {
        media_type: media_type.into(),
        checksum_sha256: manifest_files_checksum(&manifest_files)?,
        files: manifest_files,
    })
}

/// The manifest checksum covers the file list — paths, sizes, and per-file
/// digests — and not the media type.
fn manifest_files_checksum(files: &[ArtifactFile]) -> Result<Sha256Digest, PipelineError> {
    let canonical =
        serde_json::to_vec(files).map_err(|error| PipelineError::Evidence(error.to_string()))?;
    Ok(digest(&canonical))
}

fn decode_output_files(
    files_base64: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, Vec<u8>>, PipelineError> {
    files_base64
        .iter()
        .map(|(path, encoded)| {
            STANDARD
                .decode(encoded)
                .map(|bytes| (path.clone(), bytes))
                .map_err(|error| {
                    PipelineError::Evidence(format!(
                        "build output `{path}` is not valid base64: {error}"
                    ))
                })
        })
        .collect()
}

/// Decode a worker's output files and prove they are the ones its evidence
/// describes. The manifest recomputed from the bytes must equal the recorded
/// one exactly: same paths, sizes, and checksums. The media type is the
/// evidence's own label, not something the bytes can confirm. The worker
/// reported both files and evidence, and only agreement between them means
/// anything.
pub fn verified_output_files(
    evidence: &BuildEvidence,
    files_base64: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, Vec<u8>>, PipelineError> {
    let files = decode_output_files(files_base64)?;
    let recomputed = artifact_manifest(evidence.output.media_type.clone(), &files)?;
    if recomputed != evidence.output {
        return Err(PipelineError::Evidence(
            "build output files do not match the build evidence".into(),
        ));
    }
    Ok(files)
}

/// Checksum of an output file set, computed from the bytes themselves.
pub fn output_files_checksum(
    files_base64: &BTreeMap<String, String>,
) -> Result<Sha256Digest, PipelineError> {
    let files = decode_output_files(files_base64)?;
    let manifest_files = files
        .iter()
        .map(|(path, bytes)| ArtifactFile {
            path: path.clone(),
            checksum_sha256: digest(bytes),
            size_bytes: bytes.len() as u64,
        })
        .collect::<Vec<_>>();
    manifest_files_checksum(&manifest_files)
}

/// A store persists files under a checksum only when the bytes produce it.
/// The self-reported value is a claim; this is the check.
pub fn require_output_checksum(
    checksum: &Sha256Digest,
    files_base64: &BTreeMap<String, String>,
) -> Result<(), PipelineError> {
    let recomputed = output_files_checksum(files_base64)?;
    if recomputed != *checksum {
        return Err(PipelineError::Evidence(
            "build output files do not match the checksum the worker reported".into(),
        ));
    }
    Ok(())
}

/// Load a native build's executable from private artifact storage and prove
/// it is the one the build evidence describes. A managed build has no
/// executable. Every launch of a persisted build goes through here, so no
/// route can run bytes that were never checked.
pub async fn load_verified_native_binary(
    store: &dyn PipelineBuildStore,
    workspace_id: Uuid,
    build: &PipelineBuildRecord,
    target: SnapshotTarget,
) -> Result<Option<Vec<u8>>, PipelineError> {
    if target != SnapshotTarget::Native {
        return Ok(None);
    }
    if build.workspace_id != workspace_id {
        return Err(PipelineError::NotFound);
    }
    let evidence = build.evidence.as_ref().ok_or_else(|| {
        PipelineError::Evidence("run_build_artifact_missing: build has no evidence".into())
    })?;
    let artifact_id = build.output_artifact_id.ok_or_else(|| {
        PipelineError::Evidence("run_build_artifact_missing: verified build has no artifact".into())
    })?;
    let files_base64 = store
        .load_output_artifact(workspace_id, artifact_id)
        .await?;
    let mut files = verified_output_files(evidence, &files_base64)?;
    files
        .remove(NATIVE_EXECUTABLE_PATH)
        .map(Some)
        .ok_or_else(|| {
            PipelineError::Evidence(
                "run_build_artifact_invalid: native executable is missing".into(),
            )
        })
}

/// Read a JSON file a worker wrote. The read stops at the cap, so a file
/// that keeps growing is refused rather than loaded, and parsing is strict
/// because the worker types deny unknown fields. `None` means the file is
/// not there yet.
pub async fn read_worker_json<T: serde::de::DeserializeOwned>(
    path: &Path,
) -> Result<Option<T>, PipelineError> {
    read_worker_json_capped(path, MAX_WORKER_RESULT_BYTES).await
}

async fn read_worker_json_capped<T: serde::de::DeserializeOwned>(
    path: &Path,
    cap: u64,
) -> Result<Option<T>, PipelineError> {
    let file = match tokio::fs::File::open(path).await {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(pipeline_backend(error)),
    };
    let mut bytes = Vec::new();
    file.take(cap.saturating_add(1))
        .read_to_end(&mut bytes)
        .await
        .map_err(pipeline_backend)?;
    if bytes.len() as u64 > cap {
        return Err(PipelineError::Evidence(format!(
            "worker result `{}` is over the {cap} byte limit",
            path.display()
        )));
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(pipeline_backend)
}

/// Environment a build subprocess may inherit: toolchain discovery, caches,
/// proxies, and TLS roots. Nothing here names a database, a vault, a session
/// secret, or a payment credential, and nothing else is passed through.
const BUILD_ENVIRONMENT_ALLOWLIST: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "RUSTUP_HOME",
    "CARGO_HOME",
    "CARGO_NET_OFFLINE",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "STUDIO_BUILD_CACHE",
    "SDKROOT",
    "DEVELOPER_DIR",
];

/// Clear a build command's environment and pass through only the allowlist.
/// Cargo runs build scripts, and the worker runs tenant code for its smoke
/// test: both see the toolchain, neither sees the host's secrets.
pub(crate) fn apply_build_environment(command: &mut tokio::process::Command) {
    command.env_clear();
    for key in BUILD_ENVIRONMENT_ALLOWLIST {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
}

struct BuildEvidenceInput<'a> {
    snapshot: &'a ExecutionSnapshotContent,
    source_files: &'a BTreeMap<String, Vec<u8>>,
    output_files: &'a BTreeMap<String, Vec<u8>>,
    builder_id: &'a str,
    invocation_id: Uuid,
    started_at: String,
    finished_at: String,
    redacted_log: &'a str,
    tests_passed: bool,
    protocol_smoke: ProtocolSmokeEvidence,
}

fn build_evidence(input: BuildEvidenceInput<'_>) -> Result<BuildEvidence, PipelineError> {
    Ok(BuildEvidence {
        source: artifact_manifest("application/vnd.adk.source.v1+json", input.source_files)?,
        output: artifact_manifest(
            "application/vnd.adk.target.v1+octet-stream",
            input.output_files,
        )?,
        dependency_lock_checksum: input.snapshot.dependency_lock.checksum.clone(),
        sbom: snapshot_sbom(input.snapshot),
        provenance: BuildProvenance {
            builder_id: input.builder_id.into(),
            invocation_id: input.invocation_id,
            snapshot_checksum: input.snapshot.snapshot_checksum.clone(),
            source_checksum: input.snapshot.source_checksum.clone(),
            dependency_lock_checksum: input.snapshot.dependency_lock.checksum.clone(),
            toolchain: "rustc 1.95.0 / adk-rust 3.0.0".into(),
            started_at: input.started_at,
            finished_at: input.finished_at,
        },
        protocol_smoke: input.protocol_smoke,
        tests_passed: input.tests_passed,
        redacted_logs_checksum: digest(input.redacted_log.as_bytes()),
    })
}

/// Package the exact managed definition; managed targets do not run Cargo.
pub fn managed_definition_files(
    snapshot: &ExecutionSnapshotContent,
) -> Result<BTreeMap<String, Vec<u8>>, PipelineError> {
    if snapshot.target != SnapshotTarget::Managed {
        return Err(PipelineError::InvalidStrategy(
            "managed definition packaging requires a managed snapshot".into(),
        ));
    }
    let mut files = BTreeMap::new();
    files.insert(
        "managed-definition.json".into(),
        serde_json::to_vec_pretty(snapshot)
            .map_err(|error| PipelineError::Evidence(error.to_string()))?,
    );
    files.insert(
        "dependency-lock.json".into(),
        serde_json::to_vec_pretty(&snapshot.dependency_lock)
            .map_err(|error| PipelineError::Evidence(error.to_string()))?,
    );
    Ok(files)
}

/// Redact credential-like assignments and known secret values from worker logs.
pub fn redact_worker_log(log: &str, secret_values: &[String]) -> String {
    log.lines()
        .map(|line| {
            let upper = line.to_ascii_uppercase();
            if [
                "API_KEY=",
                "TOKEN=",
                "PASSWORD=",
                "SECRET=",
                "AUTHORIZATION:",
            ]
            .iter()
            .any(|marker| upper.contains(marker))
            {
                return "[REDACTED CREDENTIAL LINE]".to_owned();
            }
            secret_values
                .iter()
                .filter(|value| !value.is_empty())
                .fold(line.to_owned(), |current, value| {
                    current.replace(value, "[REDACTED]")
                })
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Execute the secret-free worker contract against one pre-resolved snapshot.
/// This entry point is invoked only in a dedicated process.
pub async fn execute_build_worker(
    request: &BuildWorkerRequest,
    snapshot: &crate::store::StoredExecutionSnapshot,
) -> Result<BuildWorkerResult, PipelineError> {
    if request.workspace_id != snapshot.workspace_id
        || request.snapshot_artifact_id != snapshot.artifact_id
        || request.snapshot_checksum != snapshot.snapshot_checksum
    {
        return Err(PipelineError::Evidence(
            "worker request does not match the supplied immutable snapshot".into(),
        ));
    }
    if !snapshot
        .content
        .entrypoints
        .contains_key(&request.entrypoint_id)
    {
        return Err(PipelineError::Evidence(
            "worker entrypoint is not present in the supplied snapshot".into(),
        ));
    }
    let started_at = chrono::Utc::now().to_rfc3339();
    let mut source_files = match request.emitter {
        EmitterKind::NativeRust => {
            crate::native_target::native_source_files(snapshot, request.entrypoint_id)
                .map_err(pipeline_backend)?
        }
        EmitterKind::ManagedDefinition => managed_definition_files(&snapshot.content)?,
        EmitterKind::Automatic => {
            return Err(PipelineError::Evidence(
                "worker requires a resolved emitter".into(),
            ));
        }
    };
    let (build_id, output_files, build_log) = match request.emitter {
        EmitterKind::NativeRust => {
            let build =
                crate::native_target::prepare_native_target(snapshot, request.entrypoint_id)
                    .await
                    .map_err(pipeline_backend)?;
            compact_native_artifact(&build.executable).await?;
            let binary = tokio::fs::read(&build.executable)
                .await
                .map_err(pipeline_backend)?;
            let cargo_lock = tokio::fs::read(build.source_root.join("Cargo.lock"))
                .await
                .map_err(pipeline_backend)?;
            source_files.insert("Cargo.lock".into(), cargo_lock);
            (
                build.build_id,
                BTreeMap::from([(NATIVE_EXECUTABLE_PATH.into(), binary)]),
                build.redacted_log,
            )
        }
        EmitterKind::ManagedDefinition => (
            format!(
                "managed-definition:{}",
                &snapshot.snapshot_checksum.as_str()[..16]
            ),
            source_files.clone(),
            "managed definition packaged without Cargo".into(),
        ),
        EmitterKind::Automatic => unreachable!("resolved above"),
    };
    let current_executable = std::env::current_exe().map_err(pipeline_backend)?;
    let smoke_manager = match request.emitter {
        EmitterKind::NativeRust => crate::local_run::LocalRunManager::default(),
        EmitterKind::ManagedDefinition => {
            crate::local_run::LocalRunManager::with_worker_executable(current_executable)
        }
        EmitterKind::Automatic => unreachable!("resolved above"),
    };
    let smoke_result = async {
        let workspace = crate::store::WorkspaceScope::new(request.workspace_id);
        let run = match request.emitter {
            EmitterKind::NativeRust => {
                smoke_manager
                    .start_deterministic(
                        workspace,
                        "pipeline-smoke",
                        snapshot,
                        request.entrypoint_id,
                    )
                    .await?
            }
            EmitterKind::ManagedDefinition => {
                smoke_manager
                    .start_scripted(workspace, "pipeline-smoke", snapshot, request.entrypoint_id)
                    .await?
            }
            EmitterKind::Automatic => unreachable!("resolved above"),
        };
        smoke_manager
            .input(workspace, run.id, "protocol smoke".into())
            .await?;
        smoke_manager
            .cancel(workspace, run.id, Some("protocol smoke".into()))
            .await?;
        smoke_manager.stop(workspace, run.id).await?;
        Ok::<(), crate::local_run::LocalRunError>(())
    }
    .await;
    let smoke_failure = smoke_result
        .as_ref()
        .err()
        .map(|error| redact_worker_log(&error.to_string(), &[]));
    let smoke_passed = smoke_failure.is_none();
    let smoke = ProtocolSmokeEvidence {
        protocol_version: adk_studio_core::GENERATED_TARGET_PROTOCOL_VERSION.into(),
        handshake: smoke_passed,
        entrypoint_discovery: smoke_passed,
        scripted_turn: smoke_passed,
        cancellation: smoke_passed,
        shutdown: smoke_passed,
    };
    let finished_at = chrono::Utc::now().to_rfc3339();
    let log = redact_worker_log(
        &format!(
            "{build_log}\nprotocol_smoke={}",
            if smoke_passed { "passed" } else { "failed" }
        ),
        &[],
    );
    let builder_id = std::env::var("STUDIO_BUILDER_ID")
        .unwrap_or_else(|_| "adk-studio/isolated-build-worker".into());
    let evidence = build_evidence(BuildEvidenceInput {
        snapshot: &snapshot.content,
        source_files: &source_files,
        output_files: &output_files,
        builder_id: &builder_id,
        invocation_id: request.operation_id,
        started_at,
        finished_at,
        redacted_log: &log,
        tests_passed: smoke_passed,
        protocol_smoke: smoke,
    })?;
    if !evidence.tests_passed || !evidence.protocol_smoke.passed() {
        return Err(PipelineError::Evidence(format!(
            "provider-free generated-target protocol smoke failed: {}",
            smoke_failure.as_deref().unwrap_or("unknown smoke failure")
        )));
    }
    Ok(BuildWorkerResult {
        operation_id: request.operation_id,
        build_id,
        evidence,
        output_files_base64: output_files
            .into_iter()
            .map(|(path, bytes)| (path, STANDARD.encode(bytes)))
            .collect(),
    })
}

async fn compact_native_artifact(executable: &std::path::Path) -> Result<(), PipelineError> {
    let mut command = tokio::process::Command::new("strip");
    #[cfg(target_os = "macos")]
    command.args(["-S", "-x"]);
    #[cfg(not(target_os = "macos"))]
    command.arg("--strip-unneeded");
    let output = command
        .arg(executable)
        .output()
        .await
        .map_err(pipeline_backend)?;
    if output.status.success() {
        return Ok(());
    }
    Err(PipelineError::Evidence(format!(
        "native artifact compaction failed: {}",
        redact_worker_log(&String::from_utf8_lossy(&output.stderr), &[])
    )))
}

/// File-based worker entry point used by local subprocesses and ephemeral ECS
/// tasks. Paths are orchestration transport; the request itself contains only
/// artifact identities and checksums.
pub async fn serve_build_worker(
    request_path: &std::path::Path,
    snapshot_path: &std::path::Path,
    result_path: &std::path::Path,
) -> Result<(), PipelineError> {
    let request: BuildWorkerRequest = serde_json::from_slice(
        &tokio::fs::read(request_path)
            .await
            .map_err(pipeline_backend)?,
    )
    .map_err(pipeline_backend)?;
    let snapshot: crate::store::StoredExecutionSnapshot = serde_json::from_slice(
        &tokio::fs::read(snapshot_path)
            .await
            .map_err(pipeline_backend)?,
    )
    .map_err(pipeline_backend)?;
    let result = execute_build_worker(&request, &snapshot).await?;
    tokio::fs::write(
        result_path,
        serde_json::to_vec(&result).map_err(pipeline_backend)?,
    )
    .await
    .map_err(pipeline_backend)
}

/// Execute one durable build-job directory and atomically publish its outcome.
/// Longest a build job may run before it records a timeout and exits.
/// `STUDIO_BUILD_TIMEOUT_SECONDS` overrides the default of 14 minutes, which
/// leaves the host's 15-minute reconcile timeout room to read the outcome.
fn build_job_timeout() -> Duration {
    build_job_timeout_from(
        std::env::var("STUDIO_BUILD_TIMEOUT_SECONDS")
            .ok()
            .as_deref(),
    )
}

fn build_job_timeout_from(value: Option<&str>) -> Duration {
    const DEFAULT_SECONDS: u64 = 14 * 60;
    let seconds = value
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|seconds| (60..=3_600).contains(seconds))
        .unwrap_or(DEFAULT_SECONDS);
    Duration::from_secs(seconds)
}

pub async fn serve_build_job(job_root: &std::path::Path) -> Result<(), PipelineError> {
    let request_path = job_root.join("request.json");
    let snapshot_path = job_root.join("snapshot.json");
    let outcome_path = job_root.join("outcome.json");
    let temporary_path = job_root.join("outcome.json.tmp");
    let request: BuildWorkerRequest = serde_json::from_slice(
        &tokio::fs::read(&request_path)
            .await
            .map_err(pipeline_backend)?,
    )
    .map_err(pipeline_backend)?;
    let snapshot: crate::store::StoredExecutionSnapshot = serde_json::from_slice(
        &tokio::fs::read(&snapshot_path)
            .await
            .map_err(pipeline_backend)?,
    )
    .map_err(pipeline_backend)?;
    // A build that hangs (a stalled crate download, a looping build script)
    // must end on its own: the task is billed while it runs and nothing else
    // would stop it. Dropping the build future kills cargo (`kill_on_drop`),
    // and the job still records a terminal outcome.
    let timeout = build_job_timeout();
    let outcome =
        match tokio::time::timeout(timeout, execute_build_worker(&request, &snapshot)).await {
            Ok(Ok(result)) => BuildWorkerOutcome::Succeeded {
                result: Box::new(result),
            },
            Ok(Err(error)) => BuildWorkerOutcome::Failed {
                error: redact_worker_log(&error.to_string(), &[]),
            },
            Err(_) => BuildWorkerOutcome::Failed {
                error: format!(
                    "build_timed_out: the build did not finish within {} seconds",
                    timeout.as_secs()
                ),
            },
        };
    tokio::fs::write(
        &temporary_path,
        serde_json::to_vec(&outcome).map_err(pipeline_backend)?,
    )
    .await
    .map_err(pipeline_backend)?;
    tokio::fs::rename(temporary_path, outcome_path)
        .await
        .map_err(pipeline_backend)
}

/// Launch the local worker with an allowlisted environment. Production
/// database and tenant-vault credentials are never inherited.
pub async fn run_isolated_build_worker(
    request: &BuildWorkerRequest,
    snapshot: &crate::store::StoredExecutionSnapshot,
) -> Result<BuildWorkerResult, PipelineError> {
    let root = std::env::temp_dir().join(format!("adk-studio-build-{}", request.operation_id));
    tokio::fs::create_dir_all(&root)
        .await
        .map_err(pipeline_backend)?;
    let result = run_isolated_build_worker_in(&root, request, snapshot).await;
    let _ = tokio::fs::remove_dir_all(&root).await;
    result
}

async fn run_isolated_build_worker_in(
    root: &std::path::Path,
    request: &BuildWorkerRequest,
    snapshot: &crate::store::StoredExecutionSnapshot,
) -> Result<BuildWorkerResult, PipelineError> {
    let request_path = root.join("request.json");
    let snapshot_path = root.join("snapshot.json");
    let result_path = root.join("result.json");
    tokio::fs::write(
        &request_path,
        serde_json::to_vec(request).map_err(pipeline_backend)?,
    )
    .await
    .map_err(pipeline_backend)?;
    tokio::fs::write(
        &snapshot_path,
        serde_json::to_vec(snapshot).map_err(pipeline_backend)?,
    )
    .await
    .map_err(pipeline_backend)?;

    // During local development Cargo atomically replaces the executable when
    // it rebuilds Studio. A click in that short window can resolve the path but
    // fail to execute it with EACCES. Re-resolve and retry only that transient
    // error; every other launch failure remains fail-closed.
    let output = retry_permission_denied(4, Duration::from_millis(75), || async {
        let executable = std::env::current_exe()?;
        let mut command =
            isolated_worker_command(&executable, &request_path, &snapshot_path, &result_path);
        command.output().await
    })
    .await
    .map_err(build_worker_launch_error)?;

    if output.status.success() {
        read_worker_json(&result_path).await?.ok_or_else(|| {
            PipelineError::Evidence(
                "the local build worker exited successfully without writing its result".into(),
            )
        })
    } else {
        Err(PipelineError::Evidence(redact_worker_log(
            &String::from_utf8_lossy(&output.stderr),
            &[],
        )))
    }
}

fn isolated_worker_command(
    executable: &std::path::Path,
    request_path: &std::path::Path,
    snapshot_path: &std::path::Path,
    result_path: &std::path::Path,
) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(executable);
    command
        .arg("--studio-pipeline-build-worker")
        .arg(request_path)
        .arg(snapshot_path)
        .arg(result_path);
    apply_build_environment(&mut command);
    // The worker runs the protocol smoke itself, so it needs the host's
    // isolation answer: a bare subprocess is accepted only where the
    // deployment said so, and never in production.
    for key in ["APP_ENV", "STUDIO_ALLOW_UNSANDBOXED_EXECUTION"] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    command
}

async fn retry_permission_denied<T, F, Fut>(
    attempts: usize,
    delay: Duration,
    mut operation: F,
) -> std::io::Result<T>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = std::io::Result<T>>,
{
    debug_assert!(attempts > 0);
    for attempt in 1..=attempts {
        match operation().await {
            Err(error)
                if error.kind() == std::io::ErrorKind::PermissionDenied && attempt < attempts =>
            {
                tokio::time::sleep(delay).await;
            }
            result => return result,
        }
    }
    unreachable!("a positive attempt count always returns from the loop")
}

fn build_worker_launch_error(error: std::io::Error) -> PipelineError {
    if error.kind() == std::io::ErrorKind::PermissionDenied {
        return PipelineError::Evidence(
            "the local build worker could not start after Studio's executable changed; restart Studio and choose Build again"
                .into(),
        );
    }
    pipeline_backend(format!("local build worker could not start: {error}"))
}

/// Host boundary for running the secret-free build-worker contract.
#[async_trait::async_trait]
pub trait BuildWorkerLauncher: Send + Sync {
    /// Whether this launcher can submit work to the Enterprise executor.
    fn supports_enterprise(&self) -> bool {
        false
    }

    async fn launch(
        &self,
        request: &BuildWorkerRequest,
        snapshot: &crate::store::StoredExecutionSnapshot,
    ) -> Result<BuildWorkerLaunch, PipelineError>;

    /// Check whether an asynchronous worker has produced a terminal result.
    async fn poll(
        &self,
        _request: &BuildWorkerRequest,
    ) -> Result<Option<BuildWorkerResult>, PipelineError> {
        Ok(None)
    }

    /// Remove host transport files after their terminal result is durable.
    async fn cleanup(&self, _request: &BuildWorkerRequest) -> Result<(), PipelineError> {
        Ok(())
    }
}

/// Outcome of handing a build to its configured host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildWorkerLaunch {
    Completed(Box<BuildWorkerResult>),
    Queued,
}

/// Production/default launcher using a separate allowlisted process.
pub struct IsolatedBuildWorkerLauncher;

#[async_trait::async_trait]
impl BuildWorkerLauncher for IsolatedBuildWorkerLauncher {
    async fn launch(
        &self,
        request: &BuildWorkerRequest,
        snapshot: &crate::store::StoredExecutionSnapshot,
    ) -> Result<BuildWorkerLaunch, PipelineError> {
        run_isolated_build_worker(request, snapshot)
            .await
            .map(Box::new)
            .map(BuildWorkerLaunch::Completed)
    }
}

/// Deterministic test adapter. Application hosts must use the isolated
/// launcher; this exists so router tests do not try to execute the test harness
/// binary with worker-only command-line flags.
pub struct DirectBuildWorkerLauncher;

#[async_trait::async_trait]
impl BuildWorkerLauncher for DirectBuildWorkerLauncher {
    async fn launch(
        &self,
        request: &BuildWorkerRequest,
        snapshot: &crate::store::StoredExecutionSnapshot,
    ) -> Result<BuildWorkerLaunch, PipelineError> {
        execute_build_worker(request, snapshot)
            .await
            .map(Box::new)
            .map(BuildWorkerLaunch::Completed)
    }
}

fn pipeline_backend(error: impl ToString) -> PipelineError {
    PipelineError::Evidence(error.to_string())
}

fn digest(bytes: &[u8]) -> Sha256Digest {
    Sha256Digest::new(hex::encode(Sha256::digest(bytes)))
        .expect("SHA-256 always has the canonical digest shape")
}

/// Stable progressive-pipeline validation or evidence failure.
#[derive(Debug, thiserror::Error)]
pub enum PipelineError {
    #[error("pipeline_strategy_invalid: {0}")]
    InvalidStrategy(String),
    #[error("pipeline_override_denied")]
    OverrideDenied,
    #[error("pipeline_evidence_invalid: {0}")]
    Evidence(String),
    #[error("pipeline_resource_not_found")]
    NotFound,
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn digest_value(value: &str) -> Sha256Digest {
        digest(value.as_bytes())
    }

    fn evidence(snapshot: &Sha256Digest, source: &Sha256Digest) -> BuildEvidence {
        let output = artifact_manifest(
            "application/octet-stream",
            &BTreeMap::from([("target".into(), b"binary".to_vec())]),
        )
        .unwrap();
        BuildEvidence {
            source: artifact_manifest(
                "application/vnd.adk.source.v1+json",
                &BTreeMap::from([("snapshot.json".into(), b"source".to_vec())]),
            )
            .unwrap(),
            output: output.clone(),
            dependency_lock_checksum: digest_value("lock"),
            sbom: BuildSbom {
                format: "CycloneDX".into(),
                spec_version: "1.6".into(),
                components: vec![SbomComponent {
                    kind: "library".into(),
                    name: "adk-rust".into(),
                    version: "3.0.0".into(),
                    checksum_sha256: None,
                }],
            },
            provenance: BuildProvenance {
                builder_id: "ci.example/worker".into(),
                invocation_id: Uuid::now_v7(),
                snapshot_checksum: snapshot.clone(),
                source_checksum: source.clone(),
                dependency_lock_checksum: digest_value("lock"),
                toolchain: "rustc 1.95.0".into(),
                started_at: "2026-08-23T00:00:00Z".into(),
                finished_at: "2026-08-23T00:01:00Z".into(),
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
            redacted_logs_checksum: digest_value("log"),
        }
    }

    #[test]
    fn presets_are_editable_independent_choices() {
        let strategy = PipelineStrategy::for_preset(PipelinePreset::Governed);
        let effective = resolve_operation_pipeline(
            &strategy,
            &PipelineOperationOverrides {
                build_executor: Some(BuildExecutor::Local),
                run_location: Some(RunLocation::Local),
                ..Default::default()
            },
            true,
        )
        .unwrap();
        assert_eq!(effective.build_executor, BuildExecutor::Local);
        assert_eq!(effective.run_location, RunLocation::Local);
        assert_eq!(strategy.preset, PipelinePreset::Governed);
        assert!(matches!(
            resolve_operation_pipeline(
                &strategy,
                &PipelineOperationOverrides {
                    build_executor: Some(BuildExecutor::External),
                    ..Default::default()
                },
                false
            ),
            Err(PipelineError::OverrideDenied)
        ));
    }

    #[test]
    fn worker_contract_contains_artifact_ids_and_no_secret_fields() {
        let request = BuildWorkerRequest {
            operation_id: Uuid::now_v7(),
            workspace_id: Uuid::now_v7(),
            snapshot_artifact_id: Uuid::now_v7(),
            snapshot_checksum: digest_value("snapshot"),
            entrypoint_id: Uuid::now_v7(),
            emitter: EmitterKind::NativeRust,
            output_prefix: "builds/operation".into(),
        };
        let json = serde_json::to_string(&request)
            .unwrap()
            .to_ascii_lowercase();
        for forbidden in ["password", "api_key", "vault", "database_url", "credential"] {
            assert!(
                !json.contains(forbidden),
                "worker contract leaked {forbidden}"
            );
        }
    }

    #[test]
    fn executor_paths_share_snapshot_and_protocol_identity() {
        let snapshot_checksum = digest_value("one immutable snapshot");
        let workspace_id = Uuid::now_v7();
        let artifact_id = Uuid::now_v7();
        let entrypoint_id = Uuid::now_v7();
        let request = |operation_id| BuildWorkerRequest {
            operation_id,
            workspace_id,
            snapshot_artifact_id: artifact_id,
            snapshot_checksum: snapshot_checksum.clone(),
            entrypoint_id,
            emitter: EmitterKind::NativeRust,
            output_prefix: format!("builds/{operation_id}"),
        };
        let local = request(Uuid::now_v7());
        let enterprise = request(Uuid::now_v7());
        let external = evidence(&snapshot_checksum, &digest_value("source"));
        assert_eq!(local.snapshot_checksum, enterprise.snapshot_checksum);
        assert_eq!(
            enterprise.snapshot_checksum,
            external.provenance.snapshot_checksum
        );
        assert_eq!(
            external.protocol_smoke.protocol_version,
            adk_studio_core::GENERATED_TARGET_PROTOCOL_VERSION
        );
        assert!(external.protocol_smoke.passed());
    }

    #[test]
    fn external_build_requires_complete_signed_evidence() {
        let snapshot = digest_value("snapshot");
        let source = digest_value("source");
        let key = SigningKey::from_bytes(&[7; 32]);
        let challenge = ExternalBuildChallenge {
            id: Uuid::now_v7(),
            workspace_id: Uuid::now_v7(),
            snapshot_id: Uuid::now_v7(),
            snapshot_checksum: snapshot.clone(),
            source_checksum: source.clone(),
            dependency_lock_checksum: digest_value("lock"),
            nonce: "one-time-nonce".into(),
            trusted_signing_key_id: "ci-key-1".into(),
            trusted_public_key_base64: STANDARD.encode(key.verifying_key().as_bytes()),
            expires_at: "2026-08-24T00:00:00Z".into(),
        };
        let mut registration = ExternalBuildRegistration {
            challenge_id: challenge.id,
            snapshot_checksum: snapshot.clone(),
            output_checksum: evidence(&snapshot, &source).output.checksum_sha256.clone(),
            evidence: evidence(&snapshot, &source),
            signing_key_id: "ci-key-1".into(),
            public_key_base64: STANDARD.encode(key.verifying_key().as_bytes()),
            signature_base64: String::new(),
        };
        registration.output_checksum = registration.evidence.output.checksum_sha256.clone();
        registration.signature_base64 = STANDARD.encode(
            key.sign(&external_registration_signing_bytes(&challenge, &registration).unwrap())
                .to_bytes(),
        );
        assert_eq!(
            verify_external_build(&challenge, &registration, "2026-08-23T01:00:00Z"),
            ExternalVerification::SelfAttested {
                signing_key_id: "ci-key-1".into()
            },
            "complete, correctly signed evidence is still only self-attested"
        );
        registration.evidence.protocol_smoke.shutdown = false;
        assert_eq!(
            verify_external_build(&challenge, &registration, "2026-08-23T01:00:00Z"),
            ExternalVerification::Unverified {
                reasons: vec!["conformance_failed".into(), "signature_invalid".into()]
            }
        );
    }

    fn external_build_record(
        status: PipelineBuildStatus,
        external_verification: Option<ExternalVerification>,
    ) -> PipelineBuildRecord {
        let snapshot = digest_value("snapshot");
        PipelineBuildRecord {
            id: Uuid::now_v7(),
            workspace_id: Uuid::now_v7(),
            snapshot_id: Uuid::now_v7(),
            snapshot_checksum: snapshot.clone(),
            entrypoint_id: Uuid::now_v7(),
            effective_pipeline: EffectivePipeline {
                emitter: EmitterKind::NativeRust,
                build_executor: BuildExecutor::External,
                run_location: RunLocation::External,
                deployment_controller: DeploymentController::External,
            },
            status,
            worker_request: None,
            evidence: Some(evidence(&snapshot, &digest_value("source"))),
            output_artifact_id: None,
            external_verification,
            created_by: Uuid::now_v7(),
            created_at: "2026-08-23T01:00:00Z".into(),
            finished_at: Some("2026-08-23T01:00:00Z".into()),
        }
    }

    /// The previous release stored an external build that passed every check
    /// as `succeeded` and `verified`. It reads back as what it always was.
    #[test]
    fn a_legacy_verified_external_build_reads_back_self_attested_and_unverified() {
        let self_attested = ExternalVerification::SelfAttested {
            signing_key_id: "ci-key-1".into(),
        };
        let mut stored = serde_json::to_value(external_build_record(
            PipelineBuildStatus::Unverified,
            Some(self_attested.clone()),
        ))
        .unwrap();
        assert_eq!(
            stored["external_verification"],
            serde_json::json!({"status": "self_attested", "signing_key_id": "ci-key-1"})
        );
        stored["status"] = "succeeded".into();
        stored["external_verification"] =
            serde_json::json!({"status": "verified", "signing_key_id": "ci-key-1"});
        let legacy: PipelineBuildRecord = serde_json::from_value(stored).unwrap();
        assert_eq!(legacy.status, PipelineBuildStatus::Unverified);
        assert_eq!(legacy.external_verification, Some(self_attested));
        assert!(legacy.check_external_evidence_status().is_ok());

        // A build Enterprise produced itself reads back unchanged.
        let mut enterprise = external_build_record(PipelineBuildStatus::Succeeded, None);
        enterprise.effective_pipeline.build_executor = BuildExecutor::Enterprise;
        let read: PipelineBuildRecord =
            serde_json::from_value(serde_json::to_value(&enterprise).unwrap()).unwrap();
        assert_eq!(read, enterprise);
    }

    #[tokio::test]
    async fn no_build_store_accepts_success_on_external_evidence() {
        let store = PipelineBuildManager::default();
        let mut external = external_build_record(
            PipelineBuildStatus::Succeeded,
            Some(ExternalVerification::SelfAttested {
                signing_key_id: "ci-key-1".into(),
            }),
        );
        assert!(matches!(
            store.record(external.clone()).await,
            Err(PipelineError::Evidence(_))
        ));
        external.status = PipelineBuildStatus::Unverified;
        store.record(external.clone()).await.unwrap();
        external.status = PipelineBuildStatus::Succeeded;
        assert!(matches!(
            store.replace(external.clone()).await,
            Err(PipelineError::Evidence(_))
        ));
        assert_eq!(
            store
                .get(external.workspace_id, external.id)
                .await
                .unwrap()
                .status,
            PipelineBuildStatus::Unverified
        );
    }

    #[test]
    fn redaction_removes_assignments_and_known_values() {
        let redacted = redact_worker_log(
            "compiling\nOPENAI_API_KEY=visible\nheader abc123\nAuthorization: Bearer nope",
            &["abc123".into()],
        );
        assert!(!redacted.contains("visible"));
        assert!(!redacted.contains("abc123"));
        assert!(!redacted.contains("Bearer"));
    }

    #[tokio::test]
    async fn native_artifacts_are_compacted_before_transport() {
        let source = std::env::current_exe().unwrap();
        let copy = std::env::temp_dir().join(format!("studio-strip-{}", Uuid::now_v7()));
        tokio::fs::copy(&source, &copy).await.unwrap();
        let before = tokio::fs::metadata(&copy).await.unwrap().len();

        compact_native_artifact(&copy).await.unwrap();

        let after = tokio::fs::metadata(&copy).await.unwrap().len();
        tokio::fs::remove_file(copy).await.unwrap();
        assert!(after < before, "strip should remove debug and symbol data");
    }

    #[tokio::test]
    async fn a_transient_worker_permission_error_is_retried() {
        let mut attempts = 0;
        let result = retry_permission_denied(3, Duration::ZERO, || {
            attempts += 1;
            let current = attempts;
            async move {
                if current < 3 {
                    Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
                } else {
                    Ok("started")
                }
            }
        })
        .await;

        assert_eq!(result.unwrap(), "started");
        assert_eq!(attempts, 3);
    }

    #[tokio::test]
    async fn a_non_permission_worker_error_is_not_retried() {
        let mut attempts = 0;
        let result = retry_permission_denied::<(), _, _>(3, Duration::ZERO, || {
            attempts += 1;
            async { Err(std::io::Error::from(std::io::ErrorKind::NotFound)) }
        })
        .await;

        assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::NotFound);
        assert_eq!(attempts, 1);
    }

    fn encoded(files: &BTreeMap<String, Vec<u8>>) -> BTreeMap<String, String> {
        files
            .iter()
            .map(|(path, bytes)| (path.clone(), STANDARD.encode(bytes)))
            .collect()
    }

    /// The bytes a worker returns are checked against the evidence it
    /// returned with them; a byte changed in either direction is refused.
    #[test]
    fn output_files_must_reproduce_their_evidence() {
        let snapshot = digest_value("snapshot");
        let evidence = evidence(&snapshot, &digest_value("source"));
        let files = BTreeMap::from([("target".to_owned(), b"binary".to_vec())]);
        assert_eq!(
            verified_output_files(&evidence, &encoded(&files)).unwrap(),
            files
        );
        require_output_checksum(&evidence.output.checksum_sha256, &encoded(&files)).unwrap();

        let tampered = BTreeMap::from([("target".to_owned(), b"binarY".to_vec())]);
        assert!(verified_output_files(&evidence, &encoded(&tampered)).is_err());
        assert!(
            require_output_checksum(&evidence.output.checksum_sha256, &encoded(&tampered)).is_err()
        );

        let extra = BTreeMap::from([
            ("target".to_owned(), b"binary".to_vec()),
            ("extra".to_owned(), b"smuggled".to_vec()),
        ]);
        assert!(verified_output_files(&evidence, &encoded(&extra)).is_err());

        let corrupt = BTreeMap::from([("target".to_owned(), "not base64!".to_owned())]);
        assert!(verified_output_files(&evidence, &corrupt).is_err());
    }

    /// A build job always ends: the timeout defaults below the host's
    /// 15-minute reconcile, and an override outside one minute to one hour
    /// is ignored rather than trusted.
    #[test]
    fn the_build_job_timeout_is_bounded() {
        assert_eq!(build_job_timeout_from(None), Duration::from_secs(14 * 60));
        assert_eq!(
            build_job_timeout_from(Some("600")),
            Duration::from_secs(600)
        );
        assert_eq!(
            build_job_timeout_from(Some(" 3600 ")),
            Duration::from_secs(3_600)
        );
        for ignored in ["0", "59", "3601", "forever", ""] {
            assert_eq!(
                build_job_timeout_from(Some(ignored)),
                Duration::from_secs(14 * 60),
                "{ignored}"
            );
        }
    }

    /// A worker result is parsed strictly and read under a cap.
    #[tokio::test]
    async fn worker_results_are_capped_and_strict() {
        let root = std::env::temp_dir().join(format!("studio-worker-json-{}", Uuid::now_v7()));
        tokio::fs::create_dir_all(&root).await.unwrap();
        let missing = root.join("missing.json");
        assert!(
            read_worker_json_capped::<BuildWorkerOutcome>(&missing, 64)
                .await
                .unwrap()
                .is_none()
        );

        let failed = root.join("failed.json");
        tokio::fs::write(&failed, br#"{"status":"failed","error":"no"}"#)
            .await
            .unwrap();
        assert!(matches!(
            read_worker_json_capped::<BuildWorkerOutcome>(&failed, 64)
                .await
                .unwrap(),
            Some(BuildWorkerOutcome::Failed { .. })
        ));
        let over = read_worker_json_capped::<BuildWorkerOutcome>(&failed, 8)
            .await
            .expect_err("over the cap");
        assert!(over.to_string().contains("byte limit"), "{over}");

        let unknown = root.join("unknown.json");
        tokio::fs::write(
            &unknown,
            br#"{"status":"failed","error":"no","exit_code":1}"#,
        )
        .await
        .unwrap();
        assert!(
            read_worker_json_capped::<BuildWorkerOutcome>(&unknown, 64)
                .await
                .is_err()
        );
        tokio::fs::remove_dir_all(root).await.unwrap();
    }

    /// A native build with no persisted artifact cannot be loaded, and a
    /// managed one has nothing to load.
    #[tokio::test]
    async fn loading_a_native_binary_needs_a_persisted_verified_artifact() {
        let store = PipelineBuildManager::default();
        let snapshot = digest_value("snapshot");
        let workspace_id = Uuid::now_v7();
        let evidence = evidence(&snapshot, &digest_value("source"));
        let mut build = PipelineBuildRecord {
            id: Uuid::now_v7(),
            workspace_id,
            snapshot_id: Uuid::now_v7(),
            snapshot_checksum: snapshot,
            entrypoint_id: Uuid::now_v7(),
            effective_pipeline: EffectivePipeline {
                emitter: EmitterKind::NativeRust,
                build_executor: BuildExecutor::Local,
                run_location: RunLocation::Local,
                deployment_controller: DeploymentController::None,
            },
            status: PipelineBuildStatus::Succeeded,
            worker_request: None,
            evidence: Some(evidence.clone()),
            output_artifact_id: None,
            external_verification: None,
            created_by: Uuid::now_v7(),
            created_at: String::new(),
            finished_at: None,
        };
        assert!(
            load_verified_native_binary(&store, workspace_id, &build, SnapshotTarget::Managed)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            load_verified_native_binary(&store, workspace_id, &build, SnapshotTarget::Native)
                .await
                .is_err()
        );

        // The evidence lists `target`, not the executable path, so even a
        // persisted artifact that matches its evidence has no binary to run.
        let files = encoded(&BTreeMap::from([("target".to_owned(), b"binary".to_vec())]));
        let artifact_id = store
            .persist_output_artifact(
                workspace_id,
                build.id,
                &evidence.output.checksum_sha256,
                &files,
            )
            .await
            .unwrap();
        build.output_artifact_id = Some(artifact_id);
        let error =
            load_verified_native_binary(&store, workspace_id, &build, SnapshotTarget::Native)
                .await
                .expect_err("no executable entry");
        assert!(
            error.to_string().contains("native executable is missing"),
            "{error}"
        );
        assert!(matches!(
            load_verified_native_binary(&store, Uuid::now_v7(), &build, SnapshotTarget::Native)
                .await,
            Err(PipelineError::NotFound)
        ));
    }

    #[test]
    fn a_persistent_worker_permission_error_has_an_actionable_message() {
        let error =
            build_worker_launch_error(std::io::Error::from(std::io::ErrorKind::PermissionDenied));

        assert!(error.to_string().contains("restart Studio"));
        assert!(!error.to_string().contains("os error 13"));
    }
}
