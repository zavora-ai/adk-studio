# studio-next — Requirements

> **Superseded:** these requirements record the design that produced the current
> `studio-next` prototype. They are not the requirements for the recovered Studio.
> The active proposal is [ADK Studio target architecture](target-architecture.md),
> which makes agents, workflows, and teams first-class project components.

Scope: a fresh Studio app that carries the prototype's model into working
software, end to end — first run, project creation, authoring, verification,
and deployment. Built beside the existing `adk-studio` so neither blocks the
other, reusing the proven codegen and node panels per `inventory.md`.

Terms used exactly: a **project** is a *team*; a team holds **workflows**; a
workflow holds **nodes**. A team of one is a workflow and runs standalone.

---

## 1. First run and project creation

Revised: creation was two screens plus a third for templates. It is now one.

**1.1** As a new user opening Studio with no project, I see **one** New project
screen that asks for a name and offers every way to start — no preliminary
question, no second step.
*Accepts:* the name field and all six starts are on one page. A start that needs
a list expands it **in place**; nothing navigates away.

**1.2** The six starts are **one agent with tools**, **a multi-step workflow**,
**describe your workflow**, **start from a template**, **starter agent team**,
and **a team from saved projects**.
*Accepts:* each says in one line what it produces. None leads to a canvas with no
way in.

**1.3** As a user, I never answer a separate runtime question — the start I pick
determines it.
*Accepts:* "one agent with tools" targets managed; the other five target graph; a
template carries its own. The words "graph" and "managed" still never appear.

**1.4** As a user, I name the project on this screen.
*Accepts:* a name is required before any start proceeds; the guide's "name the
project" step is already satisfied when the canvas opens; a name already used in
this workspace is refused with that reason *before* anything is created.

**1.5** As a user choosing **a template**, I browse eight runnable choices by
complexity: two simple, three intermediate, and three advanced. Each choice
states its exact agent count, use case, and required credential or service.
*Accepts:* the catalog appears under the choice; picking one clones an editable
canonical project that builds immediately. Inference requires the listed
provider credential.

**1.6** As a user choosing **a team from saved projects**, I pick from canonical
projects in this workspace. Their agents are copied into a new team and a routing
coordinator is created for the selected projects.
*Accepts:* each row names its source project. Legacy projects are hidden with an
explanation because they must be migrated before canonical composition. With no
eligible saved projects the choice explains that rather than showing an empty
list.

**1.7** As a user choosing **describe your workflow**, I type the outcome and
Studio creates an editable Planner → Worker → Reviewer sequence grounded in that
brief.
*Accepts:* an empty brief is rejected before creation; the resulting canonical
project can Build and Run.

**1.8** As a user choosing **starter agent team**, I get a coordinator plus
billing, technical, account, and general support specialists.
*Accepts:* the five-agent routed team is connected, editable, and runnable; it
does not open as an empty canvas.

**1.9** As a returning user, Studio opens on the **New project** screen every
time, and returning to what I was working on is one click.
*Accepts:* an open project is never reopened automatically; the last one worked
on is marked in the saved list. Once a project *is* open, its plane is restored.
Revised from "opens where I left off": reopening the last project dropped people
back inside work they may have finished, and made starting something new the
harder of the two actions. `File ▸ New project` and `File ▸ Open project…` both
return here — this screen is also the open dialog.

**Edge cases to resolve in design:** a name that collides in the workspace; a
workspace with no saved projects; a template whose capability the deployment
lacks; a describe prompt that yields nothing usable; a project that fails to
load; two tabs editing one project.

---

## 2. Runtime target

**2.1** As a user, the runtime follows from the start I chose on the New project
screen (Req 1.3); it is never a separate question.
*Accepts:* the words "graph" and "managed" never appear in the choice, and the
runtime is visible and changeable later in project settings.

**2.2** As a user targeting the **managed** runtime, Build and Run work in the
hosted product.
*Accepts:* no dependency on a Cargo toolchain; the project serialises to
`ManagedAgentDef`.

**2.3** As a user targeting the **graph** runtime in a deployment without a
toolchain, I am told at design time, not at deploy time.
*Accepts:* the constraint is stated where the target is chosen.

**2.4** As a user whose project cannot map to the chosen runtime, I am told which
construct is the obstacle.
*Accepts:* `ManagedAgentDef` has no sub-agents and no graph, so a multi-node
workflow names that as the reason.

## 3. Authoring — two planes

**3.1** As a user on the **team plane**, I see members, a coordinator, and swarms;
edges mean *may delegate at run time*.
*Accepts:* team edges are visually distinct from workflow edges; the plane is
labelled.

**3.2** As a user drawing a team edge, I am asked how the caller reaches the
member — delegate or hand off — and the answer is stored on the edge.
*Accepts:* two callers may reach the same member by different modes.

**3.3** As a user on the **workflow plane**, I get the full node palette and edges
mean data flow.
*Accepts:* the palette changes with the plane; no filter carries across.

**3.4** As a user, I move between planes by drill-in, breadcrumb, and back/forward
with history.
*Accepts:* back/forward disable at the ends and name their destination.

**3.5** As a user, I compose one workflow into another as a subgraph, and cannot
compose a workflow into itself or an ancestor.
*Accepts:* the offered set excludes self and ancestors.

**3.6** As a user, I group members into a swarm that runs them in parallel, and
choose whether they share state.
*Accepts:* emits `ParallelAgent`; the isolation choice states its consequence.

**3.7** As a user, all 14 existing action node types remain available with their
current configuration surfaces.
*Accepts:* no regression against the panels listed in `inventory.md`.

## 4. Design-time correctness

**4.1** As a user, a subgraph channel mismatch is reported against the offending
port while I am still wiring.
*Accepts:* names the channel and the side, matching `SubgraphChannelMismatch`.

**4.2** As a user attaching a tool that needs a project service, I am told before
I run.
*Accepts:* the node is marked, the tool row names the missing service, and a chip
counts them; nothing fails first at runtime.

**4.3** As a user, a team topology mistake is surfaced with its reason.
*Accepts:* covers an unreachable member, and a delegated member that hands off
onward so the caller never receives a reply.

**4.4** As a user, I cannot draw a compile-time composition as a runtime
delegation.
*Accepts:* the contradiction is unexpressible rather than merely warned about.

## 5. Project services

**5.1** As a user, I configure artifact store, retrieval index, memory service,
and telemetry in one place, and only when something needs them.
*Accepts:* no setup wizard; a service with no consumer is not demanded.

**5.2** As a user, the generated project actually receives what I configured.
*Accepts:* `.artifact_service(…)` and the memory equivalent are emitted; a
project with an artifact tool and no store does not compile-and-then-fail.

**5.3** As a user enabling retrieval, I set chunk size, overlap, top-k, minimum
score, and embedder; ingestion is a project resource, not a canvas node.
*Accepts:* a retriever cannot be drawn against an index nothing populates.

**5.4** As a user, an option that needs infrastructure the deployment lacks says
so at the point of choice.
*Accepts:* pgvector states that the extension is not enabled.

## 6. Verification

**6.1** As a user, I write cases with inputs and expectations and run them without
a provider key.
*Accepts:* uses `ScriptedLlm`; no network call, no cost.

**6.2** As a user, I see per-case scores against declared thresholds.
*Accepts:* tool trajectory and response similarity are computed; criteria that
need a judge are labelled as needing a model, never given an invented number.

**6.3** As a user, I set a baseline and later runs tell me what regressed.
*Accepts:* reports metric, case, baseline value, current value, delta.

**6.4** As a user, a case that can no longer be judged is distinguished from a
case that failed.
*Accepts:* an expectation naming a tool the agent cannot reach reports
*unrunnable*, and a run where that happens is not summarised as "no regressions".

**6.5** As a user, cases run in CI.
*Accepts:* a machine-readable report suitable for a build gate.

## 7. Guidance

**7.1** As a user, a docked guide shows what remains, and each step completes only
when the project state satisfies it.
*Accepts:* no step advances on a timer; progress is derived, never animated.

**7.2** As a user, a step that needs a surface takes me there.
**7.3** As a user, optional steps are marked and excluded from the count.

## 8. Run, deploy, operate

**8.1** As a user, I preview a run and see per-node token and cost figures.
*Accepts:* estimates are bounded and labelled as ceilings; an unpriced model
shows a dash rather than an invented rate; remote calls are excluded and said to
be excluded.

**8.2** As a user, I publish to a destination I choose — export code, reusable
node, template, or deploy to an environment.
*Accepts:* four destinations, not one URL field.

**8.3** As a user deploying, I promote and roll back across environments and see
history.
*Accepts:* uses the existing `/deployments` operations.

**8.4** As a user, a project that cannot be deployed says why before I try.

**8.5** As a user, the project I generate **runs**. New: it compiled and then
exited, because `main` built the whole hierarchy and dropped the `Runner`.
*Accepts:* the binary reads a turn, streams the reply, and keeps going until it
is told to stop; every event it emits reaches the platform through the same
`TRACE:` / `CHUNK:` / `THINKING:` / `RESPONSE:` lines `adk-studio`'s server
already parses, so nothing new has to be taught to read it.

**8.6** As a user, the provider I chose is the provider it calls. New: the
selector was UI-only state and codegen emitted `GeminiModel` unconditionally.
*Accepts:* the choice is on the project, generated code constructs that
provider's client, and the key it reads is that provider's key.

**8.7** As a user, a run costs me nothing to verify. *Accepts:* the scripted
double still runs cases with no provider key; a real turn needs a key and says
so rather than failing obscurely.

## 9. Non-functional

**9.1** No feature in `inventory.md`'s keep list regresses.
**9.2** Generated projects compile; verified by building a real project in CI, not
by string assertions.
**9.3** Studio is an arbitrary-code-execution surface; authored code still
requires the `custom_code` capability and a sandboxed builder.
**9.4** Every project-data value emitted into Rust is escaped; identifiers are
rejected unless valid.
**9.5** Light and dark themes both resolve, with no colour defined only inside a
theme block.
**9.6** i18n parity across all 10 locale catalogs for new user-facing copy.

---

## 10. Persistence and workspace integration

New. Creation is meaningless without somewhere to create *into*: today the whole
project lives in one server's memory and is lost on restart.

**10.1** As a user, my project is saved in my workspace — not in the browser and
not in a process's memory.
*Accepts:* studio-next is mounted inside the platform so every request carries a
tenant context; storage is per workspace and isolated by row-level security.

**10.2** As a user, I can list, open, rename and delete my saved projects.
*Accepts:* the list is most-recently-updated first; a project belonging to another
workspace is neither listed nor reachable by id.

**10.3** As a user, I do not press Save.
*Accepts:* the write the canvas already performs on every change is what
persists; reloading the page restores the project unchanged.

**10.4** As a user without the Studio entitlement, I cannot reach studio-next at
all.
*Accepts:* the same authentication, RBAC, rate-limit, entitlement and audit
layers that guard `/studio/api` guard `/studio-next/api`.

**10.5** As a developer running studio-next standalone, it still runs.
*Accepts:* with no tenant context the standalone binary keeps its in-memory
store; persistence is expected only when mounted in the platform, and the API
shape is identical either way.

**Edge cases to resolve in design:** two tabs writing one project; a project
written by a newer schema version; renaming into an existing name; a workspace
whose plan lost the Studio entitlement while a project was open.

---

## Open questions for design

1. Does studio-next replace `adk-studio` or ship beside it? Affects route
   namespacing and whether both can run at once.
2. One template format: does a template carry a graph, catalog metadata, or both?
   The answer decides the format.
3. `discover_tools` accepts an arbitrary command — inert in distroless, live on
   any shell-bearing base image. Carry the surface over, or gate it?
4. Developer role cannot add vault keys today (vault rotate is Owner/Admin-only).
   Is that intended for studio-next's key flow?

Raised by §1 and §10, and blocking their design:

5. **Where does a saved project live?** `studio_projects` (table, `PgStudioRepo`
   and RLS policy all exist and are used by nothing) or the per-workspace
   filesystem that `/studio/api` uses via `StudioState::new(projects_root())`.
6. **What goes in the `schema` column** — `ProjectSchema` JSON now, or block on
   the AML-as-save-format decision?
7. **What does "existing workflows" list** — workflows inside this workspace's
   saved Studio projects, deployed platform agents, or published registry nodes?
8. **Does studio-next mount in `ep-api` now?** Req 10.1 and 10.4 cannot hold
   otherwise: the standalone binary has no tenant context, no entitlement check
   and no database.
