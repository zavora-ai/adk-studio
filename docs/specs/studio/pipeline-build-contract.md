# Studio pipeline and build contract

This document describes the checked-in Sprint 15 behavior. Pipeline strategy
is operational metadata; it is never part of the authored project document or
execution-snapshot checksum.

## Editable defaults

`GET/PUT /api/v1/studio/projects/{project_id}/pipeline-strategy` reads and
updates a typed `PipelineStrategy`. Updates require `expected_revision`; a
stale update returns `409 Conflict`. The normal Studio flow remains Save → Run.
The **Advanced pipeline** dialog exposes the preset and the independently
editable snapshot automation, emitter, build executor, run location,
deployment controller, and evidence gates.

Each build request may include authorized `overrides`. The API resolves and
records the effective choices on that build without changing the stored
strategy or snapshot:

```http
POST /api/v1/studio/snapshots/{snapshot_id}/builds
Content-Type: application/json

{
  "entrypoint_id": "<entrypoint UUID>",
  "overrides": {
    "emitter": "native_rust",
    "build_executor": "enterprise",
    "run_location": "local",
    "deployment_controller": "enterprise"
  }
}
```

Local execution launches `--studio-pipeline-build-worker` as a separate
process. The child receives a serialized `BuildWorkerRequest` containing only
workspace, operation, snapshot-artifact, checksum, entrypoint, emitter, and
output-prefix identities. Its inherited environment is allowlisted; production
database, billing, OAuth, SMTP, analytics, and tenant-vault values are absent.
The same command is the contract for a scale-to-zero Enterprise ECS task.

Enterprise build requests return `202 Accepted` and a durable `building` record.
In production the API writes the secret-free request and snapshot to the
dedicated build-job EFS access point and starts one scale-to-zero Fargate task.
`GET /builds/{build_id}` reconciles the atomically written worker outcome,
persists verified output in private artifact storage, and removes the transport
files. It never claims success before a worker result arrives. The endpoints are:

- `POST/GET /snapshots/{snapshot_id}/builds`
- `GET /builds/{build_id}`

## Build evidence

A successful isolated worker result contains:

- exact source and output file manifests with SHA-256 checksums;
- the canonical dependency-lock checksum and native `Cargo.lock`;
- Rust and ADK-Rust toolchain identity;
- a CycloneDX 1.6 SBOM component list;
- snapshot/source/dependency checksums in provenance;
- a checksum of redacted build logs; and
- handshake, entrypoint discovery, scripted turn, cancellation, and shutdown
  results for generated-target protocol version 1.0.

Managed snapshots produce `managed-definition.json` and
`dependency-lock.json` without invoking Cargo. Native snapshots emit and build
the Rust target. Artifact manifests contain metadata only in PostgreSQL; the
snapshot and production artifact bytes remain private object-store concerns.
Run pins the successful build ID, reloads that exact workspace-scoped artifact,
and executes its native binary; it does not rebuild inside the API container.

## External CI/CD

Export exact locked source with:

```http
POST /api/v1/studio/snapshots/{snapshot_id}/external-build-export
Content-Type: application/json

{
  "entrypoint_id": "<entrypoint UUID>",
  "signing_key_id": "github-actions-production",
  "public_key_base64": "<32-byte Ed25519 public key, base64>"
}
```

The response includes base64 source files, a source manifest, and a one-time
30-minute challenge bound to the exact snapshot, source, dependency lock, and
trusted signing key. The challenge nonce (`adk-external-build-v1:...`) also
encodes the project, revision, and entrypoint, so the signature covers them.
Export refuses an entrypoint that is not in the snapshot. CI builds those files, runs the same protocol smoke suite,
and submits `ExternalBuildRegistration` to:

```http
POST /api/v1/studio/external-builds
```

CI signs the canonical JSON representation produced by
`external_registration_signing_bytes`: challenge ID, challenge nonce, snapshot
checksum, output checksum, evidence, and signing-key ID, in that field order.
The signature is Ed25519 and encoded as base64.

Every external build is recorded with build status `unverified`, never
`succeeded`. Its `external_verification` has its own status, which is never
`verified`:

- `self_attested`, with the `signing_key_id`, when every check passes. The
  signing key is supplied by the same caller that exports the source, so a
  valid signature proves only that the evidence was not altered after signing,
  not that an independent builder produced it.
- `unverified`, with `reasons`, when any check fails. Each reason names one
  failed check: `challenge_mismatch`, `signing_identity_untrusted`,
  `challenge_expired`, `challenge_time_invalid`, `snapshot_checksum_mismatch`,
  `source_checksum_mismatch`, `dependency_lock_mismatch`,
  `output_checksum_mismatch`, `sbom_missing`, `provenance_missing`,
  `conformance_failed` (tests or a protocol smoke operation failed), or
  `signature_invalid`.

```json
{
  "status": "unverified",
  "external_verification": {
    "status": "self_attested",
    "signing_key_id": "github-actions-production"
  }
}
```

A challenge is consumed by its first registration. A registration for a
different entrypoint than the challenge was issued for, or a challenge issued
before nonce binding existed, is refused.

Self-attested evidence never satisfies a gate that requires independent
verification. Run, Preview, release publication, and deployment all require a
`succeeded` build, and both build stores (standalone memory and PostgreSQL)
refuse to write a `succeeded` build that carries `external_verification`. An
external build also has no Enterprise-held output artifact. It therefore
cannot be run, previewed, released, or deployed.

Before this status existed, an external build that passed every check was
stored as `succeeded` with `external_verification.status` `verified`. Such a
record reads back as an `unverified` build whose verification is
`self_attested`. Its PostgreSQL `status` column can still say `succeeded`, so
release publication checks the record's status as well as the column.

External deployment receipts use the same `self_attested` status; see the
Studio section of the [API reference](../../api.md).

## Operator smoke

1. Create a native snapshot and note its checksum.
2. Change the project from Simple to Governed, then request an Enterprise build
   overridden to run locally. Confirm the build and snapshot retain the noted
   checksum.
3. Change the default back to Local. Confirm only `pipeline_revision` changes.
4. Export the original snapshot with a dedicated CI Ed25519 public key.
5. Build the exported files, submit complete signed evidence, and confirm the
   build is `unverified` and its `external_verification` is `self_attested`
   with your signing key ID. Confirm it is not offered as a Preview candidate
   and that publishing a release from it is refused.
6. Alter the output checksum or protocol result and repeat with a new challenge.
   Confirm the build is `unverified`, its `external_verification` is
   `unverified`, and the reasons name the failed check.
