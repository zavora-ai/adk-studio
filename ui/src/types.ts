import type { AuthoringTestSuite } from './generated/AuthoringTestSuite';
import type { AuthoringFanIn } from './generated/AuthoringFanIn';
import type { AuthoringTeamMode } from './generated/AuthoringTeamMode';
import type { AuthoringWorkflowRouter } from './generated/AuthoringWorkflowRouter';
/** Mirrors `adk-studio-next/src/schema`. The server is the authority; these
 *  types exist so the UI can read a project, not so it can re-derive rules. */

export type Provider = 'gemini' | 'openai' | 'anthropic';
export type RuntimeTarget = 'managed' | 'graph';
export type Reach = 'delegate' | 'handoff';
export type ArtifactBackend = 'none' | 'in_memory' | 'file' | 'platform';
export type MemoryBackend = 'none' | 'in_memory' | 'postgres';
export type RagStore = 'in_memory' | 'pg_vector';
export type Embedder = 'gemini' | 'open_ai';
export type Execution = 'sequential' | 'parallel' | 'auto';
export type AgentKind = 'llm' | 'code_act' | 'sequential' | 'parallel' | 'loop' | 'conditional' | 'llm_conditional';
export type SharedState = 'isolated' | 'shared' | 'merge';

export interface ToolRef { key: string; name: string }

/** An MCP tool server: a command Studio starts beside an agent and talks to
 *  over stdio, or a remote server at `url`. `credentials` names credential
 *  slots, never values. */
export interface ToolServer {
  id: string;
  /** Stable identity of the server's runtime binding. Set once, when the
   *  server is added; renaming the server does not change it. */
  key: string;
  name: string;
  command: string;
  arguments: string[];
  credentials: string[];
  /** Set for a remote server reached over HTTP; `command` is then unused. */
  url?: string;
  /** A remote server's headers: `prefix` then the credential's value. */
  headers?: ToolServerHeader[];
  /** Set for a toolset ADK-Rust provides rather than a server, such as
   *  `adk_surface_genui_forms` (the agent draws forms and cards). It has no
   *  command or address, and is not listed with the servers. */
  builtin?: string;
}

export interface ToolServerHeader { name: string; credential: string; prefix: string }

/** Ask before one server's tools: every tool (no names) or the named ones. */
export interface ServerApproval { serverId: string; tools: string[] }

export type NodeKind =
  | { kind: 'start' }
  | { kind: 'end' }
  | { kind: 'trigger'; mode: string }
  | {
      kind: 'agent'; agentKind?: AgentKind; model: string; instruction: string; tools: ToolRef[];
      sharedState?: SharedState | null; maxIterations?: number | null; condition?: string;
      codeRuntime?: string; maxErrorChars?: number | null;
      /** Ids of the project's tool servers this agent may call. */
      toolServers?: string[];
      /** Hold every tool call until a person allows or denies it. */
      askBeforeTools?: boolean;
      /** Without `askBeforeTools`: servers whose tools are held for a decision. */
      askServers?: ServerApproval[];
    }
  | { kind: 'action'; action: string }
  | { kind: 'subgraph'; workflow: string }
  | { kind: 'remote'; agent: string; environment: string }
  /** A supervisor team: its box leads to the coordinator, and the
   *  coordinator's delegate and handoff connections are the relationships. */
  | { kind: 'team'; mode: AuthoringTeamMode; description: string };

/** The project workflow step a canvas node stands for. Set when a project is
 *  read; a node dropped from the palette has none until it is saved. */
/** The team member a canvas agent is. Set when a project is read. */
export interface TeamMembership {
  /** The team's id in the project file: the id of its box. */
  team: string;
  /** The member's id in the project file. */
  member: string;
  name: string;
  role: string;
}

export interface WorkflowStep {
  /** The workflow's id in the project file. */
  workflow: string;
  workflowName: string;
  workflowDescription: string;
  /** The step's id in the project file. */
  node: string;
  /** The step's runtime name: what traces and routes call it. */
  key: string;
  name: string;
}

export type NodeSchema = {
  id: string;
  label: string;
  ports: { side: 'in' | 'out'; parent: string; child: string }[];
  /** Per-node configuration, keyed by the field schema. */
  config?: Record<string, string>;
  position: [number, number];
  /** The workflow step this node is, when it is one. */
  step?: WorkflowStep;
  /** The team member this agent is, when it is one. */
  teamMember?: TeamMembership;
  /** How this step chooses where to go next. Its outgoing connections'
   *  labels are the routes; an unlabelled connection always runs. */
  router?: AuthoringWorkflowRouter;
  /** How a step several connections lead to takes what arrives. */
  fanIn?: AuthoringFanIn;
  /** A trigger's suggested first messages (its entrypoint's starters). */
  starters?: string[];
} & NodeKind;

export interface EdgeSchema { from: string; to: string; channel: string }

export interface WorkflowSchema {
  label: string;
  description: string;
  nodes: NodeSchema[];
  edges: EdgeSchema[];
  channels: string[];
}

export interface TeamMember { id: string; label: string; workflow: string; position: [number, number] }
export interface TeamEdge { from: string; to: string; mode: Reach }
export interface Swarm {
  id: string; label: string; members: string[];
  shared_state: boolean; position: [number, number];
}
export interface Coordinator {
  id: string; label: string; model: string; instruction: string; position: [number, number];
}

export interface TeamSchema {
  label: string;
  coordinator: Coordinator | null;
  members: TeamMember[];
  edges: TeamEdge[];
  swarms: Swarm[];
  execution: Execution;
  max_depth: number;
  shared_guardrails: boolean;
}

export interface RagService {
  store: RagStore;
  config: { chunk_size: number; chunk_overlap: number; top_k: number; similarity_threshold: number };
  embedder: Embedder;
}

export interface ProjectServices {
  artifact: ArtifactBackend;
  rag: RagService | null;
  memory: MemoryBackend;
  telemetry: { otlp_endpoint: string } | null;
}

export interface CaseSchema {
  id: string;
  description: string;
  input: string;
  scripted_response: string;
  scripted_calls: string[];
  expect_text: string;
  expect_calls: string[];
  criteria: {
    tool_trajectory: number;
    response_similarity: number;
    semantic_match: number | null;
    rubric_quality: number | null;
  };
  tags: string[];
}

export interface Project {
  id: string;
  version: string;
  name: string;
  description: string;
  runtime: RuntimeTarget;
  /** Which provider generated code calls. Separate from the runtime target:
   *  that decides where a project can run, this decides who it talks to. */
  provider: Provider;
  team: TeamSchema;
  workflows: Record<string, WorkflowSchema>;
  services: ProjectServices;
  cases: CaseSchema[];
  /** MCP tool servers agents can be given. */
  toolServers?: ToolServer[];
  /** The project's tests, by entrypoint. Absent on hosts that do not send them. */
  tests?: AuthoringTestSuite[];
}

/** A finding arrives ready to render: the UI marks a node, fills an inspector
 *  section and counts a chip from this one list. */
export interface Finding {
  code: string;
  severity: 'error' | 'warning';
  message: string;
  workflow: string | null;
  node: string | null;
  member: string | null;
  edge: number | null;
  /** Id of the tool server the finding is about, when it is about one. */
  toolServer?: string | null;
}

export interface Estimate {
  input: number;
  output: number;
  /** Absent when any model is unpriced — never a partial total. */
  cost: number | null;
  cost_label: string;
  unpriced: string[];
  remote_calls: string[];
  agents: { node: string; model: string; input: number; output: number; cost: number | null }[];
}

export interface CaseRun {
  summary: string;
  passed: number;
  total: number;
  unrunnable: string[];
  regressions: {
    metric_name: string; case_id: string;
    baseline_value: number; current_value: number; delta: number;
  }[];
  outcomes: {
    id: string; trajectory: number; similarity: number;
    passed: boolean; unreachable_tools: string[];
  }[];
  has_baseline: boolean;
}
