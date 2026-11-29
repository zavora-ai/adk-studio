# ADK Studio target architecture

> **Status (2026-10-17): design record, partly implemented.** This document is
> the recovery target ADK Studio was built toward. Sections 4 to 12
> (persistence, validation, pipeline, generated-target contract, service
> boundaries, API, templates, security, audit) largely describe checked-in
> behaviour, with schema in migrations `20260822000042` to `20260823000051`;
> the maintained contracts in `pipeline-build-contract.md`,
> `enterprise-preview-contract.md`, and `release-deployment-contract.md` are
> authoritative where they differ. The section 3 composition model (agent
> integrations, declarative workflows, teams, typed bindings) is incomplete;
> see the sprint status in [tasks.md](tasks.md). Section 13's cutover differs
> from what shipped: the console embeds `/studio-next/` for every entitled
> tenant, and the per-tenant flag opens only the `/studio/` bundle. Where this
> document and the code disagree, the code wins. It supersedes the product
> model in `requirements.md` and the implementation design in `design.md`,
> specifically the statement that a project is a team.

The dependency-ordered delivery plan is in
[implementation sprints](tasks.md). Each sprint ends in an independently
testable product or contract increment.

## 1. Product contract

ADK Studio is one authoring environment for three first-class forms of
composition:

1. **Agents** define an independently reusable ADK agent primitive.
2. **Workflows** connect runnable components and deterministic actions into a
   graph.
3. **Teams** coordinate runnable components through delegation, handoff, swarm,
   and shared-state policies.

A **project** owns any number of agents, workflows, and teams. It is not itself
one of those component types. A project exposes one or more named entrypoints,
and an entrypoint may target an agent, workflow, or team.

The product provides a set of composable lifecycle capabilities, not one
mandatory wizard. The simple path remains as direct as old ADK Studio:

```text
author -> Run
       -> Deploy (when wanted)
```

Studio performs validation, immutable snapshotting, resolution, and any required
build behind those actions and exposes details progressively. Developers who
need explicit releases, evaluation gates, external CI, several environments,
approvals, promotion, canary rollout, or rollback can enable those stages
without changing the project schema or rewriting the agent.

An immutable execution snapshot—not a browser return value or mutable project
document—is the technical handoff between authoring and execution. A release is
a named, durable publication of a snapshot. Simple local runs may use an
ephemeral snapshot; every production deployment uses a durable release. If a
developer deploys a successful simple run, Studio publishes the exact snapshot
and reuses its compatible artifact rather than silently rebuilding different
content.

### Required outcomes

- An agent, workflow, and team can each be authored and tested independently.
- Definitions are reusable inside the project through stable identifiers.
- Cross-project reuse is version-pinned rather than a live mutable reference.
- A generated target can be launched by Studio and can run independently.
- A successful run can be promoted without changing its snapshot or compatible
  target artifact.
- Enterprise deployment creates a real artifact, agent version, and environment
  deployment; developer-owned deployment records a verified external receipt
  when the developer chooses to report it back.
- Templates and reusable components are immutable, versioned releases rather
  than generated strings with no registry record.
- No palette item, project setting, or publish destination can silently degrade
  to a different runtime behaviour.
- The default Studio experience does not require users to understand releases,
  build workers, provenance, or promotion before they can run an agent.
- Pipeline complexity is progressive and replaceable: local, platform-managed,
  governed, and external-CI strategies share the same component semantics.

### Non-goals for the first cutover

- Editing a definition shared by multiple projects in place.
- Live references to another project's mutable draft.
- Building Rust inside the API container.
- Running author-supplied code inside the API process.
- Preserving an old field byte-for-byte when its semantics can be migrated into
  a different canonical component type.

## 2. Architectural decisions

### 2.1 One canonical document model

There will be one versioned Studio document model. The old Studio and
`studio-next` schemas are import formats, not parallel sources of truth.

The canonical schema, validation, resolver, migration, release manifest, and
target interfaces belong in an infrastructure-free Rust library. During the
transition this should be introduced as `adk-studio-core`; after cutover the
application remains `adk-studio` and `adk-studio-next` is removed.

The TypeScript UI consumes generated types or checked contract fixtures from
the Rust schema. Hand-maintained duplicate type definitions are not a contract.

### 2.2 A project is an aggregate, not a team

The aggregate owns definitions, bindings, tests, and entrypoints. Teams and
workflows refer to definitions by typed identifiers. Labels and map keys are not
identity.

Team execution semantics belong to ADK-Rust, not to Studio. Studio owns the
authoring representation, stable project references, layout, package resolution,
and deployment experience. During snapshot resolution, a Studio
`TeamDefinition` is lowered to the portable `adk-agent` team specification and
compiled by ADK-Rust. Studio must not maintain a second team scheduler or
reinterpret delegation rules in TypeScript.

### 2.3 Immutable snapshots are the execution boundary

A mutable draft is never executed or deployed directly. Clicking **Run** may
create the snapshot automatically, but execution always pins its checksum.
Creating an execution snapshot:

1. resolves all local and package references;
2. validates the complete reachable graph;
3. records an immutable source snapshot and dependency lock;
4. calculates a content checksum; and
5. freezes required capabilities, services, credential requirements, and target
   profiles.

A release adds durable publication identity, version, provenance, acknowledgments,
and governance evidence to an existing snapshot. Builds refer to the snapshot ID
and checksum. Enterprise deployments additionally refer to the release ID.
Ephemeral snapshots and their unpromoted artifacts may expire under a documented
retention policy; durable releases never do.

### 2.4 One snapshot, independent pipeline choices

Composition capability and deployment target are different concepts. A graph
is not a runtime location.

The first supported emitters are:

| Target | Artifact | Build requirement | Intended use |
| --- | --- | --- | --- |
| Managed definition | Versioned JSON definition | No Cargo | A supported agent subset on `adk-managed` |
| Native Rust | Source bundle plus signed binary bundle | Isolated Cargo build | Workflows, compiled ADK teams, custom composition, standalone export |
| Source export | Reproducible source archive and lockfile | Optional local build | Developer-owned execution |

Every emitter either implements a construct correctly or returns a target
compatibility blocker. There is no fallback tool, comment-only setting, or
automatic conversion to an LLM agent.

Emitter, build executor, run location, and deployment controller are independent
choices:

| Axis | Initial choices |
| --- | --- |
| Emitter | Managed definition, native Rust, source export |
| Build executor | None, local worker, Enterprise worker, external CI |
| Run location | Studio local sandbox, Enterprise preview worker, managed runtime, externally hosted target |
| Deployment controller | None/local only, Enterprise environments, developer-owned external deployment |

For example, native Rust can be built by a local worker for a one-click Studio
run, by an ephemeral Enterprise worker, or by the customer's CI. All three must
produce or verify the same snapshot checksum and generated-target protocol.

### 2.5 Run and preview execute immutable snapshot targets

Scripted evaluation and live preview are separate operations:

- **Test** uses scripted or judge-backed evaluation and may run against a draft.
- **Run** is the simple interactive action. It creates/reuses an ephemeral
  snapshot and compatible target artifact automatically.
- **Preview** is the explicit pre-deployment form of Run. It uses environment-like
  bindings and executes an immutable snapshot target in a sandbox.
- **Deployment** publishes the snapshot as a durable release if necessary, then
  promotes the same artifact when the destination is compatible or builds a new
  target from the identical snapshot when it is not.

This guarantees that a successful run or preview can exercise the artifact that
will be deployed without forcing every developer to manage release records
manually.

### 2.6 Build and execution are worker responsibilities

The local or Enterprise orchestration process persists commands and reports
status. It never runs Cargo or untrusted project code in-process.

- An isolated local or platform build worker produces target artifacts.
- An isolated execution worker runs preview sessions and deployed native
  targets.
- Managed targets run through the managed-agent runtime.

For the initial low-traffic AWS footprint, native build workers are ephemeral
ECS tasks started directly by the API and scaled to zero. A dedicated EFS access
point carries only the secret-free job request, immutable snapshot, and atomic
outcome. Verified source/output artifacts are then persisted in private S3;
transport files are removed after reconciliation.

### 2.7 Progressive pipeline strategies

Pipeline strategy is operational configuration, not agent semantics. Four
presets provide sensible starting points:

| Strategy | Visible developer flow | Default automation |
| --- | --- | --- |
| Simple | Save, Run, optional Deploy | Auto-snapshot, auto-resolve, build only when required, one selected target/environment |
| Platform | Validate, optional Test, Release, Build, Preview, Deploy | Persist each operation and expose logs/artifacts |
| Governed | Change, evaluation gates, approval, release, verified build, staged promotion | Required provenance, policy checks, health gates, rollback history |
| External | Validate/Generate, then developer CI/CD | Export locked source or snapshot; verify returned artifact, provenance, protocol conformance, and optional deployment receipt |

```rust
pub struct PipelineStrategy {
    pub preset: PipelinePreset,
    pub snapshot: SnapshotAutomation,
    pub build_executor: BuildExecutor,
    pub run_location: RunLocation,
    pub deployment_controller: DeploymentController,
    pub gates: Vec<PipelineGate>,
}
```

Presets initialize a `PipelineStrategy`; they are not permanent product modes.
A developer may reveal, add, remove, or replace stages and may graduate a Simple
project to Platform, Governed, or External without migration. The UI defaults to
Simple and has an **Advanced pipeline** surface for build executor, gates,
environments, approvals, and external integration.

The stored strategy is a default, not a lock-in boundary. An authorized
operation may choose another compatible executor or destination—for example,
Run locally, verify a build from GitHub Actions, and deploy through Enterprise—
while recording that choice on the operation. There is no one-way graduation
and no requirement that build and deployment use the same provider.

Workspace and environment policy may require minimum evidence for a destination.
For example, a production environment may require tests, an approved build, and
provenance even when the project uses Simple. Studio explains the missing gate
and can run it automatically; it does not pretend the deployment succeeded or
globally force that workflow on local development.

`PipelineStrategy` is stored as audited project operational metadata, not inside
the executable component document. Changing it does not alter component or
snapshot checksums, and publishing a component package does not impose the
author's pipeline on consumers. An export may include the strategy as optional
CI guidance, but generated code runs without Studio's orchestration metadata.

## 3. Canonical domain model

The following Rust-shaped model communicates ownership and identity. Exact
field names may evolve during implementation, but these boundaries are
contractual.

```rust
pub struct StudioProjectDocument {
    pub schema_version: SchemaVersion,
    pub project_id: Uuid,
    pub name: String,
    pub description: String,
    pub agents: BTreeMap<Uuid, AgentDefinition>,
    pub workflows: BTreeMap<Uuid, WorkflowDefinition>,
    pub teams: BTreeMap<Uuid, TeamDefinition>,
    pub tools: BTreeMap<Uuid, ToolDefinition>,
    pub toolsets: BTreeMap<Uuid, ToolsetDefinition>,
    pub skills: BTreeMap<Uuid, SkillRequirement>,
    pub guardrails: BTreeMap<Uuid, GuardrailDefinition>,
    pub retrieval_pipelines: BTreeMap<Uuid, RetrievalPipelineDefinition>,
    pub extensions: BTreeMap<Uuid, ExtensionRequirement>,
    pub service_requirements: BTreeMap<String, ServiceRequirement>,
    pub credential_requirements: BTreeMap<String, CredentialRequirement>,
    pub entrypoints: BTreeMap<Uuid, EntrypointDefinition>,
    pub evaluation_suites: Vec<EvaluationSuite>,
    pub settings: ProjectSettings,
}
```

All persisted entity identities are UUIDs. Validated string keys are used only
as stable export, activation, binding-slot, or protocol names inside their
owning entity; they are never substituted for workspace-scoped identity.
Display names may change without breaking references. Canvas position and
presentation state are stored separately from executable semantics so layout
changes do not change a release's executable checksum.

### 3.1 Agents

`AgentDefinition` is the serializable Studio representation of an executable
`adk_core::Agent`. It must cover the published ADK-Rust 2.0.0 primitives without
pretending that function pointers, runtime objects, or secrets can be serialized.
Callbacks and custom implementations are therefore version-pinned extension
references, and models, tools, runtimes, and credentials are requirements that
the resolver binds later.

```rust
pub struct AgentDefinition {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub interface: AgentInterfaceContract,
    pub spec: AgentSpec,
    pub skills: SkillPolicy,
    pub hooks: AgentHooks,
    pub execution_requirements: AgentExecutionRequirements,
    pub annotations: BTreeMap<String, String>,
}

#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum AgentSpec {
    Llm(LlmAgentSpec),
    CodeAct(CodeActAgentSpec),
    Realtime(RealtimeAgentSpec),
    Sequential(SequentialAgentSpec),
    Parallel(ParallelAgentSpec),
    Loop(LoopAgentSpec),
    Conditional(ConditionalAgentSpec),
    LlmConditional(LlmConditionalAgentSpec),
    Custom(CustomAgentSpec),
    Remote(RemoteAgentSpec),
}

// A derived discriminator for indexing, filtering, capability matrices, and UI.
pub enum AgentKind {
    Llm,
    CodeAct,
    Realtime,
    Sequential,
    Parallel,
    Loop,
    Conditional,
    LlmConditional,
    Custom,
    Remote,
}

pub struct AgentInterfaceContract {
    pub input_schema: Option<JsonSchema>,
    pub output_schema: Option<JsonSchema>,
    pub output_key: Option<String>,
    pub output_validation_retries: u32,
    pub state: StateAccessContract,
}

pub struct LlmAgentSpec {
    pub core: ModelAgentCore,
    pub tool_execution_strategy: ToolExecutionStrategy,
    pub sandbox: Option<SandboxRequirement>,
}

pub struct ModelAgentCore {
    pub model: ModelRequirement,
    pub prompt: PromptPolicy,
    pub history: HistoryPolicy,
    pub tools: Vec<ToolRef>,
    pub toolsets: Vec<ToolsetRef>,
    pub delegates: Vec<RunnableRef>,
    pub generation: GenerationConfig,
    pub limits: ModelLoopLimits,
    pub tool_reliability: ToolReliabilityPolicy,
    pub transfer_policy: TransferPolicy,
    pub guardrails: GuardrailPolicy,
    pub plugins: Vec<PluginRef>,
}

pub struct CodeActAgentSpec {
    pub core: ModelAgentCore,
    pub code_runtime: CodeRuntimeRequirement,
    pub max_error_chars: usize,
}

pub struct RealtimeAgentSpec {
    pub model: RealtimeModelRequirement,
    pub prompt: PromptPolicy,
    pub voice: Option<String>,
    pub modalities: BTreeSet<RealtimeModality>,
    pub vad: Option<VoiceActivityDetectionPolicy>,
    pub tools: Vec<ToolRef>,
    pub toolsets: Vec<ToolsetRef>,
    pub delegates: Vec<RunnableRef>,
    pub media: RealtimeMediaPolicy,
    pub provider_extensions: BTreeMap<String, JsonValue>,
}

pub struct SequentialAgentSpec {
    pub members: Vec<RunnableRef>,
}

pub struct ParallelAgentSpec {
    pub members: Vec<RunnableRef>,
    pub shared_state: SharedStatePolicy,
}

pub struct LoopAgentSpec {
    pub members: Vec<RunnableRef>,
    pub max_iterations: u32,
}

pub struct ConditionalAgentSpec {
    pub condition: ConditionSpec,
    pub if_true: RunnableRef,
    pub if_false: Option<RunnableRef>,
}

pub struct LlmConditionalAgentSpec {
    pub model: ModelRequirement,
    pub instruction: InstructionBinding,
    pub routes: BTreeMap<String, RunnableRef>,
    pub default_route: Option<RunnableRef>,
}

pub struct CustomAgentSpec {
    pub source: SourceRef,
    pub handler_export: String,
    pub sub_agents: Vec<RunnableRef>,
}

pub struct RemoteAgentSpec {
    pub protocol: RemoteAgentProtocol,
    pub endpoint: EndpointRequirement,
    pub auth: Option<CredentialRequirementRef>,
    pub streaming: Option<bool>,
    pub capability_contract: RemoteCapabilityContract,
    pub timeout: DurationSpec,
    pub retry: RetryPolicy,
}
```

`AgentSpec` is the serialized tagged union. `AgentKind` is derived from it; the
document does not store a second discriminator that can disagree with the spec.
The agent-level input schema remains descriptive, matching ADK v2; an entrypoint
may opt into request enforcement before invocation. CodeAct suspension and
checkpointing follow the selected code runtime's capabilities and ADK session
state protocol rather than a fictional independent checkpoint setting.

#### Model-agent policies

`PromptPolicy` carries static, templated, or extension-provided local and global
instructions. `HistoryPolicy` maps `IncludeContents` and later context-window
policies. `GenerationConfig` includes the complete provider-neutral ADK v2 set:
temperature, top-p, top-k, frequency and presence penalties, maximum output
tokens, seed, top log probabilities, stop sequences, cached-content reference,
and namespaced provider extensions. The interface's `output_schema` is the one
canonical source for structured response generation; it is not duplicated in
generation settings.

`ModelLoopLimits` includes maximum model iterations and tool timeout.
`ToolReliabilityPolicy` includes confirmation policy, default retry budget,
per-tool retry overrides, and circuit-breaker threshold. LLM agents additionally
select sequential/parallel/auto tool dispatch; CodeAct does not expose that ADK
v2 builder option. `TransferPolicy` covers transfer to parent and peers.
`GuardrailPolicy` separates input and output guardrails. Toolsets remain distinct
from concrete tools because ADK resolves them dynamically from invocation
context.

`AgentHooks` can reference before/after-agent, before/after-model,
before/after-tool, full after-tool, and tool-error extensions. A hook reference
names a released extension package, version, and exported function. Inline hook
code requires `custom_code`; raw function pointers can never appear in a project
document.

Realtime hooks additionally cover audio, transcript, speech-start, and
speech-stop events. `RealtimeMediaPolicy` carries input/output audio encodings,
transcription, interruption detection, tool choice, temperature, output-token
limit, cached-content requirement, and optional avatar requirements. Provider
objects and media callbacks remain resolver-bound runtime objects.

`SkillPolicy` contains pinned skills, selection policy, and injection budget.
Validation checks which ADK primitive supports each hook and policy. A field that
the selected ADK version or target cannot emit is a compatibility error, never an
ignored option.

#### Complete kind boundary for ADK-Rust 2.0.0

| Studio kind | Published/runtime primitive | Notes |
| --- | --- | --- |
| `Llm` | `adk_agent::LlmAgent` | Full model/tool/delegation loop |
| `CodeAct` | `adk_agent::codeact::CodeActAgent` | Model writes code against a configured code runtime |
| `Realtime` | `adk_realtime::RealtimeAgent` | Bidirectional audio/text agent with VAD, voice, tools, delegation, and realtime callbacks |
| `Sequential` | `adk_agent::SequentialAgent` | Ordered runnable members |
| `Parallel` | `adk_agent::ParallelAgent` | Concurrent members with optional shared state |
| `Loop` | `adk_agent::LoopAgent` | One or more members with bounded repetition/escalation |
| `Conditional` | `adk_agent::ConditionalAgent` | Deterministic expression or extension condition, true/false branches |
| `LlmConditional` | `adk_agent::LlmConditionalAgent` | Model-classified multi-way routing plus optional default |
| `Custom` | `adk_agent::CustomAgent` / `adk_core::Agent` implementation | Versioned authored handler; sandbox and entitlement required |
| `Remote` | `adk_server::a2a::RemoteA2aAgent` or a versioned protocol adapter | A2A is the published concrete remote implementation; other protocols require an explicit adapter |

The following are intentionally **not** `AgentKind` variants:

| Concept | Canonical representation | Reason |
| --- | --- | --- |
| Tool | `ToolDefinition`/`ToolRef` or workflow action | ADK tools do not implement `Agent` |
| Graph agent | `WorkflowDefinition` emitted as `adk_graph::GraphAgent` | Graph topology belongs to the first-class workflow model |
| Team | `TeamDefinition` | Team coordination is a separate first-class composition form |
| Ambient agent | Entrypoint trigger and deployment lifecycle policy | `AmbientAgent` wraps a runnable and an event source |
| Coding agent | Template/preset producing an `Llm` agent plus developer toolset | `CodingAgent` is a configured harness, not a new execution primitive |
| Agent-as-tool | `ToolDefinition::AgentTool(RunnableRef)` | `AgentTool` adapts a runnable into a tool |
| A2A server, ACP, AWP | Entrypoint protocol/runtime exposure | These expose or adapt an underlying runnable; only the A2A client adapter is a concrete remote agent |

This is complete for declarative Studio-authored ADK-Rust 2.0.0 agent
semantics. It cannot enumerate every future third-party implementation of the
open `adk_core::Agent` trait; `Custom` and `Remote` are the explicit extension
boundaries for those implementations.

A v1 Sequential agent migrates to `AgentSpec::Sequential`; it never becomes an
LLM node. The v1 `Router` splits into deterministic `Conditional` or
model-driven `LlmConditional` based on its actual configuration. A v1 Graph
agent migrates to a workflow while preserving its entrypoint alias and
behaviour. A v1 Tool agent must resolve to a concrete tool/action adapter or the
import is rejected; it is not preserved as a fictitious agent primitive.

### 3.2 Workflows

`WorkflowDefinition` is the complete serializable contract for an
`adk_graph::GraphAgent`, not just a React Flow diagram. It must preserve graph
state, scheduling, routing, failure, durability, streaming, interrupt, and
action semantics. The smaller published `adk_graph::workflow::WorkflowSchema`
is an import adapter only: it does not represent the full `CompiledGraph`
surface and cannot become Studio's canonical schema.

```rust
pub struct WorkflowDefinition {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub interface: WorkflowInterfaceContract,
    pub spec: WorkflowSpec,
    pub hooks: WorkflowHooks,
    pub execution_requirements: WorkflowExecutionRequirements,
    pub annotations: BTreeMap<String, String>,
}

#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum WorkflowSpec {
    Declarative(DeclarativeGraphSpec),
    Functional(FunctionalWorkflowSpec),
}

pub struct DeclarativeGraphSpec {
    pub state: WorkflowStateSchema,
    pub nodes: BTreeMap<Uuid, WorkflowNode>,
    pub edges: Vec<WorkflowEdge>,
    pub execution: GraphExecutionPolicy,
    pub checkpointing: CheckpointPolicy,
    pub streaming: GraphStreamingPolicy,
}

pub struct FunctionalWorkflowSpec {
    pub source: SourceRef,
    pub entrypoint_export: String,
    pub tasks: BTreeMap<String, FunctionalTaskContract>,
    pub state: FunctionalStateContract,
    pub execution: GraphExecutionPolicy,
    pub checkpointing: CheckpointPolicy,
    pub streaming: GraphStreamingPolicy,
}

pub struct WorkflowNode {
    pub id: Uuid,
    pub runtime_name: String,
    pub name: String,
    pub spec: WorkflowNodeSpec,
    pub graph_policy: NodeGraphPolicy,
    pub ports: NodePortContract,
    pub annotations: BTreeMap<String, String>,
}

#[serde(tag = "kind", content = "config", rename_all = "snake_case")]
pub enum WorkflowNodeSpec {
    Agent(AgentNodeSpec),
    Team(TeamNodeSpec),
    Subgraph(SubgraphNodeSpec),
    Action(ActionSpec),
    Function(ExtensionNodeSpec),
    Passthrough,
}

pub enum WorkflowEdge {
    Entry { targets: Vec<Uuid> },
    Direct { source: Uuid, target: WorkflowTarget },
    Conditional {
        source: Uuid,
        router: RouterSpec,
        routes: BTreeMap<String, WorkflowTarget>,
    },
}

pub enum WorkflowTarget {
    Node(Uuid),
    End,
}
```

`START` and `END` are graph sentinels represented by entry edges and
`WorkflowTarget::End`; they are not fake executable nodes. Branch, merge, loop,
wait, and trigger are action variants, not parallel workflow node taxonomies.
This removes the ambiguity in the earlier model.

#### State and reducers

`WorkflowStateSchema` is keyed by stable channel name. Every channel contains a
JSON schema, optional default, and a reducer:

- overwrite;
- append;
- numeric sum;
- message merge/deduplication for functional message state; or
- a version-pinned reducer extension.

It also records whether a value is checkpointed. That preserves functional
`ReducedValue`, `UntrackedValue`, and `MessagesValue` semantics. Strict-channel
mode is part of `GraphExecutionPolicy`; when enabled, a node update to an
undeclared channel fails instead of silently using overwrite semantics.

The workflow interface maps invocation input into initial state and final state
into output events through declarative mappings or versioned extensions. Graph
input/output mappers are executable release content, not UI-only port labels.

#### Nodes, subgraphs, and routing

An agent or team node uses explicit input-content, state-update, event, and
optional dynamic-route mappings. A subgraph node refers to another
`WorkflowDefinition` and carries parent-to-child and child-to-parent channel
maps plus `share_by_name`; an isolated subgraph sets it to false. Nested
interrupts propagate to the parent, and a pausable subgraph must resolve a
checkpointer.

Function nodes reference released Rust extensions. They may return the complete
`NodeOutput` contract: state updates, custom stream events, a dynamic `goto`, a
`goto_parent` when nested, or a dynamic interrupt with message and data. A
function node that invokes child nodes declares its allowed child IDs and stable
run-ID policy so the checkpoint child ledger can prevent completed side effects
from replaying after resume.

Conditional edges support the published routers—state field, boolean field,
tool-call presence, maximum iterations, and error presence—plus declarative
expressions and version-pinned router extensions. Every possible route declares
an allowed target map even when an extension computes the selected label.

`NodeGraphPolicy` covers the complete compiled-graph node surface:

- retry attempts, initial/max delay, exponential backoff, jitter, and retry-on
  any/timeout/extension predicate;
- wall-clock and idle timeout, with fail/retry/skip handling and progress
  reporting;
- an error-handler extension that may turn exhausted failure into state updates
  and a recovery route;
- before/after static interrupt gates;
- optional result cache with backend requirement and TTL; and
- deferred fan-in using collect, map merge, first, or extension merge, optional
  timeout, and N-of-M minimum predecessors.

Graph defaults contain retry, timeout, and error handling inherited by nodes.
Per-node settings win. Action-local error handling and timeout remain inside the
action definition and execute inside the graph-level wrapper; validation reports
accidental double retry or conflicting timeout policies.

#### Checkpoints, resume, time travel, and streaming

`CheckpointPolicy` contains enabled/disabled state, a resolver-bound
checkpointer requirement, retention by count and/or age, and optional delta
checkpointing with a full-snapshot interval. It enables latest or explicit-ID
resume, checkpoint listing, historical-state replay, and thread forking. A
production target may not bind a resumable or interruptible workflow to the
in-memory checkpointer.

Checkpoints preserve state, super-step, pending frontier, cleared static
interrupt, retry attempts, child-invocation ledger, metadata, and creation time.
This makes retries, dynamic child calls, and human-in-the-loop resume
deterministic rather than merely restarting the graph.

`GraphExecutionPolicy` also carries recursion limit and maximum nodes executing
within a Pregel-style super-step. `GraphStreamingPolicy` selects one or more of
values, updates, messages, custom, and debug. The normalized event stream covers
state/update, message, custom/debug, node start/end, step completion, interrupt,
resume, dynamic-route dispatch, completion, and error.

#### Functional workflows

The `functional` ADK feature is a second authoring form, not a graph that Studio
pretends it can reverse-engineer. `FunctionalWorkflowSpec` pins source and the
`#[entrypoint]` export, inventories `#[task]` exports and retry metadata, and
describes typed state and required fields. Normal Rust `if`, `match`, `for`, and
`loop` control flow stays in source. Tasks retain execution-log resume/skip,
automatic checkpointing, event emission, and interrupt/resume semantics. This
mode requires `custom_code` and a native target.

#### Action nodes

`ActionSpec` is a secret-safe equivalent of all 14 published
`adk_action::ActionNodeConfig` variants:

| Action | Canonical capability |
| --- | --- |
| Trigger | Manual, webhook, schedule, or event trigger |
| HTTP | Method, URL, headers/query/body, authentication, response extraction, retry, and rate limit |
| Set | Set, merge, delete, variables, and environment-derived values |
| Transform | JSONPath, template, built-in operation, and type coercion |
| Switch | First-match/all-match conditions, output ports, and default route |
| Loop | For-each, while, or count; batching/parallelism, delay, and result collection |
| Merge | Wait-all, wait-any, or wait-N; array/object/first/last result combination and timeout |
| Wait | Fixed duration, timestamp, condition polling, or webhook resume |
| Code | Rust, JavaScript, or TypeScript source plus runtime/resource requirements |
| Database | PostgreSQL, MySQL, SQLite, MongoDB, or Redis operation |
| Email | IMAP monitor or SMTP send, filters, recipients, content, and attachments |
| Notification | Slack, Discord, Teams, or generic webhook delivery |
| RSS | Feed polling, filtering, limits, and seen-item state |
| File | Read/write/delete/list, parse/format options, and local or AWS/GCP/Azure storage |

Every action retains the published common semantics: conditional execution,
input/output mapping, timeout, stop/continue/retry/fallback error handling,
tracing, and start/complete/error callbacks. Callback strings become extension
references. Passwords, bearer tokens, API keys, webhook secrets, database URLs,
SMTP/IMAP credentials, and cloud credentials become
`CredentialRequirementRef`; unlike the upstream interchange structs, canonical
Studio documents never contain their values. The upstream Set action's
`is_secret` flag also becomes a vault binding or opaque runtime handle; marking a
plain state value secret is not sufficient protection.

Schema support is not proof of runtime support. Against the published 2.0.0
runtime, target validation must report these facts accurately:

| Published action surface | 2.0.0 execution status |
| --- | --- |
| Common properties | Condition, timeout, mapping, and stop/continue/retry/fallback execute. The tracing switch/level and callback strings are not consumed by the published executor |
| Set | Set/merge/null-as-delete and environment loading execute, but Studio must replace secret/environment values with deployment bindings |
| Transform | Template, dot-path lookup, and coercion execute. This is not full JSONPath, and built-in transforms return null |
| Switch | Conditions and first-match execute. All-match produces several ports, but the published graph adapters select only the first route |
| Loop | The executor only computes iteration metadata/state updates; it does not execute a loop body, ignores parallel/delay semantics, and a while loop can run at most one synthetic iteration |
| Merge | The action reads existing `branch:*` state and ignores its merge timeout; it is not the graph scheduler's true deferred fan-in. The emitter should lower valid merge actions to `DeferredNodeConfig` or block them |
| Wait | Fixed and until sleep. Condition polls an immutable node-state snapshot, so it cannot observe another branch changing state; webhook wait returns null and does not suspend/resume |
| Trigger | Node metadata executes; webhook/schedule/event activation requires `action-trigger` and deployment wiring |
| HTTP | Executes with `action-http`, but the published executor does not enforce the declared rate-limit configuration; target network policy still applies |
| Notification | Slack, Discord, Teams, and webhook posting execute with `action-http` and permitted network access |
| RSS | Executes with `action-rss` using a basic string parser rather than a full feed parser; target network policy applies |
| File | Local read/write/delete/list executes. Cloud-provider configuration is ignored; XML and binary reads are returned as text |
| Code | Published “Rust” mode only parses JSON/interpolates text; JS/TS is a placeholder, so arbitrary code must use the sandboxed extension/code-runtime path |
| Database | Configuration exists, but every published backend is a validated placeholder |
| Email | Configuration exists, but IMAP/SMTP execution is a validated placeholder |

Studio may preserve and edit every action definition, but Generate, Preview, and
Deploy must block a target containing an unavailable action or sub-mode. An
unimplemented action is never silently converted to a tool or reported as a
successful run.

Finally, a workflow can be exposed as an ADK tool through the graph/node tool
adapter. That exposure is represented by a `ToolDefinition` referring to the
workflow or a selected node, with explicit name, description, and input schema;
it does not change the workflow itself.

### 3.3 Teams

Teams are a portable ADK-Rust composition capability with a Studio authoring
wrapper. They are first-class deployable components, but they are **not** an
`AgentKind`: a team compiles to existing agent, tool, runner, and graph
primitives and exposes a root `Agent` for execution.

The ownership boundary is:

| Concern | Owner |
| --- | --- |
| Portable team topology, policies, validation, compilation, and execution semantics | `adk-agent::team` |
| Transfer, session, cancellation, history, tool concurrency, and delegation enforcement | `adk-runner` and existing ADK runtime crates |
| Project UUIDs, `RunnableRef` resolution, package pinning, editor layout, drafts, and release UX | `adk-studio-core` / Studio |
| Tenant entitlements, credential bindings, builds, deployments, quotas, and audit | Enterprise Platform |

The Studio-facing model retains project identity and reusable runnable
references:

```rust
pub struct TeamDefinition {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub members: BTreeMap<Uuid, StudioTeamMember>,
    pub topology: TeamTopologyDefinition,
    pub relationships: Vec<TeamRelationship>,
    pub shared_state: SharedStatePolicy,
    pub guardrails: Vec<GuardrailRef>,
    pub policy: TeamExecutionPolicy,
}

pub struct StudioTeamMember {
    pub id: Uuid,
    pub name: String,
    pub runnable: RunnableRef,
    pub role: String,
    pub instructions: Option<String>,
}

pub struct TeamRelationship {
    pub from: Uuid,
    pub to: Uuid,
    pub interaction: TeamInteraction,
}

pub enum TeamInteraction {
    Delegate,
    Handoff,
}

pub enum TeamTopologyDefinition {
    Supervisor {
        coordinator: Uuid,
        mode: SupervisorMode,
    },
    Sequential {
        order: Vec<Uuid>,
    },
    Parallel {
        members: Vec<Uuid>,
        join: ParallelJoinPolicy,
    },
    Router {
        router: Uuid,
        routes: Vec<TeamRoute>,
    },
    Graph {
        entry: Uuid,
        exits: Vec<Uuid>,
    },
}
```

A member may refer to an agent, workflow, or another team through `RunnableRef`.
The release resolver replaces those references with locked component definitions
and a serializable runtime-construction specification, then lowers the team to
the versioned portable `adk-agent::team::TeamSpec`. Live factories and
`Arc<dyn Agent>` values are created only when the target is loaded; they never
enter a project or release document.
The portable spec uses stable member keys, not Studio UUID semantics, and does
not depend on Enterprise persistence, UI layout, credentials, or deployment
types.

`TeamTopologyDefinition` must represent these executable architectures without
encoding them as unrelated agent kinds:

| Topology | ADK lowering | Required semantics |
| --- | --- | --- |
| Supervisor handoff | Root agent with transfer-capable sub-agents | Control and conversation ownership move to the selected member in the same run/session |
| Supervisor delegation | Members exposed to the coordinator through `AgentTool` | The member performs a bounded task, returns a result, and the coordinator remains active |
| Sequential pipeline | `SequentialAgent` | Members run in declared order with defined state visibility and stop policy |
| Parallel swarm | `ParallelAgent` plus an explicit join/result policy | Members run concurrently within limits; output ordering and partial-failure behaviour are deterministic |
| Conditional router | `ConditionalAgent` or `LlmConditionalAgent` | Exactly one declared route is selected unless the topology explicitly defines fan-out |
| Hybrid/graph | `GraphAgent` composed from the same resolved members | Routing, fan-out/fan-in, cycles, interrupts, and checkpoints use `adk-graph` semantics |

`Delegate` and `Handoff` are deliberately different operations:

- A **handoff** changes the active agent for the current conversation. It uses
  Runner transfer semantics, preserves the run/session, and is constrained by
  an exact directed transfer allowlist.
- A **delegation** is a call-and-return operation. The caller remains active,
  invokes a member as a tool, and receives a typed result. Deadline,
  cancellation, request metadata, bounded conversation context, state changes,
  artifact changes, and errors must follow the team's declared propagation and
  merge policy.

The runtime `TeamSpec` is the single semantic contract for both Studio preview
and generated/deployed targets. At minimum its execution policy covers:

- coordinator/root member and topology configuration;
- exact directed delegate and handoff allowlists;
- maximum delegation/transfer depth and total member-invocation budget;
- maximum concurrency and queue/backpressure behaviour;
- shared versus isolated child state and deterministic state/artifact merge;
- deadline and cancellation propagation;
- conversation-history and memory visibility;
- member failure, timeout, retry, and partial-result policy;
- guardrails applied at team, member, and boundary levels; and
- deterministic event attribution to team, caller, callee, and delegation path.

ADK-Rust validates and compiles the portable specification into a
`CompiledTeam` (or equivalent root `Agent`). Studio and Enterprise invoke that
compiled root through the normal Runner contract. Emitters may serialize or
generate construction code for the portable spec, but may not implement their
own team routing logic.

> Dependency status (verified 2026-08-22): the workspace is locked to the
> crates.io `adk-agent 2.0.0` package. Its published source has no `team` module,
> `TeamSpec`, or portable team compiler. Until a release containing that API is
> deliberately selected, team target resolution must return the stable
> `team_target_unsupported` blocker. Studio must not fill this release gap with
> a private scheduler or generate different local and deployed semantics.

Definition cycles, including cycles introduced through pinned packages, are
release errors. Runtime handoffs or graph cycles are governed by explicit edges
and execution budgets; they do not require recursively self-containing team
definitions. Every resolved component must also support the role in which it is
used. For example, a runnable used for handoff must satisfy the Agent/Runner
transfer contract, while a workflow used for delegation must have a tool-call
adapter and compatible input/output schemas.

Until the ADK runtime propagates the full delegation context through
`AgentTool`, Studio must reject policies that require unavailable behaviour.
In particular, it must not claim shared history, shared memory, cancellation
propagation, or request-metadata propagation merely because state and artifact
deltas can be copied from an isolated child session.

### 3.4 Authored, locked, and runtime references

References have three different lifecycle forms. Conflating them would either
make mutable registry state part of a release or attempt to serialize live Rust
trait objects.

The project document stores authored references:

```rust
#[serde(tag = "kind", content = "source", rename_all = "snake_case")]
pub enum RunnableRef {
    Agent(ComponentSourceRef),
    Workflow(ComponentSourceRef),
    Team(ComponentSourceRef),
}

pub enum ComponentSourceRef {
    Local {
        component_id: Uuid,
    },
    Package {
        package_id: Uuid,
        version: semver::Version,
        export_id: Uuid,
    },
}
```

Local references are relative to the containing project revision. Package
references always select an exact version; Studio does not execute a mutable
version range. The tagged `RunnableRef` prevents a stored kind discriminator
from disagreeing with the referenced map.

Snapshot resolution produces a separate lock record:

```rust
pub struct LockedRunnableRef {
    pub kind: RunnableKind,
    pub component_id: Uuid,
    pub origin: LockedComponentOrigin,
    pub source_checksum: Sha256Digest,
    pub schema_version: SchemaVersion,
    pub adk_version: semver::Version,
}

pub enum LockedComponentOrigin {
    Local {
        project_id: Uuid,
        revision: u64,
    },
    Package {
        package_id: Uuid,
        version: semver::Version,
        package_release_id: Uuid,
        export_id: Uuid,
        package_checksum: Sha256Digest,
    },
}

pub enum RunnableKind {
    Agent,
    Workflow,
    Team,
}
```

The execution snapshot embeds or content-addresses every reachable locked
definition and records its complete transitive dependency graph. A build worker
must be able to build from the snapshot and lock without consulting a mutable
project or package record. Runtime loading turns those serialized definitions
into `Arc<dyn Agent>`, graph instances, tools, and services; these in-memory
objects are not schema values.

Resolution is also role-aware. Each use declares the contract it needs:

```rust
pub enum RunnableRole {
    EntrypointRoot,
    TeamMember,
    HandoffTarget,
    DelegatedTool,
    WorkflowNode,
    Subgraph,
}
```

A resolved component must support its requested role and compatible input,
output, streaming, state, interrupt, and session semantics. Implementing
`adk_core::Agent` is not by itself evidence that a deterministic workflow can be
resumed as a transferred conversational agent. A delegated runnable must have a
valid call-and-return adapter and schemas; a handoff target must support Runner
transfer semantics.

A component package manifest records the source release, exported components,
schema and ADK compatibility, content checksum, provenance/signature, and locked
transitive package dependencies. Workspace access and package visibility are
checked during resolution. Yanking prevents new selection; an explicit security
revocation blocks new releases, builds, and deployments using an existing pin
and may block execution under incident policy. Previously created releases
retain their immutable evidence and are never silently rewritten even when
policy prevents their use.

Opening a template clones a released project into a new project draft. Installing
a reusable component creates a pinned package reference. Neither operation
points at another customer's mutable project, and neither imports secret values
or environment bindings.

### 3.5 Entrypoint interface, activation, and sessions

An entrypoint is a stable public contract around a runnable. It is not a network
listener or an environment deployment.

```rust
pub struct EntrypointDefinition {
    pub id: Uuid,
    pub key: EntrypointKey,
    pub name: String,
    pub description: Option<String>,
    pub runnable: RunnableRef,
    pub interface: EntrypointInterface,
    pub activations: Vec<ActivationDefinition>,
    pub invocation: InvocationPolicy,
    pub session: SessionPolicy,
    pub protocol_requirements: Vec<ProtocolRequirement>,
}

pub struct EntrypointInterface {
    pub input: ContentContract,
    pub output: ContentContract,
    pub errors: ErrorContract,
    pub validation: InterfaceValidationPolicy,
}

pub struct ContentContract {
    pub modalities: BTreeSet<ContentModality>,
    pub mime_types: BTreeSet<String>,
    pub structured_schema: Option<JsonSchema>,
    pub stream: StreamContract,
    pub max_payload_bytes: Option<u64>,
}
```

`ContentModality` covers text, structured data, inline media, file/artifact
references, audio, and video. `JsonSchema` validates the structured portion; it
does not replace ADK `Content`/`Part` semantics. `StreamContract` states whether
the final value, output chunks, or bidirectional media are part of the public
interface. Target validation blocks a transport that cannot preserve the
declared content and event contract.

`InterfaceValidationPolicy` separately defines input rejection and output
failure behaviour. Deterministic coercion is permitted only through an explicit
versioned adapter; validation never silently drops unknown media or turns a
schema failure into text. `ErrorContract` declares stable public error codes,
retryability, terminal versus partial-output behaviour, and protocol mappings.
Internal error details and secret-bearing metadata are always redacted.

The entrypoint `id` is durable project identity. `key` is a stable, route-safe
export name within the project and cannot be changed after first publication
without creating an explicit alias or a new entrypoint. `name` is display text
and may change. The Enterprise registry maps `(workspace_id, project_id,
entrypoint_id)` to one durable registry entity; each release/build creates an
immutable version of it. Registry lookup and deployment never depend on display
name.

Activation is explicit:

```rust
pub struct ActivationDefinition {
    pub id: Uuid,
    pub key: ActivationKey,
    pub kind: ActivationKind,
}

pub enum ActivationKind {
    Manual { mode: ManualMode },
    Api,
    Webhook(WebhookActivationRequirement),
    Schedule(ScheduleActivationRequirement),
    Event(EventActivationRequirement),
    FileWatch(FileWatchActivationRequirement),
    Realtime(RealtimeActivationRequirement),
}
```

Authored activation specifies semantics such as HTTP method, payload mapping,
cron expression/timezone, event type/filter, delivery policy, and required
verification. Deployment supplies the actual hostname, route, scheduler, event
bus, mounted filesystem/watch policy, authentication material, and network
policy. Activation IDs and keys allow several webhooks, schedules, or event
sources without using display names as identity. Old visual trigger nodes are
migrated to entrypoint activation; the workflow begins at the first executable
node after the trigger. A trigger is not emitted as a successful no-op graph
action.

`SessionPolicy` defines the part not supplied by a backend:

- stateless, ephemeral, or durable lifecycle;
- platform-user, authenticated external-subject, or system-trigger ownership;
- server-generated versus validated caller-provided session keys;
- TTL, retention, deletion, and event-history requirements;
- reject, queue, or cancel-previous behaviour for concurrent turns;
- checkpoint, interrupt, resume, and cross-turn continuation requirements; and
- isolation rules for team branches, delegated child calls, memory, and
  artifacts.

Enterprise maps this policy onto ADK's complete `(app_name, user_id, session_id)`
identity. `app_name` is derived from the stable registry/entrypoint identity;
the Enterprise session record separately pins the deployed version.
Authenticated identity supplies `user_id`; every lookup remains scoped by
workspace and deployment. A caller-provided session ID alone is never an
authorization boundary.

`InvocationPolicy` contains authorable defaults and ceilings that map to ADK
run configuration: allowed/default streaming mode, confirmation policy (never,
always, or selected tools), history-load ceiling, tool-concurrency/backpressure
limits, automatic provider caching policy, maximum transfer depth, turn timeout,
cost/token budget, and context-compaction policy. It never stores live callbacks,
cancellation tokens, approval decisions, argument fingerprints, runtime
toolsets, provider-created cached-content IDs, computed transfer targets, parent
agent names, or authenticated request context.

### 3.6 Resolved execution manifests

Snapshot resolution creates one immutable manifest for every reachable
entrypoint and target profile:

```rust
pub struct ResolvedEntrypointManifest {
    pub entrypoint_id: Uuid,
    pub key: EntrypointKey,
    pub root: LockedRunnableRef,
    pub interface: EntrypointInterface,
    pub activations: Vec<ActivationDefinition>,
    pub invocation: InvocationPolicy,
    pub session: SessionPolicy,
    pub protocols: Vec<ProtocolRequirement>,
    pub bindings: Vec<BindingRequirement>,
    pub capabilities: CapabilityManifest,
    pub manifest_checksum: Sha256Digest,
}

pub struct BindingRequirement {
    pub slot: BindingSlotId,
    pub kind: BindingKind,
    pub cardinality: BindingCardinality,
    pub sensitivity: BindingSensitivity,
    pub constraints: BindingConstraints,
    pub consumers: BTreeSet<ComponentPath>,
}
```

`BindingKind` covers model, credential, managed/external service, session,
memory, artifact, checkpoint, retrieval/vector store, MCP endpoint, sandbox,
network endpoint, and non-secret configuration. Requirements are derived only
from the entrypoint's reachable component graph, including team and package
dependencies; unrelated project components do not create deployment blockers.
Duplicate compatible requirements coalesce under a stable slot ID. Conflicting
requirements fail snapshot target validation with both consumer paths.
`BindingCardinality` distinguishes exactly one, optional one, and bounded many;
an optional service is not encoded as a required boolean plus an empty value.

The manifest declares required capabilities separately from bindings. A feature
can therefore report `supported`, `unsupported`, or `requires_binding` without
mistaking the existence of a crate type for executable target support. Secret
values, connection credentials, provider-created resource IDs, and environment
addresses never enter the manifest.

### 3.7 Runtime and deployment bindings

Run and Preview select an execution snapshot, successful target package,
resolved entrypoint, and typed runtime bindings. Neither requires a release or
an Enterprise environment. Preview may additionally select an environment-like
profile. A production Enterprise deployment wraps those runtime bindings with a
durable release, real environment, ingress, and deployment policy:

```rust
pub struct RuntimeBindingSet {
    pub schema_version: SchemaVersion,
    pub snapshot_id: Uuid,
    pub build_id: Uuid,
    pub entrypoint_id: Uuid,
    pub values: BTreeMap<BindingSlotId, BindingAssignment>,
    pub fingerprint: Sha256Digest,
}

pub struct DeploymentBindingSet {
    pub runtime: RuntimeBindingSet,
    pub release_id: Uuid,
    pub environment_id: Uuid,
    pub ingress: Vec<IngressBinding>,
    pub policy: DeploymentPolicyOverrides,
    pub fingerprint: Sha256Digest,
}

pub enum BindingValueRef {
    Model(ModelBindingRef),
    Credential(VaultCredentialRef),
    ManagedService(ManagedServiceRef),
    ExternalService(ExternalServiceRef),
    Configuration(NonSecretValue),
}

pub struct BindingAssignment {
    pub values: Vec<BindingValueRef>,
}
```

Run and Preview records store the serialized `RuntimeBindingSet`; the JSONB
deployment column stores the serialized, versioned `DeploymentBindingSet`.
JSONB is storage, not an untyped contract. Each slot is validated against the
resolved entrypoint requirement and workspace ownership; deployment additionally
validates environment ownership. Secret-bearing values are vault references,
never plaintext. Runtime launch resolves them to scoped, short-lived handles.
Normal secret rotation may retain the same binding reference; an environment
that requires version-pinned secrets records that version in the vault
reference.

Each `ProtocolRequirement` has stable identity and declares exposure semantics:
HTTP/SSE/WebSocket, A2A, ACP, AWP, or generated-target runtime protocol;
supported version range; capabilities; content mapping; discovery; streaming;
callbacks; associated activation IDs; and required authentication class.
`IngressBinding` refers to those stable protocol/activation IDs and supplies
environment facts: host/path, certificate, concrete auth policy,
issuer/audience/scopes, allowed origins and networks, body limits, rate limits,
tenancy routing, retry/deduplication policy, and protocol-specific service
bindings. Route collisions and incompatible protocol versions block deployment.

Webhook verification secrets, OIDC client material, ACP process credentials,
AWP subscription management, and A2A authorization follow the same vault and
workspace rules. Read-only discovery endpoints do not imply that invocation or
subscription-management endpoints may be anonymous.

Changing bindings, ingress, scaling, health policy, or environment limits
creates a new deployment revision and fingerprint; it does not mutate the
release. Promotion revalidates the same release/build/entrypoint manifest against
the destination environment. Rollback restores the complete prior deployment
revision, including its binding references and ingress policy.
Checksums and fingerprints are computed over normalized payloads excluding their
own checksum/fingerprint field.

### 3.8 Policy ownership and effective runtime configuration

Configuration is resolved deliberately rather than with generic last-write-wins
merging:

1. Component definitions supply intrinsic behaviour and minimum requirements.
2. Workflow and team definitions supply topology, state, and interaction rules.
3. Entrypoints supply public interface, activation, session policy, and authorable
   invocation defaults/ceilings.
4. The snapshot target fixes the supported capability set.
5. Tenant entitlements and workspace policy impose permissions and ceilings.
6. Environment/deployment policy supplies infrastructure and may tighten limits.
7. A request selects allowed options and contributes run-scoped state.

Later layers may deny a capability, reduce a limit, require more confirmation,
or disable payload capture. They may not weaken an upstream security rule,
increase a tenant entitlement, add an undeclared tool/service, or change release
semantics. The resolved effective policy and its source layers are inspectable
and included in session/audit metadata.

Team relationships own exact handoff and delegation allowlists; an entrypoint or
environment may only reduce their reach or transfer/invocation budgets. Agent
`HistoryPolicy` owns whether a model sees conversation history; an entrypoint can
cap how many persisted events are loaded but cannot enable history for an agent
that excludes it.

Per-run state includes authenticated request context, cancellation token,
function-call confirmation decisions and argument fingerprints,
invocation-scoped permitted toolsets, computed transfer targets/parent, and
provider-created cache identifiers. These values are never persisted in the
project or release. Confirmation policies are releasable; approval decisions are
not.

### 3.9 Second-pass ADK-Rust 2.0 capability audit

The canonical model does not need one top-level component for every crate, but
every executable capability needs a deliberate home. This second pass covers
all published 2.0.0 crates that affect Studio authoring, target generation,
preview, or deployment:

| ADK surface | Canonical home and decision |
| --- | --- |
| `adk-agent` | Complete `AgentSpec` variants and agent policies in section 3.1 |
| `adk-graph`, `adk-action` | Declarative and functional `WorkflowSpec`, complete graph policies, all 14 action schemas, and honest sub-mode compatibility blockers in section 3.2 |
| `adk-realtime`, `adk-audio` | First-class `Realtime` agent plus media requirements; codec, STT/TTS, VAD, mixer/pipeline, avatar, and provider support are target capabilities. Defined-but-unimplemented audio formats must block generation |
| `adk-core`, `adk-runner` | Entrypoint `InvocationPolicy`, effective-policy resolution, and the explicit release/run-state split in sections 3.5 and 3.8; callback/plugin pipelines, invocation identity, cancellation, confirmation, transfer, caching, compaction, and ordered events |
| `adk-session` | Resolver-bound `SessionPolicy` plus a session binding requirement; production supports platform PostgreSQL/Redis policy and encryption/key rotation. SQLite, MongoDB, Neo4j, Firestore, Vertex, and other published backends are target capabilities, not embedded connection strings |
| `adk-tool`, `adk-rust-macros` | `ToolDefinition` covers function/stateful tools, generated `#[tool]` functions, provider-native tools, agent/graph/node adapters, and code tools. `ToolsetDefinition` covers composition and dynamic discovery |
| MCP in `adk-tool` | Local stdio and remote HTTP transports, authentication requirements, protocol negotiation, long-running tasks, reconnect policy, and multi-server lifecycle; commands and credentials are deployment bindings |
| `adk-skill` | `SkillRequirement` plus selection threshold/limit, resolution strategy, injection budget, allowed-tool filtering, and pinned source integrity |
| `adk-plugin`, `adk-retry-reflect` | Version-pinned `PluginRef` with priority, configuration schema, run/user/event/agent/model/tool hook declarations, interception permissions, and optional typed shared state |
| `adk-guardrail` | Input/output `GuardrailDefinition`, severity/action policy, PII redaction, content filtering, schema validation, and extension guardrails |
| `adk-memory`, `adk-rag` | `MemoryRequirement` and reusable knowledge/retrieval requirements: embedding model, chunker, vector store, reranker, search policy, scope, and ingestion source. Project/workspace scope is mandatory |
| `adk-artifact` | `ArtifactRequirement` and versioned, scoped artifact references. In-memory/file implementations are local profiles; Enterprise resolves private S3-backed storage |
| `adk-code`, `adk-sandbox`, `adk-devtools`, `adk-browser` | Code/tool execution requirements plus a fail-closed sandbox policy for language, backend, CPU/memory/time, output, filesystem, environment, process, and network access. Devtools and browser access are toolsets with scoped workspace/endpoint policy |
| `adk-managed` | Managed target emitter and runtime policy, including provider-neutral events, monotonic replay, resume, client-executed tool parking, and injected session/memory/sandbox services. Its stock in-memory checkpointing is insufficient for process-loss durability |
| `adk-server` | HTTP/SSE/WebSocket serving and A2A exposure; its `RemoteA2aAgent` supplies the concrete A2A client-side `Remote` agent. `YamlAgentDefinition` is another import/export format, not a second canonical schema |
| `adk-acp` | ACP client-as-tool and agent-server protocol exposure, capability negotiation, session lifecycle, modes/configuration/commands, permission requests, streaming, and client-supplied MCP toolsets |
| `adk-awp` | AWP discovery/capability manifest, authorization, consent, health state machine, rate limiting, requester detection, and event subscriptions. These are protocol/deployment policies, not agent kinds |
| `adk-computer-use` | Computer-use tool/policy package with capability discovery, leases and target reservations, scoped approvals, action preview, provenance/evidence, receipts, and evaluation. Mutating actions require resumable human approval |
| `adk-payments` | Payment tool/policy package with durable journal, protocol references/evidence, checkout/order/payment state machines, delegation limits, intervention, and payment-specific guardrails. It is never a generic HTTP action |
| `adk-eval` | `EvaluationSuite` supports scripted turns, tool trajectories, response/embedding/LLM/rubric criteria, safety/hallucination checks, cost/latency, trace analysis, baselines, human annotation, A/B comparison, generated cases, and multi-turn metrics |
| `adk-telemetry` | Target telemetry requirement and normalized spans/events for model, tool, graph, token, cost, and latency data; payload capture is redacted, bounded, and disabled by default |
| `adk-deploy` | The resolved entrypoint manifest and typed deployment binding set emit a validated deployment manifest covering build, scaling, health, strategy, services, secret refs, environment, telemetry, auth, guardrails, realtime, A2A, graph, plugins, skills, interaction, and source provenance |
| `adk-auth` | Platform role/RBAC and audit policy at API/runtime boundaries. It is resolved from authenticated tenant context, never authored as a role bypass in a project |
| Provider, umbrella, and SDK crates | `adk-rust`, `adk-model`, `adk-gemini`, `adk-anthropic`, `adk-enterprise`, and CLI crates are re-exports, resolvers/adapters, or operational clients. Their capability/version matrices are build inputs rather than new component kinds |

The snapshot resolver produces a machine-readable capability manifest from these
requirements. Each target profile answers `supported`, `unsupported`, or
`requires_binding` for every item. “The crate has a public struct for it” is not
accepted as `supported`; an emitter and executable smoke test are required.

## 4. Persistence and concurrency

### 4.1 Draft revisions

`studio_projects` stores project identity and ownership. Project content is
stored in immutable revisions rather than overwriting one JSON column without a
revision check.

```text
studio_projects
  id, workspace_id, name, description, current_revision,
  pipeline_strategy_json, pipeline_revision,
  created_by, created_at, updated_by, updated_at

studio_project_revisions
  id, project_id, workspace_id, revision, schema_version,
  executable_checksum, document_json, layout_json,
  created_by, created_at
```

Saving requires `If-Match: <revision>` or an equivalent revision field. A stale
save returns `409 Conflict` with the current revision metadata; it never silently
overwrites a newer edit. Autosave may initially send the complete document, but
the server applies the revision check transactionally.

Every query contains `workspace_id`. Every create or revision records the real
authenticated user ID from `TenantContext`.

### 4.2 Snapshots, releases, and builds

```text
studio_execution_snapshots
  id, project_id, workspace_id, project_revision, target, options_json,
  snapshot_checksum, source_checksum, dependency_lock_checksum,
  snapshot_artifact_id, retention, expires_at, promoted,
  active_session_count, created_by, created_at

studio_execution_snapshot_idempotency
  workspace_id, idempotency_key, snapshot_id, snapshot_checksum, created_at

studio_releases
  id, snapshot_id, project_id, workspace_id, version, name,
  provenance_json, gate_evidence_json, acknowledgements_json,
  created_by, created_at

studio_release_builds
  workspace_id, release_id, build_id, artifact_checksum, created_at

studio_builds
  id, snapshot_id, release_id, workspace_id, target_kind,
  executor_kind, target_config_json,
  status, source_artifact_id, output_artifact_id, checksum_sha256,
  toolchain, logs_artifact_id, started_at, finished_at, created_by
```

Execution snapshots and releases are immutable. `release_id` on a build is
optional because a Simple run may build an ephemeral snapshot before publication;
publishing that exact snapshot associates compatible existing builds without
changing them. Build retries create new build records. A successful build is
content-addressable by snapshot checksum, target configuration, toolchain, and
dependency lock, allowing safe reuse across Run, Preview, and Deploy.

Ephemeral snapshot cleanup may remove only snapshots and artifacts that were
never promoted, have no active sessions, and are past retention. Promoting a
snapshot to a release clears its expiry transactionally. Pipeline strategy
changes use optimistic `pipeline_revision` checks and are audit-logged, but do
not create executable project revisions.

The snapshot artifact contains the pruned canonical source, complete dependency
lock, and entrypoint manifests. Keeping these immutable documents in private
artifact storage avoids duplicating large JSON values in the searchable
PostgreSQL index. Idempotency claims are separate rows so multiple operation
keys may safely resolve to the same content-addressed snapshot.

### 4.3 Deployments

The target model needs an explicit deployment entity:

```text
studio_deployments
  id, workspace_id, agent_id, agent_version_id, release_id, build_id,
  entrypoint_id, entrypoint_manifest_checksum, environment_id, status,
  binding_set_json,
  binding_fingerprint, deployment_revision,
  previous_deployment_id, deployed_by, deployed_at, updated_at
```

`binding_set_json` is the serialized, schema-versioned
`DeploymentBindingSet` from section 3.7, including ingress and policy overrides;
it is not arbitrary user JSON. The fingerprint covers normalized binding
references and non-secret configuration, never resolved secret values.

The durable Enterprise registry entity gains `source_project_id` and
`source_entrypoint_id`, with a unique constraint on `(workspace_id,
source_project_id, source_entrypoint_id)`. Display name and entrypoint key are
metadata, not lookup identity. Each immutable agent version records the release,
build, entrypoint ID, entrypoint-manifest checksum, and artifact checksum that
created it.

An agent version is immutable and points to a target artifact associated with a
durable release. A deployment relates that version to an environment. Promotion
creates another deployment; it does not mutate the agent's environment.
Rollback changes the environment's active deployment to a previous verified
record and preserves history.

The current `Agent.environment_id` and legacy deployment routes remain
compatibility views. `studio_deployments` is the source of truth for Studio
release revisions and health-gated environment state.

## 5. Validation and resolution

Validation returns structured findings with stable codes, severity, component
ID, field path, message, and optional fix. It runs in ordered layers:

1. **Schema:** ranges, stable keys/IDs, content and error contracts, required
   values, identifier validity, and structured JSON schemas.
2. **References:** all local/package references resolve; exact package versions,
   checksums, access, compatibility, and revocation policy validate.
3. **Topology:** entrypoints are reachable; no unsupported cycles or dangling
   ports; workflow rules hold; team roots, directed interaction allowlists,
   topology constraints, recursion, and execution budgets are valid.
4. **ADK semantics:** selected primitives, models, tools, skills, guardrails,
   services, protocols, resolved team-member roles, and every contextual
   `RunnableRole` compose correctly.
5. **Target compatibility:** every reachable construct has an emitter and
   runtime implementation for the chosen target.
6. **Bindings:** the reachable entrypoint graph produces non-conflicting model,
   credential, session, memory, artifact, checkpoint, RAG, MCP, sandbox, and
   network slots with stable IDs.
7. **Activation and ingress:** activation IDs, trigger delivery, content mapping,
   protocol versions, authentication class, and target exposure are coherent;
   deployment adds collision-free environment routes and concrete auth.
8. **Entitlements and policy:** tenant capabilities and workspace policy permit
   authoring, building, previewing, and deploying the selected features.
9. **Security:** package provenance, authored code, MCP programs, network access,
   filesystem access, secret references, and confirmation policies pass platform
   constraints.

Draft editing may continue with findings. Run, Preview, and release publication
refuse unresolved errors. Destination policy decides which warnings require
acknowledgement; durable acknowledgements are stored on the release or operation
evidence rather than in the executable snapshot.

Target validation must never repair a project by substituting another agent,
tool, provider, guardrail, service, or execution policy.

## 6. End-to-end pipeline

```mermaid
flowchart LR
    D["Mutable project revision"] --> V["Validate and snapshot"]
    V --> M["Managed package"]
    V --> L["Local build worker"]
    V --> P["Platform build worker"]
    V --> C["External CI"]
    M --> RUN["Run or Preview"]
    L --> RUN
    P --> RUN
    C --> RUN
    V --> T["Optional evaluation gates"]
    RUN --> R["Optional or automatic durable release"]
    T --> R
    R --> E["Enterprise or external deployment"]
    E --> S["Pinned runtime session"]
    S --> O["Events, traces, cost and audit"]
    E --> K["Optional promote or rollback"]
```

The arrows are available operations, not a required linear sequence. Simple
invokes the shortest valid path automatically; Platform exposes selected steps;
Governed adds required gates; External replaces build and/or deployment with a
verified developer-owned system.

### 6.1 Authoring pipeline

1. UI loads a project revision and its layout.
2. Commands mutate agents, workflows, teams, tools, declared requirements,
   entrypoints, or presentation. Environment binding values are not draft data.
3. Local pure validation provides immediate findings.
4. Autosave sends the expected revision.
5. Server revalidates structural invariants, persists a new revision, emits an
   audit event, and returns the new revision number.
6. A conflict preserves the local edit and offers reload or an explicit merge.

Undo and redo operate on UI commands. Server revisions remain append-only so an
earlier revision can be restored through a new audited revision.

### 6.2 Test pipeline

1. An evaluation suite selects an entrypoint and draft revision.
2. Scripted tests execute deterministically without provider credentials.
3. Optional live or judge-backed tests require explicit user action, entitlement,
   budgets, and credential bindings.
4. Results persist against project revision, suite version, runner version, and
   selected preview binding-set fingerprint.
5. Baselines are persisted in PostgreSQL, never process memory.

Tests do not imply deployability. Snapshot target validation and any required
build remain separate operations, even when Simple runs them automatically.

### 6.3 Snapshot and release pipeline

1. Run, Preview, Release, or Deploy requests an execution snapshot for an exact
   project revision and one or more target profiles.
2. The selected local or Enterprise host resolves package and runnable
   references, lowers reachable teams to the versioned portable ADK-Rust
   `TeamSpec`, creates locked component references, and creates a dependency
   lock.
3. Full validation and required evaluation gates run.
4. The host serializes the canonical executable snapshot, including resolved
   portable team specifications and one `ResolvedEntrypointManifest` per
   selected entrypoint/target, separately from layout.
5. Snapshot and manifest are written to the local cache or private artifact
   store; a Simple Run marks them ephemeral.
6. When publication is explicit or required by Deploy, a release row points to
   that exact snapshot and records version, author, provenance, gate evidence,
   and acknowledgements.

Creating a snapshot is idempotent for the same project revision, dependency
lock, and snapshot options. Publishing is idempotent for the same snapshot and
release version. Publication never regenerates source.

### 6.4 Build pipeline

For a managed target, the emitter validates and writes a versioned managed
definition. No Cargo process runs.

For a native Rust target, the selected executor can be local, Enterprise, or
external CI.

The local and Enterprise executors follow the same worker contract. A local
worker may be launched by the desktop or local Studio service, but remains a
separate sandboxed process rather than running generation or Cargo inside the
API process:

1. The selected local or Enterprise orchestrator launches/enqueues a build
   command containing artifact IDs, never secrets.
2. The ephemeral worker loads the checksum-verified execution snapshot from the
   configured local cache or private artifact store.
3. Emitter consumes the already-resolved ADK-Rust `TeamSpec` and produces
   source, `Cargo.toml`, lockfile, binding-free deployment-manifest template,
   and protocol adapter. It does not resolve mutable project references,
   include environment binding values, or generate a separate team runtime.
4. Worker builds with pinned ADK/toolchain versions in `adk-sandbox` policy.
5. Worker runs compile tests and a provider-free protocol smoke test.
6. Worker produces source and binary bundles, checksums, SBOM/provenance, and
   redacted logs.
7. Artifacts are written to the configured local cache or private S3 store;
   build status changes transactionally.

Workers have no production database credentials and no tenant vault access.
Network access is restricted to approved dependency registries and configured
build services.

The checked-in local worker entry point is `--studio-pipeline-build-worker`;
the durable ECS entry point is `--studio-build-job`. Local Studio launches the
former with an allowlisted environment. Enterprise writes the same secret-free
request to its build-job access point and starts one Fargate task without
API-process Cargo execution. A queued/building contract remains non-successful
until the API reconciles and persists its verified worker result.

An external executor receives a locked source export or snapshot artifact and a
challenge containing the expected checksum. To become a platform-verifiable
build it returns the output artifact, snapshot checksum, toolchain/dependency
identity, test/protocol results, SBOM, provenance/attestation, and signature.
Enterprise verifies these against workspace policy and may run its own protocol
smoke test. An unverified external artifact can still be downloaded and used by
the developer, but cannot be represented as a verified Enterprise build.

### 6.5 Preview pipeline

1. Run or Preview selects a successful snapshot target and resolved entrypoint
   manifest; Simple chooses or creates it automatically.
2. The orchestrator validates a typed `RuntimeBindingSet` and any optional
   preview environment profile. Enterprise-hosted execution also validates
   `AgentSessions`, target-specific entitlements, and quota.
3. A Run/Preview session record pins the build, entrypoint manifest checksum,
   binding-set fingerprint, and any preview ingress policy.
4. Managed targets start through `adk-managed`; native targets start in an
   execution worker using `adk-sandbox::ProcessBackend`.
5. Scoped, short-lived credential handles are injected at launch.
6. Browser sends turns through the API and receives replayable SSE events.
7. Stop, cancel, interrupt, resume, and state inspection operate on that session.

The interactive Console shows real runtime events. Scripted test output remains
in the Tests surface.

### 6.6 Deployment pipeline

1. User or Simple automation selects a successful build, resolved entrypoint
   manifest, environment, and typed binding set.
2. If the snapshot is not yet published, Deploy first creates a durable release
   pointing to that exact snapshot; environment policy may require additional
   gates before publication or activation.
3. API validates workspace ownership, deployment entitlement, environment policy,
   every required slot, ingress policy, quotas, and artifact/manifest checksums.
4. Transaction creates or locates the Enterprise registry entity by stable
   `(workspace_id, project_id, entrypoint_id)` identity, creates an immutable
   agent version, and creates a pending deployment revision.
5. Deployment worker starts or updates the target and runs health checks.
6. Only a healthy target becomes the environment's active deployment.
7. The previous deployment remains addressable for rollback.
8. Every transition is audit-logged and emits platform analytics/telemetry.

For developer-owned deployment, Studio can stop after source/artifact export or
record a self-attested external deployment receipt containing artifact checksum,
target identity, endpoint, timestamp, and the controller's signature. The key is
the controller's own, so the receipt is a record, never evidence: Studio does
not claim external deployment success from a receipt, a browser redirect, or an
unverified URL.

Browser callbacks and generated file lists are never evidence of deployment.

### 6.7 Runtime and observation pipeline

Every session pins `workspace_id`, snapshot ID/checksum, target package or build
ID, entrypoint manifest checksum, binding-set fingerprint, authenticated
subject, and effective-policy fingerprint. An Enterprise deployed session also
pins the release, registry agent/version, deployment ID/revision, and
environment. A local or externally hosted session records its origin and a
nullable verified external receipt instead of inventing Enterprise deployment
identity. Events cover:

- session lifecycle;
- input/output chunks;
- model and tool activity;
- delegation and handoff;
- workflow node transitions;
- state changes and checkpoints;
- interrupts and confirmations;
- token, latency, and cost measurements; and
- errors with redacted metadata.

Session events are persisted and replayable. Live streaming is a view over the
same ordered event log, not a separate source of truth.

## 7. Generated-target runtime contract

Generated targets implement one versioned generated-target runtime protocol
owned by ADK Studio/Enterprise and built from ADK `Content`, `Event`, session,
interrupt, and cancellation semantics. AWP is an optional public protocol
exposure; it is not the control protocol used to supervise generated processes.
Runtime-protocol transports may differ:

- newline-delimited messages over stdin/stdout for a sandboxed local process;
- HTTP/WebSocket for an independently hosted target; and
- an in-process adapter for a managed definition.

Required commands include handshake, describe entrypoints, start session, send
input, cancel, interrupt response, resume, health, and graceful shutdown.

Required events include session started, trace, thinking, output chunk, tool
call, tool result, state change, interrupt, response, failure, and completed.

The API translates protocol events into the existing Studio SSE event envelope
during migration. Once all consumers use the same contract, the compatibility
translation can be retired.

A generated target is considered Studio-compatible only when the protocol smoke
suite can launch it, discover the requested entrypoint, complete a provider-free
scripted turn, cancel a session, and shut it down cleanly.

## 8. Service boundaries

```mermaid
flowchart TB
    UI["Studio UI"] --> API["Enterprise API / Studio routes"]
    UI -. "standalone mode" .-> HOST["Local Studio host"]
    API --> CORE["adk-studio-core"]
    HOST --> CORE
    API --> PG[("PostgreSQL")]
    API --> REDIS[("Redis queues and live coordination")]
    API --> S3[("Private S3 artifacts")]
    HOST --> LOCAL["Local sandbox worker"]
    LOCAL --> CACHE[("Local artifact cache")]
    REDIS --> BUILD["Enterprise ephemeral build worker"]
    BUILD --> S3
    EXT["Developer CI/CD"] --> VERIFY["External evidence verifier"]
    VERIFY --> API
    API --> MANAGED["Managed runtime"]
    API --> EXEC["Sandbox execution worker"]
    EXEC --> S3
    MANAGED --> EVENTS["Session event store"]
    EXEC --> EVENTS
    API --> EVENTS
```

### Responsibilities

| Component | Owns | Must not own |
| --- | --- | --- |
| Studio UI | editing, canvas, local findings, status views | secrets, entitlement decisions, build execution |
| Local Studio host | standalone persistence and orchestration with simple defaults | pretending to be an Enterprise environment or embedding untrusted execution |
| Studio API | auth, workspace scope, commands, orchestration, audit | Cargo, untrusted runtime code |
| `adk-studio-core` | schema, resolver, validation, migration, manifests, emitter interfaces | database, HTTP, AWS |
| Local worker | isolated generation, build, package, smoke, and local run | host-process execution, production DB or platform identity |
| Enterprise build worker | deterministic generation/build/package/smoke | tenant secrets, production DB |
| External evidence verifier | checksum, signature, provenance, protocol, and deployment-receipt verification | trusting caller assertions, running customer CI, claiming deployment without evidence |
| Execution worker | sandboxed native preview/runtime | authoring persistence, billing decisions |
| Managed runtime | managed-definition execution and sessions | graph fallback or silent feature removal |
| Enterprise registry | agent identity and immutable versions | mutable Studio drafts |
| Deployment service | environment activation, health, promotion, rollback | source editing |

## 9. Studio API contract

The canonical application API should live under `/api/v1/studio`. The UI may
remain served at `/studio/`. Temporary `/studio-next/api` aliases are migration
compatibility only.

| Method | Route | Purpose |
| --- | --- | --- |
| `GET/POST` | `/projects` | List or create project metadata and first revision |
| `GET/PATCH/DELETE` | `/projects/{project_id}` | Project metadata lifecycle |
| `GET/PUT` | `/projects/{project_id}/document` | Load or save with revision precondition |
| `GET/PUT` | `/projects/{project_id}/pipeline` | Read or change audited operational strategy with revision precondition |
| `GET` | `/projects/{project_id}/revisions` | Revision metadata, newest first, cursor-paginated (`limit` 1–100, default 50; `cursor`; `{items, next_cursor, has_more}`). *Implemented.* |
| `GET` | `/projects/{project_id}/revisions/{revision}` | One full revision. *Implemented.* |
| `POST` | `/projects/{project_id}/revisions/{revision}/restore` | Restore through a new revision |
| `POST` | `/projects/{project_id}/validate` | Full structured findings |
| `POST` | `/projects/{project_id}/eval-runs` | Run scripted or explicitly live tests |
| `POST/GET` | `/projects/{project_id}/snapshots` | Create/reuse or list immutable execution snapshots |
| `GET` | `/snapshots/{snapshot_id}` | Load the self-contained snapshot and immutable artifact metadata |
| `GET` | `/snapshots/{snapshot_id}/entrypoints/{entrypoint_id}` | Resolved interface, activations, requirements, capabilities, and checksum |
| `POST/GET` | `/snapshots/{snapshot_id}/builds` | Request or list target packages/builds for any selected executor |
| `POST/GET` | `/projects/{project_id}/releases` | Publish a snapshot durably or list releases |
| `GET` | `/releases/{release_id}` | Release manifest and requirements |
| `GET` | `/releases/{release_id}/entrypoints/{entrypoint_id}` | Release view of its immutable snapshot entrypoint manifest |
| `GET` | `/releases/{release_id}/builds` | List compatible builds for the release's underlying snapshot |
| `GET` | `/builds/{build_id}` | Build state and artifact metadata |
| `GET` | `/builds/{build_id}/events` | Replayable build event stream |
| `POST` | `/external-builds` | Register artifact, checksum, provenance and conformance evidence. *As implemented, the build stays `unverified` and its evidence is `self_attested`, so it can never be previewed, released, or deployed; see `pipeline-build-contract.md`.* |
| `POST` | `/runs` | Simple orchestration: snapshot, resolve/build if necessary, and start a local/preview session |
| `POST` | `/preview-sessions` | Start preview from a successful build |
| `GET` | `/projects/{id}/preview-candidates` | List successful conformant builds eligible for Preview |
| `POST` | `/preview-sessions/{id}/turns` | Send a real turn |
| `GET` | `/preview-sessions/{id}/events` | Replay/SSE runtime events |
| `GET` | `/preview-sessions/{id}/state` | Reconstruct visible state from ordered deltas |
| `POST` | `/preview-sessions/{id}/{action}` | Stop, cancel, interrupt response, resume |
| `POST` | `/preview-session-cleanup` | Persist expiry and release snapshot pins |
| `POST` | `/deployments/validate` | Validate a typed binding set and ingress without changing an environment |
| `POST/GET` | `/deployments` | Create or list release deployments and revisions |
| `POST` | `/deployments/{id}/promote` | Deploy same version to next environment |
| `POST` | `/deployments/{id}/rollback` | Activate recorded predecessor |
| `POST` | `/releases/{id}/templates` | Publish a versioned project template |
| `POST` | `/releases/{id}/components` | Publish selected reusable components |

Mutations use the authenticated `TenantContext`; request bodies never supply a
trusted workspace or author ID. Long operations return `202 Accepted` plus an
operation ID. Idempotency keys protect snapshot, release, build, run, evidence
registration, and deployment creation.

## 10. Templates and reusable components

### Project templates

A template version consists of:

- catalog metadata;
- immutable source release;
- compatible Studio schema range;
- required platform capabilities;
- credential and service requirements;
- supported target profiles; and
- verification status.

Opening a template clones its release snapshot into revision 1 of a new project
and records provenance. Metadata-only catalog rows remain explicitly
`stub`/`coming_soon` and cannot be deployed.

### Component packages

Agents, workflows, teams, tools, and runtime-service requirements can be
published as versioned component packages. The package contains only the
selected roots and their reachable local and exact package dependencies. A
consumer installation appends a project revision containing an exact package,
version, and export reference. Updating references is an explicit upgrade that
appends another revision and reports the number of changed references; existing
revisions and snapshots remain unchanged.

The checked-in registry is workspace-visible. Its package JSON and checksums are
immutable; allowed, yanked, denied, and revoked access policy is stored
separately. Yanked releases resolve for existing pins but are excluded from new
selection. Denied and revoked releases fail snapshot resolution. Canonical API
operations live under `/api/v1/studio/component-packages` and the project-scoped
publish, install, and upgrade routes.

A reusable workflow is not automatically a skill, and a `.skill.md` file is not
a component registry record.

## 11. Security, isolation, and entitlements

All Studio and worker operations preserve the platform's primary invariants:

- Every database row and query is scoped to `workspace_id`.
- Every mutation carries the authenticated user and emits an audit event.
- Secret values remain in the credential vault; projects carry requirement IDs
  and deployments carry credential bindings.
- Build workers receive no provider or vault credentials.
- Runtime workers receive scoped, short-lived handles rather than stored secret
  values.
- Authored code is built and executed only in sandboxed workers with explicit
  CPU, memory, filesystem, process, and network policy.
- MCP program discovery and execution use an allowlist and scoped credentials.
- Artifacts, logs, eval results, releases, builds, sessions, and deployments are
  workspace-scoped.

The API is the entitlement boundary. Recommended capability mapping:

| Operation | Capability |
| --- | --- |
| Open/edit/save Studio | `visual_builder` |
| Use project templates | `templates` |
| Author or build custom code | `custom_code` |
| Create teams | `team_management` |
| Attach skills | `agent_skills` |
| Use vault-backed bindings | `credentials_vault` |
| Store build/release artifacts | `artifacts` |
| Start live preview/session | `agent_sessions` |
| Publish entrypoint to registry | `agent_registry` |
| Use managed target | `managed_agents` |
| Deploy/promote/rollback | `environments` plus target capabilities |

Plan capability records remain canonical. A process-wide
`STUDIO_NEXT_CAPABILITIES` value cannot represent tenant entitlement.

## 12. Audit and observability

Audit events are append-only and emitted for project creation, revision save,
restore, pipeline-strategy change, snapshot creation/promotion, release, build
request/cancel, external evidence registration, live test, Run/Preview
start/stop, template or component publication, deployment, promotion, and
rollback.

Audit metadata contains IDs, checksums, statuses, and policy outcomes; it excludes
project source, prompts, credentials, request bodies, and generated code.

Operational telemetry links these identifiers:

```text
request_id -> project_revision -> snapshot_id -> build_id -> session_id
                                      |             |
                                      |             +-> external build receipt
                                      +-> release_id -> agent_version_id
                                                     -> deployment_id -> session_id
                                      +-> external deployment receipt
```

Build and runtime logs are structured, redacted, bounded, and stored as private
artifacts. Analytics failures remain best-effort and cannot change product
operations.

## 13. Migration and cutover

### Stage 0 — stop semantic drift

- Keep the current Enterprise Builder on legacy Studio.
- Mark `studio-next` actions accurately: Generate, Scripted tests, Preview plan.
- Do not expose Deploy, template publish, or reusable-node publish as successful
  operations until they create persistent records.
- Fix authenticated author propagation and prevent production mounting until its
  persistence path is integration-tested.

### Stage 1 — establish the canonical core

- Introduce the canonical project/component schema and generated TypeScript
  contract.
- Add v1 and `studio-next` importers which return both a document and a migration
  report.
- Build a field-by-field semantic migration matrix from real v1 fixtures.
- Reject imports when an executable setting has no canonical mapping; offer an
  explicit archived-source attachment rather than dropping it.
- Implement revisioned project persistence and optimistic concurrency.

### Stage 2 — restore complete authoring

- Move the new visual shell onto the canonical schema.
- Restore agent, workflow, and team CRUD; node deletion and duplication;
  copy/paste; undo/redo; multi-workflow navigation; and configuration panels.
- Port v1 tools, action panels, vault bindings, skills, guardrails, and provider
  settings against canonical references.
- Add inspectors for state channels/reducers, conditional routers, node graph
  policies, checkpointing, interrupts, subgraphs, streaming, and functional
  workflow source; the canvas alone is not a complete graph editor.
- Replace every placeholder emitter with a real emitter or blocker.

### Stage 3 — simple run and progressive pipelines

- First restore v1's one-click Run: automatically create an immutable snapshot,
  choose the compatible managed/local executor, and start a real session without
  asking the developer to configure releases or deployment.
- Add persisted evaluation baselines and immutable execution snapshots; make
  durable release an explicit action or an automatic prerequisite of Deploy.
- Add managed-definition and native-Rust target emitters plus local,
  Enterprise-worker, and externally verified build paths.
- Deploy the isolated Enterprise build worker and artifact/provenance pipeline.
- Implement the generated-target protocol adapter.
- Connect v1's useful session, SSE, interrupt, state, and timeline behaviour to
  snapshot-backed Run and explicit Preview sessions.
- Add the Advanced pipeline surface only after Simple Run works end to end.

### Stage 4 — Enterprise deployment

- Introduce environment-specific deployment records.
- Create real artifacts and immutable agent versions from successful builds.
- Run health-gated activation, promotion, and rollback.
- Unify the template and reusable-component registries around releases.

### Stage 5 — cutover and removal

- Build the canonical Studio UI into the production image at `/studio/`.
- Point the Console Builder to that route behind a tenant feature flag.
- Migrate projects workspace by workspace with reports and rollback copies.
- Remove `/studio-next`, its schema, and duplicated runtime only after all parity
  gates pass.

## 14. Cutover gates

The new Studio cannot replace v1 until automated tests prove all of the following:

1. Every v1 agent type and supported setting either migrates semantically or is
   rejected with a precise report.
2. Every visible palette item has schema, inspector, validation, emitter, runtime,
   and round-trip coverage.
3. Agent, workflow, and team entrypoints each complete real live inference in
   Studio.
4. A native generated target passes the versioned runtime protocol suite and
   completes a Studio preview session.
5. A managed definition and a native target can each deploy to an environment and
   start an Enterprise session.
6. Run, Preview, and deployment report the same snapshot checksum, compatible
   artifact checksum, and entrypoint; a release ID is additionally present when
   the snapshot has been durably published.
7. Promotion preserves the previous environment deployment and rollback restores
   it without deleting history.
8. Project, release, build, artifact, session, template, and deployment isolation
   is tested with two workspaces.
9. Every mutation is audit-tested and no generated artifact or event leaks a
   secret.
10. The production container contains the canonical UI and no runtime Cargo
    dependency.
11. Every declarative `adk-graph` feature in section 3.2 round-trips through
    save/reload, emits or blocks by target with a stable reason, and has a
    provider-free execution test.
12. All 14 action variants and every sub-mode round-trip. Available sub-modes
    execute in the target smoke suite; published placeholders are rejected
    before execution or publication rather than failing during a customer run.
13. Every supported team topology compiles through the portable ADK-Rust team
    API and passes provider-free tests for directed handoff/delegation,
    invocation budgets, concurrency, state/artifact merging, failures,
    deadlines, and cancellation. Studio contains no independent team executor.
14. Local and package references resolve to checksum-verified locks; a build
    succeeds from the execution snapshot with package/project stores
    unavailable, and a role-incompatible runnable is rejected before execution
    or publication.
15. Text, structured, file/media, event, and realtime entrypoint contracts emit
    or block accurately. Manual, API, webhook, schedule, event, file-watch, and
    realtime activations round-trip and cannot degrade to no-op graph nodes.
16. Typed binding and ingress validation rejects missing, conflicting,
    cross-workspace, plaintext-secret, route-collision, and protocol-version
    cases. Promotion revalidates the destination; rollback restores the prior
    binding and effective-policy fingerprints.
17. A new project reaches its first real Run through the Simple path without
    release, build-executor, environment, or deployment configuration.
18. Changing pipeline strategy leaves the executable snapshot checksum
    unchanged. Local, Enterprise, and external builds verify the same snapshot,
    and destination governance can block promotion without blocking local Run.

These paths are all required evidence; none is the mandatory product journey:

```text
simple:
create agent -> Run

external:
create project -> snapshot/export -> developer CI -> verify build/receipt

representative governed path:
create agent
-> compose it into a workflow
-> compose the workflow into a team
-> run scripted tests
-> release
-> build native target
-> run real Studio preview
-> deploy to development
-> run Console session
-> promote
-> rollback
```

## 15. Test architecture

| Layer | Required evidence |
| --- | --- |
| Schema | Rust/TypeScript fixtures, version rejection, executable/layout checksum separation |
| Migration | Golden full-feature v1 and `studio-next` fixtures with semantic reports |
| Resolver | authored-to-locked local/package references, exact pins, checksums, package access/revocation, role compatibility, cycles, transitive dependencies, and offline release rebuild |
| Validation | every stable finding code plus clean examples |
| Pipeline strategies | zero-configuration Simple Run; editable presets; unchanged snapshot checksums; local, Enterprise, and external executor equivalence; destination-only governance |
| Entrypoints | stable ID/key publication, interface and error contracts, multimodal/stream compatibility, every activation type, trigger migration, and session identity/lifecycle/concurrency |
| Bindings | reachable requirement derivation, stable slot coalescing/conflicts, typed binding validation, vault-only secrets, workspace isolation, ingress routes/auth/version/rate limits, policy layering, and fingerprints |
| Team semantics | portable `TeamSpec` round-trip; exact delegate/handoff allowlists; supervisor, delegation, sequential, parallel, router, and hybrid topology compilation; depth/invocation/concurrency budgets; state/artifact merge; context, memory, deadline, cancellation, and failure propagation; recursive-definition rejection |
| Graph semantics | reducers, cycles, parallel super-steps, routing, dynamic goto, subgraphs, child invocation, retry/error recovery, timeouts, fan-in, cache, interrupts, checkpoints, retention, delta, time travel, and every stream mode |
| Actions | golden round-trip fixture for all 14 types, credential redaction, feature/sub-mode capability matrix, executable cases, and explicit placeholder blockers |
| Emitters | every supported primitive/tool/service; unsupported constructs block |
| Build | real locked Cargo build, provider-free smoke, checksum and provenance |
| Protocol | handshake, turn, stream, interrupt, cancel, failure, shutdown |
| Store | PostgreSQL integration, real author FK, revision conflict, workspace isolation |
| API | auth, entitlements, idempotency, audit, status and error contracts |
| Runtime | session pinning, credential handles, resource policy, event replay |
| Deployment | artifact/version/deployment transaction, health gate, promote, rollback |
| E2E | the Simple, external, and governed paths in section 14 |

String assertions and palette-label parity tests may supplement these layers but
cannot satisfy them.

## 16. Resolved product questions

- **Can a project contain multiple deployables?** Yes. Each stable entrypoint ID
  can run independently from the same snapshot and be published/deployed
  independently from its release; its display name is not registry identity.
- **Can teams contain workflows?** Yes. Members use typed runnable references.
- **Can workflows invoke teams?** Yes when the selected target supports it;
  otherwise target validation blocks execution and publication.
- **Is a team a Studio-only feature or an `AgentKind`?** Neither. ADK-Rust owns
  the portable `TeamSpec` and compilation/execution semantics; Studio owns its
  authoring wrapper. The compiled team exposes a root `Agent` but team remains a
  composition type rather than an atomic agent kind.
- **What is the difference between delegation and handoff?** Delegation is a
  bounded call-and-return to a member while the caller remains active. Handoff
  transfers control of the current conversation to another allowed member.
- **Can components be shared across projects?** Yes through immutable,
  version-pinned component packages.
- **Must every developer use Release, Build, Preview, and Deploy?** No. Simple
  presents Save and Run, then performs only the required snapshot, resolution,
  and target preparation automatically. The other operations are available when
  a developer or destination needs them.
- **Can a developer keep an existing CI/CD system?** Yes. Studio exports a locked
  snapshot or source bundle and verifies returned checksums, provenance,
  signatures, protocol evidence, and optional deployment receipts.
- **Can the pipeline strategy change later?** Yes. It is audited operational
  metadata, not executable agent semantics, so changing it does not alter the
  snapshot checksum or require project migration.
- **Does Run mean scripted evaluation?** No. Test is scripted evaluation; Run is
  real inference against an immutable snapshot target. Preview exposes the same
  mechanism with explicit environment-like bindings before deployment.
- **Does Build mean code generation?** No. Generate is an emitter step; Build
  produces and verifies an artifact.
- **Does Deploy mean downloading files?** No. Enterprise Deploy creates an agent
  version and health-gated environment deployment. An external strategy may
  instead export artifacts and optionally register a verified deployment
  receipt.
- **Which runtime is authoritative?** The runtime named by the successful
  snapshot target. Run, Preview, and Enterprise deployment use that target or a
  destination-compatible artifact built from the identical snapshot.
- **Where do credentials and endpoints live?** Releases contain typed binding
  requirements only. Deployments contain environment-scoped references and
  ingress policy; secret values remain in the vault and are resolved only at
  runtime.
