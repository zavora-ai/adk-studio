# studio-next — Design

> **Superseded:** the product model and implementation plan in this document are
> retained as historical context only. The recovery design is
> [ADK Studio target architecture](target-architecture.md). In particular, a
> project is no longer defined as a team, and deploy/run/publish are release-backed
> operations rather than generated responses.

Addresses `requirements.md`; requirement numbers are cited per component.

## Open questions, resolved

**Ships beside, not instead.** New crate `adk-studio-next`, UI at
`/studio-next/`, API at `/studio-next/api`, behind the same
`require_embedded_console` guard as `/studio/`. Both run at once; the old surface
is retired only once §9.1 parity is demonstrated. *(Req 9.1)*

**A template carries both.** One format: a project (team + workflows) *plus*
catalog metadata (vertical, maturity, risk, required capabilities, required
credentials, plan tier). The 197 DB rows are metadata-only and become
`stub: true` — browsable, not deployable, and marked so. The 26 TS templates gain
metadata. *(Req 1.4)*

**`discover_tools` is gated.** Carried over behind an explicit allowlist rather
than accepting an arbitrary command.

**Developer-role vault keys: out of scope.** Existing behaviour preserved.

---

## 1. Data model — `adk-studio-next/src/schema/`

The one structural change everything else needs *(Req 3.1–3.6)*:

```rust
pub struct ProjectSchema {
    pub id: Uuid,
    pub version: String,          // "3.0"
    pub name: String,
    pub runtime: RuntimeTarget,                      // Req 2.1
    pub team: TeamSchema,                            // Req 3.1
    pub workflows: HashMap<String, WorkflowSchema>,  // was: one `workflow`
    pub services: ProjectServices,                   // Req 5.1
    pub cases: Vec<EvalCase>,                        // Req 6.1
    pub settings: ProjectSettings,
}

pub enum RuntimeTarget { Managed, Graph }            // Req 2.1–2.4

pub struct TeamSchema {
    pub label: String,
    pub members: Vec<TeamMember>,     // each references a workflow key
    pub edges: Vec<TeamEdge>,         // Req 3.2 — the mode lives here
    pub swarms: Vec<Swarm>,           // Req 3.6
    pub execution: ToolExecutionStrategy,
    pub max_depth: u8,
    pub shared_guardrails: bool,
}

pub struct TeamEdge { pub from: String, pub to: String, pub mode: Reach }
pub enum Reach { Delegate, Handoff }   // NOT Compose — see below

pub struct ProjectServices {
    pub artifact: ArtifactBackend,     // None | InMemory | File | Platform
    pub rag: Option<RagService>,       // store + RagConfig
    pub memory: MemoryBackend,
    pub telemetry: Option<TelemetryConfig>,
}
```

`Reach` deliberately omits composition. Composition is a *node* inside a workflow
(`SubgraphNode`), never a team edge — which makes "a coordinator elects a
compile-time composition" unexpressible rather than merely warned about. *(Req 4.4)*

**Migration:** a v2 project (`workflow` singular) loads as a team of one with
`workflows: {"main": …}` and `runtime: Graph`. Lossless, one-way.

## 2. Runtime target — `runtime.rs`

Chosen from a plain-language question; the words "graph" and "managed" do not
appear in it. *(Req 2.1)*

`map_to_managed(&ProjectSchema) -> Result<ManagedAgentDef, Vec<Obstacle>>` returns
**every** obstacle, not the first. `ManagedAgentDef` has no sub-agents and no
graph, so each extra agent node, branch, loop, and subgraph is named
individually. *(Req 2.4)*

`Managed` never reads `RUNTIME_BUILDS_ENABLED` and never spawns Cargo, so Build
and Run work in the hosted product. `Graph` reads the flag and reports the
constraint where the target is chosen. *(Req 2.2, 2.3)*

## 3. Two planes — `ui/src/planes/`

| | Team plane | Workflow plane |
| --- | --- | --- |
| Nodes | coordinator, member, swarm | 14 action types, agents, subgraph, remote |
| Edge means | *may delegate at run time* | data flow |
| Edge style | dotted | solid |
| Palette | roles, workflows, groups, registry | full node catalog |
| Composition | — | drop a workflow as a subgraph |

One `Scope` context drives palette, canvas, band, and inspector; changing scope
resets the palette filter and search. *(Req 3.3)*

Navigation is a single `navigate(scope)` with a history stack. The prototype
proved the failure mode: five ad-hoc call sites is exactly how the palette gets
left stale. *(Req 3.4)*

`composable(scope)` excludes self and ancestors. *(Req 3.5)* Team-plane edge
creation asks Delegate or Handoff and writes it to the edge. *(Req 3.2)*

## 4. Checks — `src/check/`

One `Vec<Finding>` from pure functions over the schema, each carrying a code, the
node or edge it belongs to, and a message that names the reason:

| Code | Detects | Req |
| --- | --- | --- |
| `channel_mismatch` | subgraph port naming an undeclared channel | 4.1 |
| `service_unmet` | tool needing an unconfigured project service | 4.2 |
| `member_unreachable` | member with no incoming team edge | 4.3 |
| `handoff_escape` | delegated member that hands off onward | 4.3 |
| `runtime_obstacle` | construct the chosen runtime cannot express | 2.4 |

Findings render in three places from one source — node marker, inspector section,
counted chip. Never a modal.

## 5. Services → codegen — `src/codegen/services.rs`

Fixes an inherited defect: `generate_runner_builder` documents Requirement 1.2
(`.artifact_service()`) and never emits it, so `LoadArtifactsTool` compiles and
then fails with *ArtifactService not available*. *(Req 5.2)*

`ProjectServices` maps to builder calls, and a project whose nodes need a `None`
service fails `service_unmet` before it can be built. Retrieval splits:
`RagPipeline` ingestion is project-level, `RagTool` is an agent attachment.
*(Req 5.3)*

## 6. Verification — `src/eval/` + `ui/src/tests/`

Cases are `adk_eval::EvalCase` with `EvaluationCriteria`; runs use
`adk_managed::testing::ScriptedLlm`, so no provider key and no cost. *(Req 6.1)*

Of the four criteria, `tool_trajectory_score` and `response_similarity` compute
locally; `semantic_match_score` and `rubric_quality_score` need a judge and are
reported as needing a model rather than given a number. *(Req 6.2)*

Trajectory compares the scripted turn's **calls** against expected calls.
Capability is a separate question: an expectation naming a tool the agent cannot
reach is `unrunnable`, not failed, and a run containing one is never summarised as
"no regressions". *(Req 6.4)*

`Baseline` + `Regression` from `adk_eval::baseline`; `junit_reporter` for the CI
gate. *(Req 6.3, 6.5)*

## 7. Guide — `ui/src/guide/`

Each step is `{ id, title, detail, done: fn(&Project) -> bool, open }`. No
`duration` and no timer — the inherited `WalkthroughModal` filled its bar on a
clock, so it completed whether anything was built or not. Docked, not modal;
optional steps excluded from the count. *(Req 7.1–7.3)*

## 8. Metering — `src/metering.rs`

Pre-run figures are **ceilings**: input derived from instruction text, tool
schemas, and per-call overhead; output bounded by `max_tokens` rather than
guessed. `price(model)` returns `Option`, and the UI renders an em dash on `None`
— the inherited `$1/$3 per million` fallback invents a rate for every unlisted
model and bills local Ollama as paid. Remote calls are excluded and said to be.
*(Req 8.1)*

## 9. Publish — `ui/src/publish/`

Four destinations, not one URL field: export, reusable node, template, deploy.
Deploy uses the existing `/deployments` promote / rollback / history. A project
that cannot deploy says why first. *(Req 8.2–8.4)*

## 10. Error handling

Design-time faults are `Finding`s and never block editing. Runtime faults surface
where the action was taken. Nothing decidable from the schema may fail first at
run time — that rule is why §4 exists.

## 11. Testing

| Layer | Approach |
| --- | --- |
| Schema | serde round-trip; v2 → v3 migration |
| Checks | table-driven, one case per code plus a clean case |
| Codegen | generate a real project and `cargo check` it — string assertions have previously passed against a program that did not compile |
| Runtime mapping | every obstacle enumerated, not only the first |
| Eval | scripted-double runs are deterministic and asserted exactly |
| UI | jsdom for logic — scope changes, palette swaps, history, guide predicates |
| Parity | the `inventory.md` keep-list exercised against studio-next |
| Theme | scan for any colour defined only inside a media or `[data-theme]` block |
| i18n | all 10 catalogs carry new keys |

---

## 12. Project creation — one screen — `ui/src/Start.tsx`

*(Req 1.1–1.9)*

Creation was three screens: a runtime question, then a path question, then a
separate template page. It becomes one, because the runtime question was
redundant — `plan_managed` already rejects a team, a second reachable workflow,
and every branch/loop/merge/wait, so "one agent with tools" **is** managed and
the rest **are** graph.

One enum is the single source of truth, in Rust, mirrored in TypeScript:

```rust
pub enum Start { Agent, Workflow, Describe, Template, BlankTeam, TeamFrom }
```

Each start fixes three things, which is what keeps the six distinct rather than
two of them producing the same project:

| Start | Runtime | Shape | Opens on |
| --- | --- | --- | --- |
| `Agent` | managed | team of one · START → trigger → agent → END | workflow |
| `Workflow` | graph | same, connected | workflow |
| `Describe` | graph | drafted, as a proposal | workflow |
| `Template` | the template's | the template's | the template's |
| `BlankTeam` | graph | coordinator + one member | **team** |
| `TeamFrom` | graph | coordinator + one member per chosen workflow | **team** |

`Agent` and `Workflow` differ by runtime; `Workflow` and `BlankTeam` differ by
plane and by whether a coordinator exists. Nothing is a duplicate.

```rust
impl ProjectSchema {
    /// The project a start produces, and the plane to open it on.
    pub fn for_start(name: &str, start: Start, sources: &[WorkflowRef]) -> Result<(Self, Scope), _>
}
```

**One creation endpoint.** `POST /project/new` takes `{ name, start, sources? }`
and returns the project plus its opening scope. `sources` is populated only for
`TeamFrom`. `POST /templates/{id}/open` additionally accepts the name, so a
template-started project is named like any other *(Req 1.4)*.

**Composing from existing workflows** *(Req 1.6)*: each source is loaded from the
store, its `WorkflowSchema` copied under a fresh key (suffixed on collision), and
one `TeamMember` created per copy with a `Delegate` edge from the coordinator.
Copied, not referenced — a reference across projects is a Remote node, and those
do not yet compile to anything.

**Studio lands here, always** *(Req 1.9)*. The last project id is kept only to
mark it in the saved list, never to reopen it — a returning user sees the six
ways to start, with one click back into recent work. `File ▸ New project` and
`File ▸ Open project…` both resolve to this screen, which had two dead menu
items behind it until now. Scope restore still applies *within* a project.

**The UI is one component.** Six cards over a required name field. `Template` and
`TeamFrom` expand a list **under the grid** rather than navigating *(Req 1.1)*;
`Templates.tsx` becomes an embedded panel instead of a page. Create is disabled
until a name is present and a start is chosen, and a name already used in the
workspace is refused before anything is created *(Req 1.4)*.

## 13. Persistence and mounting — `src/store.rs`

*(Req 10.1–10.5)*

`Studio` held one `RwLock<Option<ProjectSchema>>` for the whole process. Mounted
in a multi-tenant server that is a data-loss bug, not just a limitation, so the
slot goes rather than being keyed by workspace.

```rust
pub struct WorkspaceScope(Uuid);          // mirrors adk-studio's; local() == Uuid::nil()

#[async_trait]
pub trait ProjectStore: Send + Sync {
    async fn list(&self, ws: WorkspaceScope) -> Result<Vec<ProjectSummary>, StoreError>;
    async fn load(&self, ws: WorkspaceScope, id: Uuid) -> Result<ProjectSchema, StoreError>;
    async fn create(&self, ws: WorkspaceScope, by: Uuid, p: &ProjectSchema) -> Result<Uuid, StoreError>;
    async fn save(&self, ws: WorkspaceScope, id: Uuid, p: &ProjectSchema) -> Result<(), StoreError>;
    async fn delete(&self, ws: WorkspaceScope, id: Uuid) -> Result<(), StoreError>;
}
```

`ProjectSummary` carries the workflow list, so Req 1.6's picker needs one call.

Two implementations, and studio-next depends on no database:

| Impl | Where | Used by |
| --- | --- | --- |
| `MemoryStore` | `adk-studio-next/src/store.rs` | the standalone binary and every test *(Req 10.5)* |
| `PgProjectStore` | `ep-api`, over the existing `PgStudioRepo` | the platform *(Req 10.1)* |

`ep-api` gains `adk-studio-next` as a path dependency exactly as it already has
`adk-studio`. `schema JSONB` holds `serde_json::to_value(&ProjectSchema)` —
lossless today; AML migrates into the column later, gated on its round-trip
property test, without redoing this work.

**Every handler becomes project-scoped.** The ten call sites of `current(&s)`
funnel through one helper, which becomes a store load:

```rust
async fn current(s: &Shared, ws: WorkspaceScope, id: Uuid) -> Result<ProjectSchema, ApiError>
```

Handlers gain a `WorkspaceScope` extension and `Query<ProjectRef>`. Routes:
`GET /projects`, `POST /project/new`, `GET|PUT|DELETE /project?project={id}`, and
the existing analysis endpoints all taking `?project={id}`.

**Mounting.** `/studio-next/api` nests in `ep-api` under the same layer stack that
guards `/studio/api` — auth, audit, entitlement (`enforce_studio`), RBAC,
rate-limit, then scope injection innermost *(Req 10.4)*. Scope injection rejects
a request with no `TenantContext` rather than falling back to a shared scope.

**Error handling.** `UNIQUE (workspace_id, name)` surfaces as 409 naming the
conflict *(Req 1.4)*. A project id from another workspace is `404`, not `403` —
RLS plus the `workspace_id` predicate mean it is genuinely not found.

### Limitations, and what they mean for v2

**Two Studios, two backends.** `adk-studio` keeps its per-workspace filesystem
(`StudioState::new(projects_root())`); studio-next uses Postgres. So a v2 project
is not in studio-next's list and a v3 project is not in v2's. That is a
consequence of shipping beside rather than replacing *(Req 9.1)*, and it is
acceptable only because the crossing is explicit: `POST /project/import` already
migrates a v1/v2 project to v3 via `migrate.rs`. `PgStudioRepo`'s own comment
calls itself the replacement for adk-studio's FileStorage — that replacement is
now realised, for v3 only.

**Consequences to hold to:**

- **Req 1.6 lists v3 projects only.** "Team from existing workflows" reads
  `studio_projects`. A v2 project must be imported before its workflows appear,
  and the empty state says so rather than implying the workspace is empty.
- **The name space is not shared.** `UNIQUE (workspace_id, name)` constrains v3
  projects only; a v2 project of the same name is untouched and invisible. Two
  projects called `triage` can exist, one per Studio.
- **v2 is not migrated in bulk.** No background job walks `projects_root()`. If
  v2 is to be retired, that migration is its own piece of work with its own
  spec — attempting it here would couple this change to v2's retirement.
- **Nothing writes to v2 from here.** studio-next never touches
  `projects_root()`, so v2 cannot be corrupted by this work regardless of how the
  storage decision lands later.

**Deliberately not solved.** Two tabs editing one project still last-write-wins;
`updated_at` exists to add optimistic concurrency when that is worth doing.

---

## 14. Making the generated project run

*(Req 8.5–8.7)*

The generated `main` ended:

```rust
let runner = Runner::builder()…build()?;
let _ = runner;
Ok(())
```

It constructed the coordinator, every member's `GraphAgent`, every compiled
graph — and then dropped the `Runner` and returned. So a deploy spawned the
binary, the binary exited 0, and the supervisor recorded a clean exit. Nothing
served, and nothing reported an error. Everything else in the deployment chain
is an improvement to a pipeline whose output stopped immediately, which is why
this comes first.

**The line protocol already exists.** `adk-studio/src/server/sse.rs` and
`handlers.rs` read a child process's stdout and parse four prefixes:

| Line | Meaning |
| --- | --- |
| `CHUNK:<json>` | text so far, for streaming |
| `THINKING:<json>` | a thinking part |
| `TRACE:<json>` | one serialised event |
| `RESPONSE:<json>` | the final reply |

v2's codegen emits exactly this, and the platform parses exactly this. So the
serving loop is *ported*, not designed: a turn arrives on stdin, the runner
streams, and each event is written as one of those lines. `run_agent_binary`
supplies `PORT`, `ADK_AGENT_ID` and `ADK_PLATFORM_URL`, which the loop does not
need yet — a stdin turn is what the platform drives today.

**Provider.** `RuntimeTarget` says *where* a project runs; it never said *who*
it calls. `ProjectSchema` gains a `provider`, defaulting to Gemini so existing
projects are unchanged, and codegen constructs that provider's client and reads
that provider's key:

| Provider | Client | Key |
| --- | --- | --- |
| `gemini` | `GeminiModel::new` | `GEMINI_API_KEY` / `GOOGLE_API_KEY` |
| `openai` | `OpenAIClient` | `OPENAI_API_KEY` |
| `anthropic` | `AnthropicClient` | `ANTHROPIC_API_KEY` |

The model name stays per agent, because a project may reasonably mix a small
model and a large one from the same provider.

**What stays free.** Verification still runs on `ScriptedLlm`, so cases cost
nothing and need no key. Only a real turn needs one, and a missing key fails at
startup naming the variable rather than midway through a turn.

**What running actually exposed.** Three defects survived a green compile suite,
because compiling is not running:

| Defect | Why the suite missed it |
| --- | --- |
| No `add_edge(START, …)`, so the graph refused to run | `compile()` succeeds; the entry check fires on the first turn |
| `adk-model` gates each provider behind a feature | all seven cases used the default provider |
| `AnthropicConfig` is not re-exported at the crate root | same — no case built Anthropic |

The first is the one worth remembering: the code was correct Rust, built cleanly,
and could not execute. `tests/run.rs` is the answer — it builds a project, feeds
it a turn, and asserts the protocol lines come back.

A `Provider` case per provider now exists in `tests/compile.rs`, because a suite
that only ever exercises the default is not covering the choice at all.
