# ADK Studio target-architecture implementation sprints

This is the execution plan for the
[target architecture](target-architecture.md). It replaces the earlier
`studio-next` completion tracker, whose checkmarks described prototype work but
did not prove the canonical architecture or an end-to-end product.

Existing code in `adk-studio/` and `adk-studio-next/` is reusable input. It is
not credited as complete until the relevant sprint's acceptance tests pass.
These are dependency-ordered, independently testable work packages rather than
calendar estimates. Team capacity determines whether one package occupies one
iteration or is split internally.

Sprint 0 evidence is recorded in the
[capability baseline](capability-baseline.json) and
[smoke runbook](baseline-smoke.md).

> **Status (2026-10-17).** Checkboxes below record accepted sprint evidence,
> not a claim about every later change. Sprints 0 to 7 and 14 to 18 are checked
> complete. Sprint 8 has one of six items checked, sprints 9 to 12 none, and
> Sprint 13 two of five. In Sprint 19, S19.1, S19.2, and S19.6 are open. Two
> statements in this plan no longer match the product: rule 7 below (the
> console was moved off its old boundary on 2026-08-24, commit `5d749f5`, and
> now embeds `/studio-next/` for every tenant entitled to Visual Builder), and
> S19.4, whose console half did not ship that way (the per-tenant flag opens
> only `/studio/`; the console does not select it). S19.6, removing
> `/studio-next`, is open while `/studio-next/` is the product surface.

## 1. Rules for every sprint

A sprint is complete only when all of the following are true:

1. It produces a user-visible, API-visible, or contract-visible outcome that
   can be demonstrated without unfinished later sprints.
2. Its tests use real domain behavior. A button, generated string, browser
   redirect, or mocked success response is not completion evidence.
3. New persistence is covered by a migration and both same-workspace and
   cross-workspace tests. Every query explicitly scopes `workspace_id`.
4. New mutations are authenticated, entitlement-checked where applicable,
   idempotent where retried, and audit-tested without recording secrets.
5. Unsupported target behavior returns a stable blocker; it never degrades to a
   no-op, comment, substitute agent, or false successful status.
6. The standalone path keeps working without PostgreSQL, Redis, S3, ECS, or an
   Enterprise environment unless the sprint explicitly tests an Enterprise
   surface.
7. The existing production Console remains behind its current route/feature
   boundary until Sprint 19 cutover gates pass. *(Superseded on 2026-08-24:
   the console embeds `/studio-next/` for every entitled tenant; see the status
   note above.)*
8. Documentation and generated Rust/TypeScript contract fixtures change in the
   same commit as the behavior.

Each completed sprint must attach an evidence bundle to its pull request or CI
run:

- exact test commands and results;
- the fixture, API request, or browser path used for the acceptance demo;
- produced checksums/artifact IDs with secrets redacted;
- screenshots only as UI evidence, never as runtime evidence; and
- explicit exclusions deferred to later sprints.

### Common quality gate

Run the relevant subset while developing, then run this complete gate before a
sprint is accepted:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

cd adk-studio-next/ui
npm ci
npm run verify
npm run build

cd ../../console
npm ci
npm run lint
npm run build
```

Database-backed tests introduced by a sprint run against disposable PostgreSQL
and Redis, never production:

```bash
cargo test -p ep-store -- --ignored --test-threads=1
cargo test -p ep-api --test api_integration -- --ignored --test-threads=1
```

If a new canonical crate is named `adk-studio-core`, it is added to the workspace
gate from Sprint 1 onward.

## 2. Dependency and delivery map

| Sprint | Independently demonstrable result | Depends on | Parallel opportunity |
| --- | --- | --- | --- |
| 0 | Trusted baseline and executable parity fixtures | None | None |
| 1 | Canonical core document and generated TS contract | 0 | None |
| 2 | Honest v1 and `studio-next` import reports | 1 | Can overlap late Sprint 3 work |
| 3 | Revisioned standalone and PostgreSQL project storage | 1 | Can overlap Sprint 2 |
| 4 | Canonical create/edit/save/reload UI slice | 3 | None |
| 5 | Immutable snapshots, locks, and entrypoint manifests | 1, 3 | Can overlap UI polish in Sprint 4 |
| 6 | Old-Studio-simple `Save -> Run` against a real local target | 4, 5 | Unlocks several lanes |
| 7 | Core ADK agent kinds execute through the same Run path | 6 | Parallel with Sprints 9, 12, and 13 |
| 8 | Models, tools, policies, realtime, custom, and remote agent boundaries | 7 | Parallel with Sprints 10 and 12 |
| 9 | Complete declarative workflow graph core | 6 | Parallel with Sprints 7, 12, and 13 |
| 10 | Actions, durability, interrupts, checkpoints, and functional workflows | 9 | Parallel with Sprint 8 |
| 11 | Portable ADK-Rust teams execute with exact coordination semantics | 7, 10 | Parallel with Sprint 14 |
| 12 | Typed runtime bindings and durable session identity | 6 | Parallel with Sprints 7 and 9 |
| 13 | Evaluations, replayable events, timeline, cost, and telemetry | 6 | Parallel with Sprints 7 and 9 |
| 14 | Immutable templates and cross-project component packages | 2, 5 | Parallel with Sprint 11 |
| 15 | Editable pipeline strategies and local/platform/external builds | 6, 12 | None |
| 16 | Enterprise Preview uses the same snapshot target as local Run | 13, 15 | None |
| 17 | Durable release, registry version, and health-gated manual deployment | 14, 16 | None |
| 18 | Activations, ingress, promotion, rollback, and external receipts | 17 | None |
| 19 | Security proof, migration, cutover, and removal of duplicate Studio | All prior | None |

The order is intentionally vertical. Sprint 6 restores a small but honest
product before the broad ADK surface is added. Later sprints expand what the
same Run, Preview, and Deploy contracts support instead of creating parallel
runtimes.

## Sprint 0 — establish the factual baseline

**Outcome:** the team can prove what v1 and `studio-next` currently preserve,
execute, fake, or lose. No future sprint relies on completion checkmarks alone.

**Scope**

- [x] S0.1 Freeze representative full-feature v1 and `studio-next` project
      fixtures, including all agent kinds, all 14 action types, workflows,
      teams, tools, skills, guardrails, services, credentials, tests, and layout.
- [x] S0.2 Add provider-free smoke fixtures and one opt-in OpenAI live fixture;
      document which credentials the live test requires.
- [x] S0.3 Generate a machine-readable capability inventory with `working`,
      `partial`, `placeholder`, and `missing` states backed by code/test links.
- [x] S0.4 Add negative fixtures for known silent-degradation cases: missing
      graph entry, unsupported remote node, unmapped action mode, missing
      service, invalid handoff, and plaintext credential.
- [x] S0.5 Record the current standalone and Enterprise route/API smoke flows so
      regression tests can run before any schema replacement.

**Automated acceptance**

- Every inventory row names at least one executable test or a stable blocker
  fixture; no row is marked working from a palette label or serializer alone.
- Golden fixtures parse on the branch-point binaries and are immutable test
  inputs.
- Negative fixtures fail for their intended stable reason.

**Manual acceptance**

1. Open one v1 fixture and one `studio-next` fixture.
2. Run the recorded smoke command for each.
3. Compare its observed behavior with the generated inventory.

**Not in this sprint:** schema repair, new UI, or migration implementation.

**Automated proof recorded 2026-08-22:** both Studio suites, strict
`adk-studio-next` Clippy, all eight generated-project compile probes, both
provider-free process probes, 96 UI tests/type/theme checks, the UI production
build, and the Enterprise mount boundary tests pass. The optional paid OpenAI
turn remains opt-in by design. The repository-wide formatting gate still
reports pre-existing formatting outside the changed baseline files.

## Sprint 1 — canonical `adk-studio-core`

**Outcome:** one infrastructure-free Rust contract represents projects,
components, entrypoints, layout separation, versions, and stable identity.

**Scope**

- [x] S1.1 Add `adk-studio-core` with no database, HTTP, AWS, UI, or Enterprise
      dependencies.
- [x] S1.2 Implement the `StudioProjectDocument` envelope and versioned agent,
      workflow, team, tool, service-requirement, entrypoint, evaluation, and
      settings collections using UUID identity.
- [x] S1.3 Store executable semantics separately from layout/presentation state.
- [x] S1.4 Define schema-version rejection and forward-compatible extension
      fields; do not deserialize an unknown major version as the current model.
- [x] S1.5 Generate TypeScript types or checked contract fixtures from the Rust
      source of truth and fail CI when they drift.
- [x] S1.6 Define normalized executable and layout checksum algorithms with
      checked fixtures.

**Automated acceptance**

- Rust JSON round-trip tests cover every tagged variant.
- Rust and TypeScript read the same golden documents.
- Moving a canvas node changes the layout checksum but not the executable
  checksum.
- Changing a prompt, edge, policy, entrypoint, or requirement changes the
  executable checksum.
- Duplicate IDs, invalid keys, dangling local references, and unknown major
  versions are rejected with stable codes.

**Manual acceptance**

Run a small contract-inspection CLI against a golden project and display its
schema version, component counts, executable checksum, and layout checksum.

**Not in this sprint:** legacy import, persistence, code generation, or runtime.

**Proof recorded 2026-08-22:** 18 canonical contract tests cover every tagged
union, schema/key/digest rejection, identity and reference validation, the
shared Rust/TypeScript golden fixture, and executable/layout checksum
separation. Strict crate Clippy and formatting pass; the dependency tree
contains only serialization, identity, hashing, version, and error crates. The
contract-inspection example reports component counts, both checksums, and zero
findings without a host process.

## Sprint 2 — semantic importers and migration reports

**Outcome:** a developer can inspect exactly how a v1 or `studio-next` project
would migrate before anything is saved or overwritten.

**Scope**

- [x] S2.1 Implement separate v1 and `studio-next` import adapters into the
      canonical document.
- [x] S2.2 Return a `MigrationReport` containing mapped fields, transformed
      fields, warnings, blockers, and archived-source attachments.
- [x] S2.3 Preserve stable behavior for sequential/router/graph/tool agents by
      mapping each to its real canonical type; reject fictional equivalents.
- [x] S2.4 Migrate visual triggers to entrypoint activations and verify that no
      trigger becomes an executable no-op node.
- [x] S2.5 Add an import-preview CLI/API that performs no writes.
- [x] S2.6 Make imports deterministic: the same source and options produce the
      same normalized document and report.

**Automated acceptance**

- Every executable source field in the Sprint 0 fixtures is mapped or appears
  in a blocker; no executable field disappears silently.
- Golden expected migration reports are reviewed and checked in.
- Importing twice produces the same executable checksum.
- A blocked import leaves storage unchanged.

**Manual acceptance**

Import one full v1 fixture in preview mode, inspect its report, and open the
canonical result read-only. Repeat with `studio-next`.

**Not in this sprint:** bulk workspace migration or production cutover.

**Automated proof recorded 2026-08-22:** 26 canonical contract/import tests and
20 `adk-studio-next` API tests pass, including reviewed v1 router, composite,
graph-marker, and tool-agent probes; strict Clippy and crate formatting pass.
The router probe is grounded in the legacy generator's actual
`LlmConditionalAgent` boundary: selected targets remain internal and the outer
workflow is exactly `START -> router -> END`, preventing double execution.
Golden reports prove every full-fixture leaf is mapped, transformed, or blocked;
repeat imports are byte-for-byte deterministic, and the authenticated preview
API proves a blocked import leaves the project store empty. The standalone CLI
accepts a reviewed chatbot fixture with zero blockers and writes nothing.

## Sprint 3 — revisioned persistence and concurrency

**Outcome:** standalone and Enterprise hosts expose the same project lifecycle,
with immutable revision history and no lost updates.

**Scope**

- [x] S3.1 Replace the mutable schema column as the canonical write path with
      `studio_projects` metadata and immutable `studio_project_revisions`.
- [x] S3.2 Add current revision and separately revisioned pipeline-strategy
      metadata.
- [x] S3.3 Evolve `ProjectStore` so both memory/local and PostgreSQL adapters
      implement create, list, load, save-with-precondition, history, restore,
      and delete consistently.
- [x] S3.4 Implement the canonical `/api/v1/studio/projects` document and
      revision routes, retaining temporary compatibility aliases only where
      migration needs them.
- [x] S3.5 Record the authenticated author for every revision and audit every
      mutation.
- [x] S3.6 Make migrations forward-compatible with a one-task ECS rollout.

**Automated acceptance**

- Two writers saving the same revision produce one success and one `409` with
  current revision metadata.
- Restoring revision N creates revision N+1; it does not rewrite history.
- Two-workspace tests prove list, load, save, history, restore, and delete
  isolation in both adapters.
- Audit rows contain user/resource IDs and action, but no document body.
- Old rows remain readable through the migration adapter.

**Manual acceptance**

Open the same project in two browser sessions, save conflicting edits, observe
the conflict/reload flow, then restore an earlier revision.

**Not in this sprint:** snapshot, runtime, or deployment storage.

**Automated proof recorded 2026-08-22:** the memory adapter tests cover the
complete scoped lifecycle, stale writers, append-only restore, cross-store name
uniqueness, and independently revisioned pipeline metadata. The canonical HTTP
tests exercise create/load/save/history/restore/delete, return structured
revision metadata on `409`, and hide foreign-workspace projects. A real
PostgreSQL 17 disposable-cluster test applies every migration, proves the same
workspace and concurrency behavior, verifies `ep_app` has no revision UPDATE or
DELETE privilege, and confirms an old-task column-set INSERT remains readable as
a revision-zero migration preview while staying read-only. Enterprise scope
injection records the authenticated author, and audit parsing records canonical
project IDs and restore/pipeline sub-actions without request bodies. All
`adk-studio-next`, `ep-store` library, and `ep-api` library tests pass; strict
Clippy and package formatting pass. The implementation matches architecture
section 4.1: document/layout JSON and checksums are immutable revisions, while
pipeline strategy remains operational metadata outside executable checksums.

## Sprint 4 — canonical authoring vertical slice

**Outcome:** a developer can create, edit, save, close, and reopen one canonical
LLM agent and manual entrypoint through the existing Studio Next visual shell.

**Scope**

- [x] S4.1 Point project creation and editor state at generated canonical types,
      removing the hand-maintained TypeScript schema as an authority.
- [x] S4.2 Support a blank project, one LLM agent, one manual entrypoint, project
      metadata, and layout.
- [x] S4.3 Implement create/delete/duplicate, undo/redo, autosave status,
      revision conflict handling, and last-opened scope as non-sensitive UI
      preferences.
- [x] S4.4 Keep secrets and session tokens out of local storage and use the
      shared authenticated API client in Enterprise mode.
- [x] S4.5 Present `Save` and `Run` as the default toolbar; Run may accurately
      report “not available until Sprint 6” but cannot fake success.

**Automated acceptance**

- UI command tests cover create, edit, duplicate, delete, undo, and redo.
- A save/reload browser test preserves executable fields and layout.
- A layout-only move leaves the executable checksum unchanged.
- A stale save renders the server conflict without discarding the local edit.
- No password, cookie, provider key, vault value, or bearer token is stored in
  browser-accessible storage.

**Manual acceptance**

Create a project, configure its agent and entrypoint, move the node, reload the
browser, and confirm both configuration and layout return.

**Not in this sprint:** live inference, complete agent kinds, workflows, or
teams.

**Proof recorded 2026-08-22:** the Rust-owned authoring projection generates
the TypeScript contract consumed by the existing Studio Next UI. Canonical
create/load/save/document routes cover blank and single-LLM projects and return
structured optimistic-revision conflicts. The view adapter round-trips project
and agent metadata, provider/model/instruction, manual-entrypoint identity, and
layout, while rejecting tools, future behavior fields, workflows, services,
teams, and tests instead of dropping them. UI command and preference tests bring
the UI suite to 108 passing tests; only scope and last-project ID enter local
storage. Package tests, strict Clippy, formatting, generated-type validation,
theme scan, TypeScript checking, and the production UI build pass. The browser
acceptance edited metadata and agent fields, moved the node, exercised
undo/redo, reloaded the saved revision, and observed a two-tab stale-save
conflict without losing the stale tab's local edit. The fresh browser console
reported zero errors or warnings. `Run` remains an explicit Sprint 6 blocker
and does not simulate inference.

## Sprint 5 — resolver, immutable snapshots, and manifests

**Outcome:** an exact project revision can be resolved into an immutable,
inspectable execution snapshot without publishing a release.

**Scope**

- [x] S5.1 Implement authored, locked, and runtime reference boundaries for
      local components.
- [x] S5.2 Resolve only the components reachable from a selected entrypoint and
      record the complete dependency graph.
- [x] S5.3 Produce `ResolvedEntrypointManifest`, binding requirements,
      capability results, dependency lock, source checksum, and manifest
      checksum.
- [x] S5.4 Add memory/local and PostgreSQL/S3 snapshot stores with ephemeral and
      durable retention classes.
- [x] S5.5 Add snapshot create/list/get and entrypoint-manifest API routes with
      idempotency and audit.
- [x] S5.6 Implement safe cleanup rules for expired, unpromoted snapshots with no
      active session.

**Automated acceptance**

- Same revision, target, lock, and options reuse the same snapshot.
- Layout changes do not create a different executable snapshot.
- Unreachable components do not create binding requirements or blockers.
- Conflicting reachable requirements report both consumer paths.
- A snapshot remains resolvable with the mutable project unavailable.
- Cross-workspace snapshot and artifact access is rejected.

**Manual acceptance**

Create a snapshot from the Sprint 4 project and inspect its locked root,
entrypoint, capabilities, required bindings, and checksums through the API.

**Not in this sprint:** durable release identity, Cargo build, or inference.

**Proof recorded 2026-08-22:** `adk-studio-core` resolves selected local
entrypoints into a pruned, self-contained source document, role-aware locked
dependency graph, coalesced binding consumers, capability decisions, and
deterministic source/lock/manifest/snapshot checksums. Package references fail
closed until Sprint 14 supplies its registry. The shared snapshot store has
memory and PostgreSQL/private-artifact implementations, independent
idempotency claims, durable/ephemeral retention, and cleanup restricted to
expired, unpromoted snapshots with zero active sessions. Canonical scoped APIs
create/reuse, list, load, and inspect entrypoint manifests; mutation audit
classification records snapshot creation and cleanup.

Core/store/API tests prove unreachable invalid components do not block a
selected entrypoint, binding conflicts retain both consumer paths, equivalent
layout-only revisions reuse one snapshot, idempotency keys reject different
content, deleted projects do not remove snapshots, and foreign workspaces
cannot access snapshot metadata or artifacts. The disposable PostgreSQL
integration test applies migration `20260822000043`, round-trips the private
artifact, and passes the same deletion/isolation checks. Strict Clippy for the
four affected crates and their targets passes. A standalone API demonstration
created snapshot `01a02ab4-6a93-77e0-8480-6943da533eb1`, inspected its two
bindings and three checksums, reused it idempotently, deleted the mutable
project, and loaded the snapshot again. IDs are local ephemeral evidence, not
production identifiers.

## Sprint 6 — simple local Run and generated-target protocol

**Outcome:** the old-Studio-simple path is restored: `Save -> Run` starts real
inference without asking for a release, build executor, environment, or
deployment strategy.

**Scope**

- [x] S6.1 Define and version the generated-target protocol: handshake,
      entrypoint discovery, start session, input, ordered events, cancellation,
      interrupt response, resume, health, and shutdown.
- [x] S6.2 Implement a local Studio host and separate sandbox worker; neither
      runs generated code or Cargo inside the host/API process.
- [x] S6.3 Emit and compile the Sprint 4 LLM-agent native target from its exact
      snapshot using a local cache.
- [x] S6.4 Add `POST /runs` orchestration that automatically snapshots, resolves,
      prepares the target, and starts the session.
- [x] S6.5 Stream real protocol events into the Console and keep scripted Test a
      separate operation.
- [x] S6.6 Add local environment/vault-reference credential resolution without
      serializing a secret into the snapshot, generated source, logs, or UI.

**Automated acceptance**

- Provider-free protocol smoke launches a generated process, discovers the
  entrypoint, completes a scripted turn, cancels, and shuts down.
- An opt-in OpenAI test compiles the generated target and completes one real
  turn; it skips clearly when the test credential is absent.
- The session reports the exact snapshot, target/build, entrypoint manifest,
  and binding fingerprints.
- Killing the child cannot kill the Studio host; time, memory, filesystem, and
  network policies are tested.
- The default UI contains no required Release, Build, Preview, or Environment
  form before first Run.

**Manual acceptance**

Start standalone Studio with no PostgreSQL, Redis, S3, or AWS configuration;
create the Sprint 4 agent, click Run, send a prompt, observe streamed output,
stop it, and run it again.

**Not in this sprint:** Enterprise Preview or deployment.

**Proof recorded 2026-08-22:** the infrastructure-free core owns generated-
target protocol `1.0` with all required commands and ordered session events.
The provider-free conformance target negotiates, discovers its locked
entrypoint, starts a pinned session, completes a scripted turn, cancels,
shuts down, and can be restarted after its child is killed. Canonical
`POST /projects/{id}/runs` automatically saves through the revision API,
resolves an ephemeral exact snapshot, resolves only reachable bindings,
prepares a checksum-addressed native Cargo target, and launches it outside the
API process. Session records pin project revision, snapshot/build, entrypoint
manifest, binding, subject, effective policy, and the actual isolation class.

The native LLM target compiled against published ADK-Rust `2.0.0`, negotiated
the same protocol, and completed a real OpenAI turn. Standalone resolution
reads only the named provider environment variable. Enterprise resolution
loads only the matching workspace vault credential, decrypts under the owning
tenant key, records the credential injection in `credential_access_log`, and
injects the value only into a cleared child environment. Snapshot/source/build
records retain only a vault ID/version descriptor and normalized fingerprint.
Active sessions pin ephemeral snapshots until Stop. The Console consumes the
real SSE log through the existing bottom dock; scripted cases remain under
Tests.

The local worker uses the published OS enforcer when available, a separate
process group, a cleared environment, a 120-second CPU limit, a 256-descriptor
limit, and a 1 GiB address-space limit on Linux. The published sandbox's
domain-filter profile is not usable across supported hosts, so model targets
currently record an explicit binary network-allow policy rather than claiming
provider-domain enforcement. A host without its OS enforcer reports
`subprocess_only`; it is never mislabeled as OS-enforced.

## Sprint 7 — core ADK agent-kind execution

**Outcome:** every composition-oriented ADK agent kind can be authored,
round-tripped, emitted, and exercised through the Sprint 6 Run path.

**Scope**

- [x] S7.1 Implement canonical and UI inspectors for LLM, CodeAct, Sequential,
      Parallel, Loop, Conditional, and LLM-Conditional agents.
- [x] S7.2 Implement `RunnableRef` members with stable IDs and role validation.
- [x] S7.3 Map each kind to its published ADK-Rust primitive; no TypeScript or
      generated-code substitute scheduler is allowed.
- [x] S7.4 Implement deterministic provider-free fixtures for branching,
      looping, parallel merge, failure, timeout, and cancellation.
- [x] S7.5 Keep graph workflows and teams as separate composition types rather
      than adding fictional `AgentKind` variants.

**Automated acceptance**

- Each kind has schema/UI round-trip, validation, emitter, compile, protocol,
  and provider-free execution tests.
- Invalid cycles, missing members, incompatible roles, and unsupported target
  profiles fail before Run with stable codes.
- Sequential ordering, bounded looping, deterministic conditional routing, and
  parallel completion/merge are asserted from runtime events.

**Manual acceptance**

Open one project containing each kind and Run the deterministic demonstration
entrypoint without configuring an Enterprise environment.

**Not in this sprint:** realtime media, custom code, remote protocols, or teams.

**Checked-in evidence.** `adk-studio-core::CanonicalAuthoringProject` exposes
all seven kinds through Rust-generated TypeScript bindings, preserves typed
local runnable references, and fails closed for unsupported fields. Canonical
validation reports empty compositions, invalid loop bounds, dangling members,
empty routes, and recursive agent graphs with stable codes. The native emitter
constructs the published `LlmAgent`, `CodeActAgent` with `MontyRuntime`,
`SequentialAgent`, `ParallelAgent`, `LoopAgent`, `ConditionalAgent`, and
`LlmConditionalAgent` primitives directly. It pins Rust 1.95 and
`get-size2=0.10.1` in generated targets because the published Monty dependency
requires both constraints.

`all_composition_kinds_execute_through_the_generated_protocol` compiles one
exact snapshot and asserts authored sequential order, distinct parallel
branches, bounded completion, deterministic expression routing, CodeAct, and
LLM routing with `ScriptedLlm`. Separate generated-target tests prove an
in-flight ADK turn can be cancelled, the authored turn timeout is enforced,
and model errors become `target_turn_failed` protocol events. The Console's
**Run deterministic demo** action uses this exact generated target without an
Enterprise environment or provider credential; ordinary **Run** continues to
resolve the live binding.

## Sprint 8 — agent integrations and policy completeness

**Outcome:** models, tools, toolsets, skills, guardrails, hooks, realtime,
custom, and remote boundaries are represented honestly and enforced by target.

**Scope**

- [ ] S8.1 Complete provider-neutral generation, prompt, history, model-loop,
      retry, circuit-breaker, tool-dispatch, transfer, and guardrail policies.
- [ ] S8.2 Implement concrete/stateful/provider-native tools, toolsets,
      agent-as-tool, graph/node adapters, MCP requirements, and code tools.
- [ ] S8.3 Implement pinned skills, plugins/hooks, guardrails, retrieval, memory,
      artifacts, browser/devtools, sandbox, telemetry, and service requirements.
- [ ] S8.4 Implement first-class Realtime agent media requirements and explicit
      capability blockers per codec/provider/target.
- [ ] S8.5 Implement Custom as a versioned extension boundary and Remote as A2A
      or an explicit versioned adapter; never store function pointers or raw
      executable objects in the document.
- [x] S8.6 Generate a machine-readable target/sub-mode capability matrix from
      emitter and smoke-test evidence.

**Checked-in progress (2026-08-22):** Native generation now constructs OpenAI,
Gemini, and Anthropic models from runtime credential slots and emits the
supported prompt, history, generation, iteration, timeout, transfer,
confirmation, retry, circuit-breaker, and dispatch policies. Unsupported
skills, tools, guardrails, hooks, realtime, custom, remote, MCP, service, and
policy sub-modes fail with stable emitter blockers. `/target-capabilities`
publishes the emitter version, supported sub-modes, blockers, and test evidence.
S8.1–S8.5 remain open because their full integration surfaces are not yet
implemented.

**Automated acceptance**

- Every public agent policy and hook in the target architecture round-trips or
  is rejected with a stable version/target reason.
- Credentials remain binding requirements; golden generated bundles contain no
  secret values.
- Available tool and media sub-modes execute in target smoke tests; unavailable
  ones block generation.
- MCP command discovery is allowlisted and path-smuggling tests fail closed.

**Manual acceptance**

Run one tool-using guarded LLM agent and inspect its target capability report;
then choose an unsupported realtime combination and observe a precise blocker.

## Sprint 9 — declarative workflow graph core

**Outcome:** a canonical declarative workflow can express and execute ADK Graph
state, routing, parallelism, loops, subgraphs, and child runnables.

**Scope**

- [ ] S9.1 Implement typed state channels, reducers, input/output/private state,
      and merge policies.
- [ ] S9.2 Implement normal, conditional, dynamic-goto, fan-out/fan-in, loop,
      and terminal edges with reachability and cycle rules.
- [ ] S9.3 Implement parallel super-steps, retry/error branches, timeouts,
      subgraphs, and child runnable invocation.
- [ ] S9.4 Restore multi-workflow navigation, CRUD, copy/paste, inspector panels,
      and visual execution-order explanation.
- [ ] S9.5 Emit `adk_graph::GraphAgent` directly and run it through the common
      generated-target protocol.

**Checked-in progress (2026-08-22):** Canonical validation now rejects missing
terminals, unreachable nodes, ambiguous fan-in, incompatible reducers, and
recursive subgraphs. The native target directly builds published
`adk_graph::GraphAgent` state, agent/passthrough/action nodes, entry/direct/
conditional edges, fan-in deferral, interrupts, and graph limits. A
provider-free protocol test executes a real graph with an `adk-action` Set
node. Dynamic goto, parallel super-step evidence, subgraph execution, retry
branches, and the workflow authoring UI remain open, so no S9 scope item is
claimed complete.

**Automated acceptance**

- Every graph construct round-trips through save/reload and compiled emission.
- Provider-free tests assert state reduction, branch choice, fan-in, loop bound,
  timeout, error recovery, subgraph mapping, and cancellation.
- Invalid terminals, unreachable nodes, ambiguous fan-in, reducer mismatch, and
  recursive definitions fail before Run.

**Manual acceptance**

Compose and Run a workflow with a conditional branch, parallel step, reducer,
and subgraph; inspect ordered node/state events in the Console.

**Not in this sprint:** the 14 action integrations and durable checkpoints.

## Sprint 10 — workflow actions, durability, and functional workflows

**Outcome:** the full published ADK Graph workflow surface emits or blocks
accurately, including all actions and durable control features.

**Scope**

- [ ] S10.1 Canonically model and validate all 14 `adk-action` variants and every
      supported sub-mode; port proven v1 configuration panels where correct.
- [ ] S10.2 Implement retry/backoff, cache, interrupts, confirmations,
      checkpoints, resume, retention, delta, time travel, and stream modes.
- [ ] S10.3 Implement functional workflow source as a versioned custom-code
      boundary with sandbox and entitlement requirements.
- [ ] S10.4 Wire Timeline to real persisted runtime/checkpoint events instead of
      synthetic UI state.
- [ ] S10.5 Add explicit blockers for every published placeholder or unsupported
      target/action combination.

**Checked-in progress (2026-08-25):** All 14 canonical action variants still
round-trip and validate against published `adk-action` configuration. Native
generation supports the provider-free Trigger, Set, Transform, Switch, Loop,
Merge, and Wait modes. Network, code, database, filesystem, credential,
mapping, hook, retry, and precision-dependent modes fail closed with stable
capability codes. Generated graph interrupt gates now use an in-memory ADK Graph
checkpointer, accept an interrupt response, and resume the same pinned run. The
Timeline consumes ordered node/state runtime events and scrubs reconstructed
state snapshots. Durable checkpoint selection, time travel, functional code,
and complete action smoke coverage remain open.

**Automated acceptance**

- Golden round-trip and real config-deserialization tests cover all 14 actions.
- Provider-free smoke tests execute each available action/sub-mode.
- Interrupt/resume and checkpoint restore continue the same pinned session and
  snapshot.
- Time travel creates an auditable branch/view and never rewrites event history.
- Functional code cannot execute outside the selected sandbox policy.

**Manual acceptance**

Run an action workflow, interrupt it for confirmation, resume it, inspect the
checkpoint, and scrub the real event timeline.

## Sprint 11 — portable ADK-Rust teams

**Outcome:** teams are authored in Studio but compiled and executed by the
portable ADK-Rust `TeamSpec`, with no Studio-only team scheduler.

**Scope**

- [ ] S11.1 Implement team members as typed agent/workflow/team references with
      exact roles, inputs, outputs, state/artifact channels, and stable IDs.
- [ ] S11.2 Implement supervisor, delegation, sequential, parallel, router, and
      hybrid topologies through ADK-Rust team compilation.
- [ ] S11.3 Distinguish bounded call-and-return delegation from conversation
      handoff and enforce exact allowlists.
- [ ] S11.4 Implement depth, invocation, concurrency, deadline, cancellation,
      failure, context, memory, and merge policies.
- [ ] S11.5 Emit and run the same resolved `TeamSpec` locally and in generated
      native targets.

**Automated acceptance**

- Round-trip and provider-free tests cover every topology.
- Runtime events prove handoff transfer and delegation return are different.
- Budget, cycle, recursive definition, role incompatibility, deadline,
  cancellation, failure, and conflicting merge cases fail deterministically.
- Studio contains no independent team executor or generated alternative team
  scheduler.

**Manual acceptance**

Run three example architectures: supervisor with delegated specialists,
sequential workflow team, and parallel research team with deterministic merge.

**External dependency (verified 2026-08-22):** This workspace resolves
`adk-agent 2.0.0` from crates.io. That published source contains the existing
workflow agents but no `team` module, `TeamSpec`, or portable team compiler.
Sprint 11 therefore remains blocked at native lowering; Studio continues to
return `team_target_unsupported` and does not add an alternative scheduler.
Resume this sprint when the separate ADK-Rust team work is published and the
workspace deliberately selects that release.

## Sprint 12 — typed runtime bindings and session identity

**Outcome:** Run can resolve models, credentials, services, session, memory,
artifacts, and configuration without putting environment facts in a project or
requiring an Enterprise deployment.

**Scope**

- [ ] S12.1 Implement `RuntimeBindingSet`, stable slots, cardinality, typed
      constraints, coalescing, conflicts, and normalized fingerprints.
- [ ] S12.2 Implement local bindings and Enterprise vault references; runtime
      receives only scoped short-lived handles.
- [ ] S12.3 Implement complete `(app_name, user_id, session_id)` mapping,
      concurrency policy, TTL, retention, checkpoint, interrupt, and resume.
- [ ] S12.4 Add service adapters for session, memory, artifact, retrieval,
      checkpoint, MCP, sandbox, network, and non-secret configuration.
- [ ] S12.5 Persist the exact snapshot, target/build, entrypoint, binding,
      subject, and effective-policy fingerprints on every session.

**Checked-in progress (2026-08-22):** `RuntimeBindingSet` derives exact-one
slots from only the selected entrypoint manifest, locks each slot to its
requirement fingerprint, normalizes ordering, and rejects duplicate, missing,
extra, wrong-kind, incompatible, expired, and cross-workspace resolutions
before launch. Local environment and Enterprise workspace-vault sources are
typed and their values never enter descriptors or fingerprints. The host also
enforces the authored reject/queue/cancel-previous turn policy and pins complete
session identity. Enterprise currently injects decrypted vault material into
the isolated provider process because the published provider clients require
process credentials; scoped-handle redemption and the remaining service
adapters keep S12.2–S12.5 open.

**Automated acceptance**

- Missing, conflicting, wrong-kind, plaintext-secret, expired-handle, and
  cross-workspace bindings fail before process launch.
- Unrelated project requirements do not block an entrypoint.
- Credential rotation changes runtime resolution without changing the snapshot.
- Session reads cannot cross workspace, subject, entrypoint, or deployment
  boundaries.

**Manual acceptance**

Bind a local environment variable, then an Enterprise vault credential, to the
same snapshot and Run it without editing the project document.

## Sprint 13 — evaluations, runtime events, and observability

**Outcome:** Test, Run, and later Preview share durable evidence while remaining
distinct operations.

**Scope**

- [x] S13.1 Persist evaluation suites, suite versions, runs, baselines, and
      regression comparisons against project revision and binding fingerprint.
- [ ] S13.2 Support scripted, trajectory, similarity, rubric/judge, safety,
      hallucination, cost/latency, trace, human annotation, A/B, generated-case,
      and multi-turn criteria with honest credential requirements.
- [ ] S13.3 Persist one ordered event log for session lifecycle, content, model,
      tool, team, graph, state, interrupt, cost, and error events.
- [x] S13.4 Make SSE replay/live streaming and Timeline views consume that same
      event log.
- [ ] S13.5 Emit redacted ADK telemetry and cost data with correlation IDs from
      request through snapshot, build, session, and optional external receipts.

**Checked-in progress (2026-08-25):** Enterprise now has workspace-scoped
`studio_runtime_sessions` and append-only `studio_runtime_events` persistence.
The session record contains exact snapshot, target/build, entrypoint, binding,
subject, isolation, and effective-policy identity. The PostgreSQL event log is
authoritative for SSE replay, enforces monotonic per-session sequences, and
redacts content, tool arguments/results, state values, interrupt payloads, and
failure text unless payload capture is explicitly enabled. Canonical scripted
evaluation now executes the generated target, pins the project revision,
immutable suite version, snapshot, runner version, and binding fingerprint, and
persists terminal case evidence, regression comparisons, and append-only
baseline selections in workspace-scoped PostgreSQL tables. Live and judge modes
return an explicit binding requirement. Chat, Events, Debug, canvas execution
states, and Timeline now reduce the same ordered SSE event stream; safe node
lifecycle metadata remains replayable when payload capture is disabled.
Complete ADK evaluation criteria, inner graph/team event coverage, and
telemetry/cost correlation remain open.

**Automated acceptance**

- Scripted tests run provider-free; live/judge tests state exactly which binding
  is missing.
- An unrunnable case cannot be reported as passing or “no regression.”
- Disconnect/reconnect replays events in order without duplication.
- Payload capture defaults off; redaction tests cover prompts, headers,
  credentials, tool arguments, and generated logs.

**Manual acceptance**

Run a deterministic suite, save its baseline, introduce a regression, and view
the failing comparison alongside the separate live Run timeline.

## Sprint 14 — templates and reusable component packages

**Outcome:** templates and cross-project reuse are immutable, versioned,
checksum-locked resources rather than copied strings or mutable references.

**Scope**

- [x] S14.1 Define one versioned project-template format with provenance,
      capability, plan, binding, and migration metadata.
- [x] S14.2 Migrate real template implementations; label non-functional catalog
      entries as unavailable instead of pretending they deploy.
- [x] S14.3 Publish selected agents, workflows, teams, tools, and services as
      immutable component packages with exported IDs and versions.
- [x] S14.4 Extend snapshot resolution to exact package versions, transitive
      locks, checksums, access checks, and role compatibility.
- [x] S14.5 Clone a template into a new editable project revision without a live
      reference to the template source.

**Checked-in progress (2026-08-25):** `ProjectTemplatePackage` is the canonical
checksum-locked format and carries provenance, capability, plan, binding, and
migration metadata. The user-facing catalog contains eight verified OpenAI
projects: two simple, three intermediate, and three advanced. They range from
single assistants to sequential and looping workflows, parallel research, and
routed support/release/incident teams. Every catalog entry resolves to a native
execution snapshot and emits native Rust source. `GET /api/v1/studio/templates` returns exact package
versions and `POST /api/v1/studio/templates/{id}/clone` requires that version,
remaps every project-owned identity, and creates revision 1 in the caller's
workspace. Component-package publication and package-registry resolution use
the same workspace-scoped canonical revision boundary.

**Additional checked-in progress (2026-08-23):** the canonical API can now
publish agent, workflow, or team roots as immutable, workspace-scoped component
package versions. Publication retains only the reachable runnable/tool/service
closure and rejects overwriting an existing version. Snapshot creation, Simple
Run, and scripted evaluation resolve exact package pins and embed the resolved
definitions so the generated target runs without consulting the project or
package stores. Lock evidence includes the package release ID and checksum.
Resolution tests cover a newer version not changing an existing pin, successful
transitive resolution, checksum/dependency mismatch, denied and revoked access,
role incompatibility, cycles, workspace isolation, and a real provider-free
generated-target turn. Tools and services are independently exportable roots;
their release, export, package checksum, and source checksum are retained as
non-runnable dependency-lock resources. Install and upgrade operations append
project revisions, so older revisions and snapshots retain their original
pins. The registry separates immutable records from mutable allowed, yanked,
denied, and revoked policy. Workspace scope is the visibility boundary. A
disposable PostgreSQL migration test proves cross-workspace isolation, access
policy persistence, immutable revision behavior, and restricted grants.

**Automated acceptance**

- Opening a template produces the documented runnable topology and a new
  project identity.
- A package consumer builds from its snapshot with project/package stores
  unavailable.
- Mutable ranges, checksum mismatches, revoked access, cycles, and incompatible
  runnable roles fail resolution.
- Publishing one component exposes only its reachable dependency closure.

**Manual acceptance**

Publish an agent component, consume its pinned version in another project,
create a newer package version, and prove the original consumer does not change.

## Sprint 15 — progressive pipelines and build executors

**Outcome:** Simple, Platform, Governed, and External are editable defaults over
the same snapshot—not separate project formats or a mandatory linear pipeline.

**Scope**

- [x] S15.1 Persist audited `PipelineStrategy` metadata with optimistic
      `pipeline_revision` and per-operation authorized overrides.
- [x] S15.2 Add the Advanced pipeline UI without changing the default
      `Save -> Run` experience.
- [x] S15.3 Implement managed-definition packaging and native Rust local and
      ephemeral Enterprise worker contracts.
- [x] S15.4 Produce source/output artifacts, checksums, redacted logs, toolchain
      identity, dependency lock, SBOM, provenance, and protocol smoke evidence.
- [x] S15.5 Implement external source/snapshot export and external-build
      registration with challenge, checksum, signature, provenance, and
      conformance verification.
- [x] S15.6 Permit independent emitter, build executor, run location, and
      deployment controller choices.

`adk-studio-next::pipeline` now owns the versioned typed strategy, independent
operation overrides, deterministic artifact manifests, CycloneDX SBOM shape,
provenance, redaction, worker request/result, and Ed25519 external verification
contract. The API persists strategies optimistically and audits their updates;
builds and one-time external challenges are workspace-scoped in PostgreSQL.
Local builds launch the same `--studio-pipeline-build-worker` process boundary
available to an ephemeral Enterprise task. Its environment is allowlisted and
the request carries artifact IDs/checksums rather than credentials. Managed
targets emit definitions without Cargo; native targets include source,
`Cargo.lock`, binary output, toolchain identity, checksums, SBOM, redacted logs,
and a provider-free generated-target protocol smoke result. Production
Enterprise requests are dispatched to the scale-to-zero ECS builder through a
dedicated EFS access point. Build polling reconciles the atomic outcome,
persists the verified artifact, and deletes transport files; no API request
reports a queued or building target as successful.

The existing Studio Next canvas and shell are unchanged. **Advanced pipeline**
is an additive dialog in the existing top bar; Simple remains the default and
the ordinary Save → Run path does not require opening it. See
`pipeline-build-contract.md` for API and external CI details.

**Automated acceptance**

- Changing a strategy or per-operation executor leaves the executable snapshot
  checksum unchanged.
- Local, Enterprise, and external fixtures verify the same snapshot and protocol
  contract.
- An unsigned, mismatched, unprovenanced, or non-conformant external artifact is
  usable only as explicitly unverified output and never becomes a verified
  Enterprise build.
- Platform workers have no production database or tenant-vault credentials.
- A Simple project still reaches Run without opening Advanced pipeline.

**Manual acceptance**

Run locally, export the identical snapshot to a sample CI job, register its
verified result, then switch the project's default back to local without a
schema migration.

## Sprint 16 — Enterprise Preview

**Outcome:** Enterprise Preview runs the same snapshot target proven locally,
with platform bindings, quotas, sandboxing, and replayable events.

**Scope**

- [x] S16.1 Implement preview-session creation from a successful snapshot target
      without requiring a durable release.
- [x] S16.2 Resolve an optional preview environment profile into typed runtime
      bindings and effective policy.
- [x] S16.3 Start managed targets through `adk-managed` and native targets
      through a sandbox execution worker.
- [x] S16.4 Implement turns, SSE replay, stop, cancel, interrupt response,
      resume, state inspection, expiry, and cleanup.
- [x] S16.5 Enforce `AgentSessions`, target capabilities, workspace policy,
      quotas, cost ceilings, and credential-handle scope at the API boundary.

**Automated acceptance**

- Local Run and Enterprise Preview report the same snapshot checksum,
  compatible artifact checksum, and entrypoint manifest checksum.
- Cross-workspace build, binding, session, state, and event access is rejected.
- Delayed worker start, worker failure, cancellation, and expiry produce real
  terminal states and audit events.
- Preview never creates a release, agent version, or environment deployment as
  a side effect.

**Manual acceptance**

Take the Sprint 15 locally tested snapshot, bind an Enterprise credential,
start Preview, complete a turn, reconnect to replay events, and cancel it.

**Proof recorded 2026-08-23:** the generated native-target E2E observes a
persisted delayed `starting` reservation, exact snapshot/build/manifest
identity, workspace rejection for session/state/events, replayable SSE,
provider-free cancellation, worker-admission failure, expiry cleanup, and
snapshot-pin release. Native builds now use checksum-specific Cargo package
names, so concurrent snapshots cannot copy one another's executable. Managed
workers construct `DefaultManagedAgentRuntime` from the locked definition, and
the Enterprise adapter enforces plan target/environment capabilities, quotas,
budget ceilings, and scoped credential descriptors before launch. All 50 SQLx
migrations applied to clean PostgreSQL 17; full workspace format, strict
Clippy, tests, 109 Studio UI tests/type/theme/build checks, Console lint/build,
and 10-locale parity passed. Docker-backed ignored integration suites remain
explicit release gates when the daemon is available.

## Sprint 17 — durable release and health-gated deployment

**Outcome:** a proven snapshot can be published without regeneration and
deployed manually as an immutable Enterprise agent version.

**Scope**

- [x] S17.1 Add immutable release records that point to an existing snapshot and
      store version, provenance, gate evidence, warnings/acknowledgements, and
      author.
- [x] S17.2 Promote compatible pre-release builds to the release without
      changing artifact content.
- [x] S17.3 Create or resolve stable Enterprise registry identity by workspace,
      project, and entrypoint; create immutable agent versions.
- [x] S17.4 Implement typed `DeploymentBindingSet`, validation-only API, pending
      deployment revision, worker activation, and health gate.
- [x] S17.5 Make only a healthy target active and preserve the previous active
      deployment for later rollback.
- [x] S17.6 Enforce registry, artifact, environment, target, and deployment
      entitlements server-side.

**Automated acceptance**

- Publishing a successful Simple Run preserves snapshot and compatible artifact
  checksums.
- Release retries are idempotent; the same version cannot point to different
  content.
- Deployment creates real registry/version/deployment rows and waits for health.
- Failed health leaves the previous version active.
- Two-workspace isolation and append-only audit tests cover every mutation.

**Manual acceptance**

Promote the Sprint 16 previewed snapshot to a release, deploy it to Development,
invoke its Enterprise session, and inspect its registry/version/deployment IDs.

**Implementation proof 2026-08-23:** release publication reuses the exact
snapshot and persisted build artifact, promotes compatible verified builds, and
enforces idempotent immutable semantic versions. Deployment validation builds a
typed secret-free binding set without decrypting credentials. The Enterprise
transaction resolves stable registry identity, appends an immutable agent
version and pending deployment revision, starts the real native/managed target,
and changes the active revision only after the generated-target health
handshake. Failed health preserves the prior active revision. See
`release-deployment-contract.md`.

## Sprint 18 — activations, ingress, promotion, rollback, and external deploy

**Outcome:** entrypoints can be safely exposed and moved through environments,
or deployed by a developer-owned controller with verifiable evidence.

**Scope**

- [x] S18.1 Implement manual, API, webhook, schedule, event, file-watch, and
      realtime activations with stable IDs and content mapping.
- [x] S18.2 Implement typed ingress for HTTP/SSE/WebSocket, A2A, ACP, AWP, and
      generated-target protocol exposure, including auth class and version
      negotiation.
- [x] S18.3 Validate routes, certificates, origins/networks, limits, tenancy,
      retries/deduplication, callbacks, and protocol-specific bindings before
      deployment.
- [x] S18.4 Implement promotion with full destination revalidation and rollback
      to the complete prior deployment/binding/policy fingerprint.
- [x] S18.5 Implement export-only external deployment and optional verified
      external receipts; never trust browser callbacks or an unverified URL.
- [x] S18.6 Implement environment governance as destination-specific gates that
      do not block local Run.

**Automated acceptance**

- Every activation round-trips and either executes or blocks accurately by
  target.
- Missing verification secret, route collision, incompatible protocol version,
  invalid auth, and cross-workspace binding fail before activation.
- Promotion preserves artifact/snapshot identity where compatible and creates a
  target-specific build from the identical snapshot where required.
- Rollback restores the exact prior artifact, bindings, ingress, and effective
  policy without deleting history.
- Forged or mismatched external deployment receipts are rejected.

**Manual acceptance**

Deploy an API entrypoint to Development, promote it to Staging, invoke it,
rollback, and verify the former deployment is active again. Separately export a
snapshot for an external controller and register a signed test receipt.

**Implementation proof 2026-08-23:** deployment binding sets now round-trip all
activation and ingress kinds, validate protocol/auth/certificate/network/route
policy before reservation, and execute Manual/API while returning stable
gateway-unavailable blockers for transports not supplied by the selected
target. Promotion enforces environment order and repeats destination checks;
rollback appends the exact earlier artifact/binding/policy fingerprint. External
handoff uses one-time Ed25519 challenges and atomically stores verified
receipts. Route-level tests cover invocation, promotion, rollback, forgery, and
replay.

## Sprint 19 — production hardening, migration, and cutover

**Outcome:** the canonical Studio replaces both old implementations only after
all architecture gates pass with real artifacts and runtime evidence.

**Scope**

- [ ] S19.1 Run the complete target-architecture capability matrix and all
      Simple, External, and Governed E2E paths.
- [ ] S19.2 Perform an explicit workspace-isolation, authorization, entitlement,
      vault, sandbox, artifact, ingress, audit, and log-redaction security pass.
- [x] S19.3 Migrate projects workspace by workspace using Sprint 2 reports,
      preserving source snapshots and providing read-only rollback copies.
- [x] S19.4 Serve the canonical UI at `/studio/` behind a tenant feature flag and
      point the Console Builder at it.
- [x] S19.5 Verify the production image contains the canonical UI and runtime but
      no Cargo toolchain or duplicate `studio-next` service path.
- [ ] S19.6 Remove `/studio-next`, its duplicate schema/runtime/UI, and obsolete
      compatibility aliases only after telemetry and support checks pass.
- [x] S19.7 Update maintained implementation documentation from checked-in
      behavior and retain the architecture/sprint documents as historical design
      evidence, not production claims.

**Production-image proof 2026-08-23:** the pinned three-stage Docker build
produced `adk-enterprise:sprint19-test`. Container-filesystem inspection found
the canonical UI, Console, and `/app/adk-ep`; rejected Cargo, rustc, and a
separate `studio-next` service binary; and confirmed the non-root user and exact
`/app/adk-ep` entrypoint. The resulting local image was 44,756,490 bytes.

**Automated acceptance**

- All 18 cutover gates in the target architecture pass in CI.
- Full workspace Clippy/tests, UI builds, real generated-project compile tests,
  protocol conformance, disposable database integration, and browser E2E pass.
- Feature-flagged old and new routes cannot read or mutate another workspace.
- Migration is restartable/idempotent and produces per-project success/blocker
  reports without deleting source data.
- A production-container inspection proves no runtime Cargo dependency and no
  stale Studio bundle.

**Manual acceptance**

1. Migrate a disposable copy of a real workspace.
2. Complete `create agent -> Run` without Advanced pipeline.
3. Complete the External CI verification path.
4. Complete the governed release, Preview, deployment, promotion, and rollback
   path.
5. Disable and re-enable the feature flag to prove the operational rollback
   boundary before removing old code.

## 3. Release train checkpoints

These checkpoints prevent a long implementation effort from becoming
untestable until the end:

| Checkpoint | Sprints included | Product decision enabled |
| --- | --- | --- |
| A — trustworthy contracts | 0–3 | Approve canonical schema and migration safety |
| B — simple working Studio | 4–6 | Test whether the restored `Save -> Run` experience is genuinely simpler than v1 |
| C — composition completeness | 7–13 | Validate agents, workflows, teams, bindings, tests, and runtime evidence independently |
| D — developer pipeline choice | 14–16 | Validate packages, local/platform/external builds, and Enterprise Preview without deployment lock-in |
| E — production lifecycle | 17–18 | Validate durable release, deployment, ingress, promotion, rollback, and external receipts |
| F — replacement | 19 | Authorize production cutover and removal of duplicate Studio implementations |

No checkpoint authorizes skipping later security or isolation requirements. It
only creates a stable product slice that developers and reviewers can test while
the following capabilities are still being built.
