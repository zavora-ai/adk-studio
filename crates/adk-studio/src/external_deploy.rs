//! Handoff to a developer-owned deployment controller, and the receipt it
//! returns.
//!
//! The controller signs its receipt with a key the same caller supplied when
//! it exported the deployment, so a receipt that passes every check is
//! self-attested ([`ExternalVerification::SelfAttested`]), never verified. It
//! records what the controller says it deployed. It is not proof that anything
//! is deployed or healthy, and Studio never treats it as such: recording a
//! receipt creates no deployment, activates nothing, and changes no
//! deployment's health.

use crate::pipeline::ExternalVerification;
use crate::release::StudioDeploymentRecord;
use adk_studio_core::{Sha256Digest, SnapshotTarget};
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// One-time expectation issued before an external controller deploys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalDeploymentChallenge {
    pub id: Uuid,
    pub workspace_id: Uuid,
    /// Project of the released snapshot.
    pub project_id: Uuid,
    /// Project revision the released snapshot was taken from.
    pub project_revision: u64,
    /// Target the released snapshot was built for.
    pub target: SnapshotTarget,
    pub release_id: Uuid,
    pub build_id: Uuid,
    pub artifact_checksum: Sha256Digest,
    pub entrypoint_id: Uuid,
    pub environment_id: Uuid,
    pub binding_fingerprint: Sha256Digest,
    pub nonce: String,
    /// Signing key the caller supplied at export. Studio has no independent
    /// knowledge of it, which is why a receipt is only ever self-attested.
    pub trusted_signing_key_id: String,
    pub trusted_public_key_base64: String,
    pub expires_at: String,
}

/// Evidence signed by the developer-owned deployment controller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalDeploymentRegistration {
    pub challenge_id: Uuid,
    pub project_id: Uuid,
    pub project_revision: u64,
    pub target: SnapshotTarget,
    pub release_id: Uuid,
    pub build_id: Uuid,
    pub artifact_checksum: Sha256Digest,
    pub entrypoint_id: Uuid,
    pub environment_id: Uuid,
    pub binding_fingerprint: Sha256Digest,
    pub controller_deployment_id: String,
    pub endpoint_url: String,
    pub protocol_version: String,
    pub healthy: bool,
    pub signing_key_id: String,
    pub public_key_base64: String,
    pub signature_base64: String,
}

#[derive(Serialize)]
struct SignedExternalDeployment<'a> {
    challenge_id: Uuid,
    nonce: &'a str,
    project_id: Uuid,
    project_revision: u64,
    release_id: Uuid,
    target: SnapshotTarget,
    build_id: Uuid,
    artifact_checksum: &'a Sha256Digest,
    entrypoint_id: Uuid,
    environment_id: Uuid,
    binding_fingerprint: &'a Sha256Digest,
    controller_deployment_id: &'a str,
    endpoint_url: &'a str,
    protocol_version: &'a str,
    healthy: bool,
    signing_key_id: &'a str,
}

/// Canonical bytes signed with Ed25519 by the external controller. They bind
/// the receipt to the project, revision, release, and target as well as to the
/// build, artifact, entrypoint, environment, and binding set.
pub fn external_deployment_signing_bytes(
    challenge: &ExternalDeploymentChallenge,
    registration: &ExternalDeploymentRegistration,
) -> Result<Vec<u8>, ExternalDeploymentError> {
    serde_json::to_vec(&SignedExternalDeployment {
        challenge_id: registration.challenge_id,
        nonce: &challenge.nonce,
        project_id: registration.project_id,
        project_revision: registration.project_revision,
        release_id: registration.release_id,
        target: registration.target,
        build_id: registration.build_id,
        artifact_checksum: &registration.artifact_checksum,
        entrypoint_id: registration.entrypoint_id,
        environment_id: registration.environment_id,
        binding_fingerprint: &registration.binding_fingerprint,
        controller_deployment_id: &registration.controller_deployment_id,
        endpoint_url: &registration.endpoint_url,
        protocol_version: &registration.protocol_version,
        healthy: registration.healthy,
        signing_key_id: &registration.signing_key_id,
    })
    .map_err(|error| ExternalDeploymentError::Invalid(error.to_string()))
}

/// Check controller identity, immutable deployment identity, health, URL, and
/// signature. A browser return or unsigned URL can never satisfy this check.
///
/// A registration that passes is self-attested, never verified: the trusted
/// key is the one the caller supplied when it exported the deployment.
pub fn verify_external_deployment(
    challenge: &ExternalDeploymentChallenge,
    registration: &ExternalDeploymentRegistration,
    now: &str,
) -> Result<ExternalVerification, ExternalDeploymentError> {
    if registration.challenge_id != challenge.id
        || registration.project_id != challenge.project_id
        || registration.project_revision != challenge.project_revision
        || registration.target != challenge.target
        || registration.release_id != challenge.release_id
        || registration.build_id != challenge.build_id
        || registration.artifact_checksum != challenge.artifact_checksum
        || registration.entrypoint_id != challenge.entrypoint_id
        || registration.environment_id != challenge.environment_id
        || registration.binding_fingerprint != challenge.binding_fingerprint
    {
        return Err(ExternalDeploymentError::Invalid(
            "external_deployment_identity_mismatch".into(),
        ));
    }
    if registration.signing_key_id != challenge.trusted_signing_key_id
        || registration.public_key_base64 != challenge.trusted_public_key_base64
    {
        return Err(ExternalDeploymentError::Invalid(
            "external_deployment_signer_untrusted".into(),
        ));
    }
    let now = chrono::DateTime::parse_from_rfc3339(now)
        .map_err(|_| ExternalDeploymentError::Invalid("challenge_time_invalid".into()))?;
    let expires = chrono::DateTime::parse_from_rfc3339(&challenge.expires_at)
        .map_err(|_| ExternalDeploymentError::Invalid("challenge_time_invalid".into()))?;
    if now > expires {
        return Err(ExternalDeploymentError::Invalid(
            "external_deployment_challenge_expired".into(),
        ));
    }
    if !registration.healthy {
        return Err(ExternalDeploymentError::Invalid(
            "external_deployment_not_healthy".into(),
        ));
    }
    if !registration.endpoint_url.starts_with("https://") {
        return Err(ExternalDeploymentError::Invalid(
            "external_deployment_endpoint_must_use_https".into(),
        ));
    }
    if registration.protocol_version != adk_studio_core::GENERATED_TARGET_PROTOCOL_VERSION {
        return Err(ExternalDeploymentError::Invalid(
            "external_deployment_protocol_version_unsupported".into(),
        ));
    }
    let public_key: [u8; 32] = STANDARD
        .decode(&registration.public_key_base64)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| {
            ExternalDeploymentError::Invalid("external_deployment_signature_invalid".into())
        })?;
    let signature: [u8; 64] = STANDARD
        .decode(&registration.signature_base64)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| {
            ExternalDeploymentError::Invalid("external_deployment_signature_invalid".into())
        })?;
    let bytes = external_deployment_signing_bytes(challenge, registration)?;
    VerifyingKey::from_bytes(&public_key)
        .and_then(|key| key.verify(&bytes, &Signature::from_bytes(&signature)))
        .map_err(|_| {
            ExternalDeploymentError::Invalid("external_deployment_signature_invalid".into())
        })?;
    Ok(ExternalVerification::SelfAttested {
        signing_key_id: registration.signing_key_id.clone(),
    })
}

/// What an external controller reported, kept after its one-time challenge is
/// used. It is self-attested and never evidence that the deployment exists or
/// is healthy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalDeploymentReceipt {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub challenge_id: Uuid,
    pub registration: ExternalDeploymentRegistration,
    /// Always self-attested: a registration that fails any check is refused,
    /// not recorded.
    pub verification: ExternalVerification,
    /// When Studio checked the registration against its challenge.
    pub checked_at: String,
    pub registered_by: Uuid,
}

/// Export envelope for a controller. It contains immutable identity and no
/// credential values; the build artifact remains in the authorized registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalDeploymentExport {
    pub challenge: ExternalDeploymentChallenge,
    pub deployment: StudioDeploymentRecord,
}

/// Stable external-controller failures.
#[derive(Debug, thiserror::Error)]
pub enum ExternalDeploymentError {
    #[error("external_deployment_invalid: {0}")]
    Invalid(String),
    #[error("external_deployment_not_found")]
    NotFound,
    #[error("external_deployment_store_error: {0}")]
    Store(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    const NOW: &str = "2026-08-23T01:00:00Z";

    fn checksum(value: char) -> Sha256Digest {
        Sha256Digest::new(value.to_string().repeat(64)).unwrap()
    }

    fn challenge(key: &SigningKey) -> ExternalDeploymentChallenge {
        ExternalDeploymentChallenge {
            id: Uuid::now_v7(),
            workspace_id: Uuid::now_v7(),
            project_id: Uuid::now_v7(),
            project_revision: 3,
            target: SnapshotTarget::Native,
            release_id: Uuid::now_v7(),
            build_id: Uuid::now_v7(),
            artifact_checksum: checksum('1'),
            entrypoint_id: Uuid::now_v7(),
            environment_id: Uuid::now_v7(),
            binding_fingerprint: checksum('2'),
            nonce: "one-use".into(),
            trusted_signing_key_id: "controller-key".into(),
            trusted_public_key_base64: STANDARD.encode(key.verifying_key().as_bytes()),
            expires_at: "2026-08-24T00:00:00Z".into(),
        }
    }

    fn sign(
        key: &SigningKey,
        challenge: &ExternalDeploymentChallenge,
        mut registration: ExternalDeploymentRegistration,
    ) -> ExternalDeploymentRegistration {
        registration.signature_base64 = STANDARD.encode(
            key.sign(&external_deployment_signing_bytes(challenge, &registration).unwrap())
                .to_bytes(),
        );
        registration
    }

    fn registration(
        key: &SigningKey,
        challenge: &ExternalDeploymentChallenge,
    ) -> ExternalDeploymentRegistration {
        sign(
            key,
            challenge,
            ExternalDeploymentRegistration {
                challenge_id: challenge.id,
                project_id: challenge.project_id,
                project_revision: challenge.project_revision,
                target: challenge.target,
                release_id: challenge.release_id,
                build_id: challenge.build_id,
                artifact_checksum: challenge.artifact_checksum.clone(),
                entrypoint_id: challenge.entrypoint_id,
                environment_id: challenge.environment_id,
                binding_fingerprint: challenge.binding_fingerprint.clone(),
                controller_deployment_id: "deploy-42".into(),
                endpoint_url: "https://agents.example.test/v1/turn".into(),
                protocol_version: adk_studio_core::GENERATED_TARGET_PROTOCOL_VERSION.into(),
                healthy: true,
                signing_key_id: challenge.trusted_signing_key_id.clone(),
                public_key_base64: challenge.trusted_public_key_base64.clone(),
                signature_base64: String::new(),
            },
        )
    }

    #[test]
    fn a_receipt_must_match_identity_health_protocol_url_and_signature() {
        let key = SigningKey::from_bytes(&[9; 32]);
        let challenge = challenge(&key);
        let mut registration = registration(&key, &challenge);
        assert_eq!(
            verify_external_deployment(&challenge, &registration, NOW).unwrap(),
            ExternalVerification::SelfAttested {
                signing_key_id: "controller-key".into()
            },
            "a correctly signed receipt is still only self-attested"
        );
        registration.endpoint_url = "http://forged.example.test".into();
        assert!(verify_external_deployment(&challenge, &registration, NOW).is_err());
    }

    #[test]
    fn the_signature_binds_project_revision_release_and_target() {
        let key = SigningKey::from_bytes(&[9; 32]);
        let challenge = challenge(&key);
        let registration = registration(&key, &challenge);
        let signed: serde_json::Value = serde_json::from_slice(
            &external_deployment_signing_bytes(&challenge, &registration).unwrap(),
        )
        .unwrap();
        assert_eq!(signed["project_id"], challenge.project_id.to_string());
        assert_eq!(signed["project_revision"], serde_json::json!(3));
        assert_eq!(signed["release_id"], challenge.release_id.to_string());
        assert_eq!(signed["target"], "native");

        // Signed by the trusted key, but for another project, revision, or
        // target than the challenge was issued for.
        let elsewhere: [fn(&mut ExternalDeploymentRegistration); 3] = [
            |registration| registration.project_id = Uuid::now_v7(),
            |registration| registration.project_revision += 1,
            |registration| registration.target = SnapshotTarget::Managed,
        ];
        for move_elsewhere in elsewhere {
            let mut other = registration.clone();
            move_elsewhere(&mut other);
            let other = sign(&key, &challenge, other);
            let error = verify_external_deployment(&challenge, &other, NOW).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("external_deployment_identity_mismatch"),
                "{error}"
            );
        }

        // And a valid signature does not survive a changed revision.
        let mut altered = registration;
        altered.project_revision += 1;
        let mut moved = challenge.clone();
        moved.project_revision += 1;
        let error = verify_external_deployment(&moved, &altered, NOW).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("external_deployment_signature_invalid"),
            "{error}"
        );
    }
}
