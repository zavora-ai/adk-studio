# Enterprise Preview contract

Enterprise Preview is a short-lived execution of an immutable Studio snapshot
and a successful Sprint 15 build. It does not create a release, agent version,
deployment, or active environment revision.

## Identity

Every Preview record pins the workspace, project revision, snapshot/checksum,
successful build and output artifact checksum, entrypoint manifest checksum,
target, optional environment, secret-free binding/policy fingerprints, expiry,
turn ceiling, and cost ceiling.

The API loads the build and snapshot inside the authenticated workspace. IDs in
the body are never accepted as workspace or actor authority. A build is eligible
only when its tests and every generated-target protocol smoke step passed.

## Execution

- Native Preview regenerates from the exact locked snapshot and runs the
  generated executable in the ADK sandbox worker. The selected build artifact
  checksum remains on the Preview evidence record. Generated Cargo package
  names include the snapshot checksum, preventing parallel builds from sharing
  the wrong executable while retaining a shared dependency cache.
- Managed Preview starts the target worker with only resolved binding values.
  The worker converts the canonical LLM-agent root into `ManagedAgentDef`, then
  uses `DefaultManagedAgentRuntime` for the session and turns.
- Both paths speak the generated-target protocol, so Local Run and Preview can
  compare snapshot, entrypoint manifest, protocol, and build evidence identity.

## Binding and policy boundary

The optional environment must be active and in the same workspace.
Environment-specific credentials take precedence over workspace defaults. A
Preview credential is represented in evidence by an opaque handle descriptor
scoped to `studio.preview:<entrypoint_id>` and an expiry; plaintext is injected
only into the isolated child. Credential access is audit logged.

`AgentSessions` is checked before Preview routes. PostgreSQL admission is
serialized per workspace and enforces concurrent and monthly session quotas. A
requested cost ceiling cannot exceed tenant budget policy. Runtime usage is
conservatively valued at USD 20 per million tokens from private normalized
runtime usage until Sprint 18 supplies the provider price catalog; redacted
replay evidence is never used for billing. Reaching the ceiling stops Preview.
Expiry is at most one hour.

## Lifecycle and replay

States are `starting`, `ready`, `running`, `completed`, `cancelled`, `failed`,
`stopped`, and `expired`. Ordered events use the existing workspace-scoped
runtime evidence log, and `/events?after=<sequence>` supports SSE replay. State
inspection reconstructs visible state from ordered `state_change` deltas.

Mutating routes are covered by platform audit middleware, including start,
turn, cancellation, stop, interrupt response, resume, and expiry cleanup.
Snapshot pins are released idempotently at terminal state.

## Routes

| Method | Route | Purpose |
| --- | --- | --- |
| `GET` | `/api/v1/studio/projects/{id}/preview-candidates` | Successful conformant builds |
| `POST` | `/api/v1/studio/preview-sessions` | Start from one exact build |
| `GET` | `/api/v1/studio/preview-sessions/{id}` | Read identity and lifecycle |
| `POST` | `/api/v1/studio/preview-sessions/{id}/turns` | Send a text turn |
| `GET` | `/api/v1/studio/preview-sessions/{id}/events?after=N` | Replay/follow SSE events |
| `GET` | `/api/v1/studio/preview-sessions/{id}/state` | Inspect reconstructed state |
| `POST` | `/api/v1/studio/preview-sessions/{id}/cancel` | Cancel and terminate Preview |
| `POST` | `/api/v1/studio/preview-sessions/{id}/stop` | Gracefully stop worker |
| `POST` | `/api/v1/studio/preview-sessions/{id}/interrupt-response` | Answer an interrupt |
| `POST` | `/api/v1/studio/preview-sessions/{id}/resume` | Resume a checkpoint |
| `POST` | `/api/v1/studio/preview-session-cleanup` | Expire sessions/release pins |
