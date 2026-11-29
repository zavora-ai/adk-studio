# Studio release and deployment contract

Sprint 17 turns a proven execution snapshot into an immutable Enterprise
release and a health-gated environment deployment. It does not regenerate the
project or infer success from a browser callback.

## Release identity

`POST /api/v1/studio/projects/{project_id}/releases` requires an
`Idempotency-Key` header and names an existing snapshot, successful persisted
build, semantic version, release name, warnings, and acknowledgements. The API
verifies that identity in the authenticated workspace, requires passing tests
and protocol smoke with matching provenance, promotes compatible pre-release
builds without changing their content, and makes the snapshot durable.

The same key and identity returns the original release. A reused key or semantic
version cannot point at different snapshot or artifact content. Release rows and
release/build associations reject update and delete operations at the database
boundary.

## Registry and version identity

The Enterprise adapter resolves an agent by the stable tuple
`(workspace_id, source_project_id, source_entrypoint_id)`. Display names do not
participate in identity. Each semantic version creates at most one immutable
`agent_versions` row and records its release, build, entrypoint manifest,
private artifact, and checksums.

## Deployment binding set

`POST /api/v1/studio/deployments/validate` performs no registry or environment
mutation. It verifies the active environment belongs to the workspace and
constructs a versioned `DeploymentBindingSet` containing the exact runtime
slots, secret-free vault/service references, release and environment IDs,
policy overrides, and a normalized SHA-256 fingerprint.

Credential values are not decrypted during validation and never enter the
request, response, deployment row, logs, or analytics. Activation bindings use
stable UUIDs and typed manual, API, webhook, schedule, event, file-watch, or
realtime kinds. Ingress bindings explicitly name HTTP, SSE, WebSocket, A2A,
ACP, AWP, or generated-target protocol and version, authentication class,
route, certificate credential reference, origin/network limits, retries, and
content/deduplication mappings. Unsupported gateway execution returns a stable
blocker instead of pretending the transport is live.

## Health-gated activation

`POST /api/v1/studio/deployments` also requires an `Idempotency-Key`. One
transaction resolves or creates the stable registry agent, creates or reuses
the immutable version, and appends a pending deployment revision. The target is
then started through the same managed/native worker and generated-target
protocol used by Preview. Handshake, entrypoint discovery, and session start are
the health gate.

Only a successful health gate marks the revision `healthy`, makes it active,
and updates the registry's current version. A failed or timed-out gate records
`failed` and leaves the previous active deployment untouched. Internal
`studio_deployment_events` rows and HTTP `audit_events` are append-only.

## Promotion, rollback, and external controllers

Promotion accepts only an active healthy source and a later active environment.
It preserves release, snapshot, build, and artifact identity, then repeats all
destination entitlement, environment, credential, route, runtime-binding, and
health checks. Rollback appends a new revision from the complete prior artifact,
binding set, ingress, and policy fingerprint; it never mutates or deletes
deployment history.

External deployment export returns immutable identity plus a one-time Ed25519
challenge and no secret value. The signed registration binds the project,
project revision, target, release, build, artifact, entrypoint, environment,
binding fingerprint, and challenge nonce; a mismatch on any of them is refused.
Challenge consumption and receipt insertion are one transaction, so replayed,
expired, or partially stored receipts are never recorded.

The signing key is supplied by the caller, so a stored receipt is recorded as
`self_attested` and carries `verification` and `checked_at`. It is a record of
what the controller reported, not independent evidence: no receipt creates,
activates, or marks healthy a deployment. A challenge exported before this
binding existed is refused with `external_deployment_challenge_outdated`.

## Authorization

Release routes require Visual Builder, Agent Registry, and Artifacts.
Deployment routes additionally require Environments, Agent Sessions, and
Protocols. The handler checks the target-specific `managed_agents` or
`custom_code` capability after loading the immutable snapshot. Every store
lookup and mutation includes `workspace_id`; resources in another workspace are
reported as not found.
