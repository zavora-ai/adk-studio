import { envelopeIn, isSuperseded, newestBySurface, type DrawnEnvelope } from './drawn/drawnModel';
import type { ToolApproval } from './approvals';
import type { TargetEvent } from './api';
import type { Project } from './types';

export type ExecutionLevel = 'debug' | 'info' | 'warning' | 'error';
export type ExecutionCategory = 'session' | 'agent' | 'model' | 'tool' | 'state' | 'error';

export interface RunInput {
  id: string;
  runId: string;
  text: string;
  /** Last target sequence visible when the input was submitted. */
  afterSequence: number;
  sentAt: number;
  /** Sent to a turn that was already running. It joins that turn; it does
   *  not start one. */
  steered?: boolean;
}

/** The reason a tool result reports a failure, in a line: adk-rust puts it
 *  under `error`, prefixed with what the framework did ("tool 'x' failed:
 *  tool.forbidden (code): "). The person needs the sentence after that. */
export function toolFailure(result: unknown): string | null {
  if (!result || typeof result !== 'object' || Array.isArray(result)) return null;
  const error = (result as Record<string, unknown>).error;
  if (typeof error !== 'string' || error.trim() === '') return null;
  let text = error.trim();
  text = text.replace(/^tool '[^']*' (?:failed|was not run):\s*/, '');
  text = text.replace(/^[a-z]+\.[a-z_]+ \([^)]*\):\s*/, '');
  return text.length > 160 ? `${text.slice(0, 159)}…` : text;
}

/** Whether something the agent did (a tool step, a drawing, a held call, a
 *  question, an error) came after `message`. A steered message from the
 *  person does not count: the turn carries on in the same message. */
function stepAfter(transcript: TranscriptItem[], message: TranscriptItem): boolean {
  const at = transcript.lastIndexOf(message);
  return transcript.slice(at + 1).some((item) => item.role !== 'user' && item.role !== 'thinking');
}

/** adk-surface's render tools: their results are drawings, shown as such. */
const DRAW_TOOLS = new Set(['render_form', 'render_card', 'render_table', 'render_screen', 'patch_surface', 'delete_surface']);

/** Mark each drawing that a newer version of the same surface replaces. */
export function markSuperseded(transcript: TranscriptItem[]): TranscriptItem[] {
  const drawings = transcript.flatMap((item) => (item.drawn ? [item.drawn] : []));
  if (drawings.length < 2) return transcript;
  const newest = newestBySurface(drawings);
  return transcript.map((item) => (item.drawn && isSuperseded(item.drawn, newest) ? { ...item, superseded: true } : item));
}

export interface TranscriptItem {
  id: string;
  order: number;
  role: 'user' | 'agent' | 'thinking' | 'tool' | 'interrupt' | 'error' | 'approval' | 'drawn';
  label: string;
  text: string;
  nodeId?: string | undefined;
  interruptId?: string | undefined;
  payload?: Record<string, unknown> | undefined;
  /** Set on an `approval` item: the tool call a person is asked to allow. */
  approval?: ToolApproval | undefined;
  /** A form or card the agent drew (adk-surface genui), for `role: 'drawn'`. */
  drawn?: DrawnEnvelope | undefined;
  /** A newer version of the same drawing is further down the conversation. */
  superseded?: boolean | undefined;
}

export interface ExecutionEntry {
  id: string;
  sequence: number;
  level: ExecutionLevel;
  category: ExecutionCategory;
  summary: string;
  nodeId?: string | undefined;
  detail?: unknown;
}

export interface ExecutionSnapshot {
  id: string;
  sequence: number;
  nodeId?: string | undefined;
  label: string;
  delta: Record<string, unknown>;
  state: Record<string, unknown>;
}

export interface NodeVisit {
  id: string;
  nodeId: string;
  label: string;
  startSequence: number;
  endSequence?: number;
  durationMs?: number | undefined;
  /** A workflow step that reports nothing of its own (a router, an action)
   *  that the run went through between two steps that did. */
  passedThrough?: boolean;
}

export interface PendingInterrupt {
  id: string;
  nodeId?: string | undefined;
  message: string;
  request: Record<string, unknown>;
}

export interface ExecutionModel {
  transcript: TranscriptItem[];
  entries: ExecutionEntry[];
  snapshots: ExecutionSnapshot[];
  visits: NodeVisit[];
  path: string[];
  activeNodeId: string | null;
  pendingInterrupt: PendingInterrupt | null;
  state: Record<string, unknown>;
  status: 'idle' | 'ready' | 'running' | 'completed' | 'cancelled' | 'failed' | 'interrupted';
}

const record = (value: unknown): Record<string, unknown> | null =>
  value !== null && typeof value === 'object' && !Array.isArray(value)
    ? value as Record<string, unknown>
    : null;

const textValue = (value: unknown): string | null => typeof value === 'string' ? value : null;

const STEER_SUMMARIES: Record<string, string> = {
  accepted: 'Steering message queued for the running turn',
  delivered: 'Steering message delivered to the running turn',
  returned: 'Steering message not used: the turn ended before its next model call',
  no_active_turn: 'Steering message refused: no turn is running',
  rejected: 'Steering message refused by the run',
};

const slug = (value: string): string => value
  .trim()
  .toLowerCase()
  .replace(/[^a-z0-9]+/g, '_')
  .replace(/^_+|_+$/g, '');

function nodeResolver(project: Project | null, workflow: string | null) {
  const plane = project?.workflows[workflow ?? project.team.members[0]?.workflow ?? 'main'];
  const nodes = plane?.nodes ?? [];
  const edges = plane?.edges ?? [];
  const aliases = new Map<string, string>();
  for (const node of nodes) {
    // A workflow step reports under its runtime name, which can differ from
    // what the canvas calls it.
    // A team member reports under the name the team binds it by, its member
    // name as ADK-Rust spells it.
    const names = [node.id, node.label, slug(node.label), ...(node.step ? [node.step.key, node.step.node] : []),
      ...(node.teamMember ? [slug(node.teamMember.name)] : [])];
    for (const alias of names) aliases.set(alias.toLowerCase(), node.id);
  }
  return {
    nodes,
    /** Steps that report nothing themselves (routers and actions) the run
     *  went through from `from` to reach `to`, along the shortest way. */
    between(from: string | undefined, to: string | undefined): string[] {
      if (!from || !to || from === to) return [];
      const silent = (id: string) => nodes.some((node) => node.id === id && node.kind === 'action');
      const queue: string[][] = [[from]];
      const seen = new Set([from]);
      while (queue.length) {
        const way = queue.shift()!;
        const at = way[way.length - 1];
        for (const edge of edges) {
          if (edge.from !== at) continue;
          if (edge.to === to) return way.slice(1);
          if (!seen.has(edge.to) && silent(edge.to)) {
            seen.add(edge.to);
            queue.push([...way, edge.to]);
          }
        }
      }
      return [];
    },
    resolve(value: unknown): string | undefined {
      const key = textValue(value)?.trim().toLowerCase();
      return key ? aliases.get(key) : undefined;
    },
    label(id: string | undefined): string {
      return nodes.find((node) => node.id === id)?.label ?? id ?? 'Runtime';
    },
  };
}

function contentText(value: unknown): string | null {
  const root = record(value);
  if (!root) return textValue(value);
  if (typeof root.text === 'string') return root.text;
  const content = record(root.content) ?? root;
  if (typeof content.text === 'string') return content.text;
  const parts = Array.isArray(content.parts) ? content.parts : [];
  const text = parts.flatMap((part) => {
    const item = record(part);
    return item && typeof item.text === 'string' ? [item.text] : [];
  }).join('');
  return text || null;
}

function traceValue(event: TargetEvent): Record<string, unknown> | null {
  return record(event.payload?.value);
}

function eventNode(event: TargetEvent, resolve: (value: unknown) => string | undefined): string | undefined {
  const payload = event.payload ?? {};
  const trace = traceValue(event);
  return resolve(payload.node_id ?? payload.node ?? record(payload.request)?.node ?? trace?.node ?? trace?.author);
}

/**
 * Reduce the generated-target protocol into one UI model. The reducer is pure
 * so Console, Timeline and Canvas all interpret a run identically.
 */
export function deriveExecution(
  project: Project | null,
  workflow: string | null,
  events: TargetEvent[],
  inputs: RunInput[],
): ExecutionModel {
  const lookup = nodeResolver(project, workflow);
  const orderedEvents = [...events].sort((left, right) => left.sequence - right.sequence);
  const transcript: TranscriptItem[] = [];
  const entries: ExecutionEntry[] = [];
  const snapshots: ExecutionSnapshot[] = [];
  const visits: NodeVisit[] = [];
  const path: string[] = [];
  const state: Record<string, unknown> = {};
  let activeNodeId: string | null = null;
  let pendingInterrupt: PendingInterrupt | null = null;
  let status: ExecutionModel['status'] = orderedEvents.length ? 'ready' : 'idle';
  let lastAgent: TranscriptItem | null = null;
  const approvals = new Map<string, ToolApproval>();
  /** A turn that is over is not waiting for anybody any more. */
  const endWaiting = () => {
    for (const approval of approvals.values()) {
      if (approval.state === 'waiting') {
        approval.state = 'expired';
        approval.reason = 'The turn ended before this was answered';
      }
    }
  };

  const addPath = (nodeId: string | undefined) => {
    if (!nodeId) return;
    if (path[path.length - 1] !== nodeId) path.push(nodeId);
  };
  /** Light the routers and actions a run went through on its way to
   *  `nodeId`: they send no events of their own. */
  const passThrough = (nodeId: string | undefined, sequence: number) => {
    for (const step of lookup.between(path[path.length - 1], nodeId)) {
      visits.push({
        id: `${step}:${sequence}:passed`, nodeId: step, label: lookup.label(step),
        startSequence: sequence, endSequence: sequence, passedThrough: true,
      });
      addPath(step);
    }
  };
  const startNode = (nodeId: string | undefined, sequence: number, label?: string) => {
    if (!nodeId) return;
    if (nodeId !== path[path.length - 1]) passThrough(nodeId, sequence);
    if (activeNodeId && activeNodeId !== nodeId) {
      const previous = [...visits].reverse().find((visit) => visit.nodeId === activeNodeId && visit.endSequence === undefined);
      if (previous) previous.endSequence = sequence;
    }
    activeNodeId = nodeId;
    addPath(nodeId);
    if (!visits.some((visit) => visit.nodeId === nodeId && visit.startSequence === sequence)) {
      visits.push({ id: `${nodeId}:${sequence}`, nodeId, label: label ?? lookup.label(nodeId), startSequence: sequence });
    }
  };
  const finishNode = (nodeId: string | undefined, sequence: number, durationMs?: number) => {
    if (!nodeId) return;
    const visit = [...visits].reverse().find((candidate) => candidate.nodeId === nodeId && candidate.endSequence === undefined);
    if (visit) {
      visit.endSequence = sequence;
      visit.durationMs = durationMs;
    }
    if (activeNodeId === nodeId) activeNodeId = null;
  };

  const merged: Array<{ order: number; event?: TargetEvent; input?: RunInput }> = [
    ...orderedEvents.map((event) => ({ order: event.sequence, event })),
    ...inputs.map((input, index) => ({ order: input.afterSequence + 0.25 + index / 10_000, input })),
  ].sort((left, right) => left.order - right.order);

  for (const item of merged) {
    if (item.input) {
      const input = item.input;
      if (input.steered) {
        // The turn carries on: its status, path and current reply are untouched.
        transcript.push({ id: input.id, order: item.order, role: 'user', label: 'You', text: input.text });
        entries.push({ id: `input:${input.id}`, sequence: item.order, level: 'info', category: 'session', summary: `Sent to the running turn: ${input.text}`, detail: { sent_at: input.sentAt } });
        continue;
      }
      transcript.push({ id: input.id, order: item.order, role: 'user', label: 'You', text: input.text });
      entries.push({ id: `input:${input.id}`, sequence: item.order, level: 'info', category: 'session', summary: `Input: ${input.text}`, detail: { sent_at: input.sentAt } });
      lastAgent = null;
      const start = lookup.nodes.find((node) => node.kind === 'start')?.id;
      const trigger = lookup.nodes.find((node) => node.kind === 'trigger')?.id;
      addPath(start);
      addPath(trigger);
      status = 'running';
      continue;
    }

    const event = item.event!;
    const payload = event.payload ?? {};
    const nodeId = eventNode(event, lookup.resolve);
    const label = lookup.label(nodeId);
    const base = { id: `event:${event.sequence}`, sequence: event.sequence };
    if (event.event === 'session_started') {
      entries.push({ ...base, level: 'info', category: 'session', summary: 'Session ready', detail: payload });
      status = 'ready';
    } else if (event.event === 'output_chunk') {
      const outputNodeId = nodeId ?? activeNodeId ?? visits.at(-1)?.nodeId;
      const outputLabel = lookup.label(outputNodeId);
      const text = textValue(payload.text) ?? '';
      const routedTo = /^\s*\[Routing to:\s*([^\]]+?)\s*\]\s*$/.exec(text)?.[1];
      if (routedTo) {
        // ADK-Rust's model router saying where it sent the message: a step.
        transcript.push({ id: `routed:${event.sequence}`, order: event.sequence, role: 'tool', label: 'Routed', text: `Routed to ${routedTo}`, nodeId: outputNodeId });
        lastAgent = null;
      } else if (text) {
        // Text after a tool step or a drawing is a new message, not more of
        // the one before it: otherwise "…press Send.Your refund went through"
        // reads as one sentence.
        if (lastAgent && lastAgent.order < event.sequence && lastAgent.nodeId === outputNodeId
          && !stepAfter(transcript, lastAgent)) lastAgent.text += text;
        else {
          const response: TranscriptItem = { id: `output:${event.sequence}`, order: event.sequence, role: 'agent', label: outputLabel, text, nodeId: outputNodeId };
          lastAgent = response;
          transcript.push(response);
        }
      }
      entries.push({ ...base, level: 'debug', category: 'model', summary: text || 'Model output', nodeId: outputNodeId, detail: payload });
    } else if (event.event === 'thinking') {
      const thinkingNodeId = nodeId ?? activeNodeId ?? visits.at(-1)?.nodeId;
      const thinkingLabel = lookup.label(thinkingNodeId);
      const text = textValue(payload.text) ?? '';
      transcript.push({ id: `thinking:${event.sequence}`, order: event.sequence, role: 'thinking', label: `${thinkingLabel} thinking`, text, nodeId: thinkingNodeId });
      entries.push({ ...base, level: 'debug', category: 'model', summary: 'Thinking trace', nodeId: thinkingNodeId, detail: payload });
    } else if (event.event === 'tool_call') {
      const toolNodeId = nodeId ?? activeNodeId ?? visits.at(-1)?.nodeId;
      const name = textValue(payload.name) ?? 'tool';
      // A draw tool's call is shown as the drawing it makes, not as a step.
      if (!DRAW_TOOLS.has(name)) {
        transcript.push({ id: `tool-call:${event.sequence}`, order: event.sequence, role: 'tool', label: 'Tool call', text: toolCallText(name, payload.arguments), nodeId: toolNodeId, payload });
      }
      entries.push({ ...base, level: 'info', category: 'tool', summary: `Calling ${name}`, nodeId: toolNodeId, detail: payload.arguments ?? payload });
    } else if (event.event === 'tool_result') {
      const toolNodeId = nodeId ?? activeNodeId ?? visits.at(-1)?.nodeId;
      const name = textValue(payload.name) ?? 'tool';
      const drawn = envelopeIn(payload.result);
      const failed = toolFailure(payload.result);
      if (drawn) {
        transcript.push({ id: `drawn:${event.sequence}`, order: event.sequence, role: 'drawn', label: drawn.title ?? 'Drawn', text: drawn.surfaceId, nodeId: toolNodeId, drawn });
      } else if (failed && /requires confirmation/i.test(failed)) {
        // adk-rust's way of holding a call for a person: the approval card
        // that follows says it, and "failed" here would be wrong.
      } else if (failed) {
        // A refusal or an error is what the agent reads next: say so, with
        // the reason, rather than "completed".
        transcript.push({ id: `tool-result:${event.sequence}`, order: event.sequence, role: 'tool', label: 'Tool result', text: `${name} failed: ${failed}`, nodeId: toolNodeId, payload });
      } else {
        transcript.push({ id: `tool-result:${event.sequence}`, order: event.sequence, role: 'tool', label: 'Tool result', text: toolResultText(name, payload.result), nodeId: toolNodeId, payload });
      }
      entries.push({ ...base, level: 'info', category: 'tool', summary: `${name} completed`, nodeId: toolNodeId, detail: payload.result ?? payload });
    } else if (event.event === 'tool_approval') {
      const callId = textValue(payload.call_id) ?? '';
      const outcome = textValue(payload.status) ?? '';
      const toolNodeId = nodeId ?? activeNodeId ?? visits.at(-1)?.nodeId;
      if (outcome === 'requested') {
        const name = textValue(payload.name) ?? 'tool';
        const approval: ToolApproval = { callId, name, arguments: payload.arguments ?? null, state: 'waiting' };
        approvals.set(callId, approval);
        transcript.push({ id: `approval:${event.sequence}`, order: event.sequence, role: 'approval', label: 'Asks', text: name, nodeId: toolNodeId, approval });
        entries.push({ ...base, level: 'warning', category: 'tool', summary: `Waiting for you to allow ${name}`, nodeId: toolNodeId, detail: payload.arguments ?? payload });
      } else if (outcome === 'allowed' || outcome === 'denied' || outcome === 'expired') {
        const approval = approvals.get(callId);
        const reason = textValue(payload.reason) ?? undefined;
        if (approval) {
          approval.state = outcome;
          approval.reason = reason;
        }
        entries.push({
          ...base, level: outcome === 'allowed' ? 'info' : 'warning', category: 'tool',
          summary: `${approval?.name ?? 'Tool call'} ${outcome === 'allowed' ? 'allowed' : outcome === 'denied' ? 'not allowed' : 'was not answered in time'}`,
          nodeId: toolNodeId, detail: payload,
        });
      }
    } else if (event.event === 'state_change') {
      const delta = record(payload.delta) ?? {};
      Object.assign(state, delta);
      snapshots.push({ id: `state:${event.sequence}`, sequence: event.sequence, nodeId: nodeId ?? activeNodeId ?? undefined, label: nodeId ? `${label} state` : 'State updated', delta, state: structuredClone(state) });
      entries.push({ ...base, level: 'debug', category: 'state', summary: `State changed: ${Object.keys(delta).join(', ') || 'no keys'}`, nodeId: nodeId ?? activeNodeId ?? undefined, detail: delta });
    } else if (event.event === 'interrupt') {
      const interruptId = textValue(payload.interrupt_id) ?? `interrupt:${event.sequence}`;
      const request = record(payload.request) ?? payload;
      const message = textValue(request.message) ?? textValue(payload.message) ?? 'Human input is required.';
      pendingInterrupt = { id: interruptId, nodeId, message, request };
      transcript.push({ id: `interrupt:${event.sequence}`, order: event.sequence, role: 'interrupt', label: `${label} needs input`, text: message, nodeId, interruptId, payload: request });
      entries.push({ ...base, level: 'warning', category: 'agent', summary: message, nodeId, detail: request });
      status = 'interrupted';
    } else if (event.event === 'response') {
      const responseNodeId = nodeId ?? activeNodeId ?? visits.at(-1)?.nodeId;
      const responseLabel = lookup.label(responseNodeId);
      if (!lastAgent) {
        const text = contentText(payload.content);
        if (text) {
          const response: TranscriptItem = { id: `response:${event.sequence}`, order: event.sequence, role: 'agent', label: responseLabel, text, nodeId: responseNodeId };
          lastAgent = response;
          transcript.push(response);
        }
      }
      entries.push({ ...base, level: 'info', category: 'model', summary: 'Final response', nodeId: responseNodeId, detail: payload.content });
    } else if (event.event === 'failure') {
      const message = textValue(payload.message) ?? textValue(payload.error) ?? 'The run failed.';
      transcript.push({ id: `failure:${event.sequence}`, order: event.sequence, role: 'error', label: 'Run failed', text: message, nodeId, payload });
      entries.push({ ...base, level: 'error', category: 'error', summary: message, nodeId, detail: payload });
      endWaiting();
      finishNode(activeNodeId ?? undefined, event.sequence);
      status = 'failed';
    } else if (event.event === 'cancelled') {
      const reason = textValue(payload.reason);
      if (reason?.startsWith('run_token_budget_exceeded')) {
        // The host stopped the run at its ceiling; say so where the reply would be.
        const text = 'This run reached its token ceiling and was stopped. Start a new run to go on.';
        transcript.push({ id: `budget:${event.sequence}`, order: event.sequence, role: 'error', label: 'Stopped', text });
        entries.push({ ...base, level: 'warning', category: 'session', summary: text, detail: payload });
      } else {
        entries.push({ ...base, level: 'warning', category: 'session', summary: reason ?? 'Run cancelled', detail: payload });
      }
      endWaiting();
      finishNode(activeNodeId ?? undefined, event.sequence);
      status = 'cancelled';
    } else if (event.event === 'completed') {
      entries.push({ ...base, level: 'info', category: 'session', summary: 'Turn completed' });
      endWaiting();
      finishNode(activeNodeId ?? undefined, event.sequence);
      const end = lookup.nodes.find((node) => node.kind === 'end')?.id;
      passThrough(end, event.sequence);
      addPath(end);
      status = 'completed';
    } else if (event.event === 'resumed') {
      pendingInterrupt = null;
      entries.push({ ...base, level: 'info', category: 'session', summary: 'Execution resumed', detail: payload });
      status = 'ready';
    } else if (event.event === 'steer') {
      const outcome = textValue(payload.status) ?? 'unknown';
      const unused = outcome === 'returned' || outcome === 'no_active_turn' || outcome === 'rejected';
      entries.push({
        ...base,
        level: unused ? 'warning' : 'info',
        category: 'session',
        summary: STEER_SUMMARIES[outcome] ?? `Steering message ${outcome.replaceAll('_', ' ')}`,
        detail: payload,
      });
    } else if (event.event === 'trace' && textValue(traceValue(event)?.phase) === 'remembered') {
      // A run that continues an earlier conversation: the agent was told it.
      const count = Number(traceValue(event)?.count ?? 0);
      if (count > 0) {
        transcript.push({
          id: `remembered:${event.sequence}`, order: event.sequence, role: 'tool', label: 'Continues',
          text: `Continues an earlier conversation: the agent remembers ${count === 1 ? 'the earlier exchange' : `${count} earlier exchanges`}`,
        });
      }
      entries.push({ ...base, level: 'info', category: 'session', summary: `Remembers ${count} earlier exchanges`, detail: payload });
    } else if (event.event === 'trace' && textValue(traceValue(event)?.phase) === 'usage') {
      // Token accounting, not a step: it must not start or move a node.
      const trace = traceValue(event) ?? {};
      const tokens = typeof trace.total_tokens === 'number' ? trace.total_tokens : 0;
      entries.push({ ...base, level: 'debug', category: 'model', summary: `Model call used ${tokens} tokens`, nodeId: nodeId ?? activeNodeId ?? undefined, detail: trace });
    } else if (event.event === 'trace') {
      const trace = traceValue(event) ?? {};
      const kind = textValue(trace.type);
      if (kind === 'node_start') {
        const traced = lookup.resolve(trace.node);
        // A workflow step reports under its runtime name; show the name the
        // canvas gives it.
        startNode(traced, event.sequence, lookup.label(traced));
        status = 'running';
        entries.push({ ...base, level: 'debug', category: 'agent', summary: `${lookup.label(traced)} started`, nodeId: traced, detail: trace });
      } else if (kind === 'node_end') {
        const traced = lookup.resolve(trace.node);
        finishNode(traced, event.sequence, typeof trace.duration_ms === 'number' ? trace.duration_ms : undefined);
        const output = record(record(trace.state_snapshot)?.output);
        if (output) {
          Object.assign(state, output);
          snapshots.push({ id: `trace-state:${event.sequence}`, sequence: event.sequence, nodeId: traced, label: `${lookup.label(traced)} completed`, delta: output, state: structuredClone(state) });
        }
        entries.push({ ...base, level: 'debug', category: 'agent', summary: `${lookup.label(traced)} completed`, nodeId: traced, detail: trace });
      } else if (kind === 'error') {
        const message = textValue(trace.message) ?? 'Runtime error';
        entries.push({ ...base, level: 'error', category: 'error', summary: message, nodeId, detail: trace });
      } else {
        if (nodeId && nodeId !== activeNodeId) startNode(nodeId, event.sequence);
        entries.push({ ...base, level: 'debug', category: nodeId ? 'agent' : 'session', summary: nodeId ? `${label} event` : (kind ?? 'Runtime trace'), nodeId, detail: trace });
      }
    } else {
      entries.push({ ...base, level: 'debug', category: 'session', summary: event.event.replaceAll('_', ' '), nodeId, detail: payload });
    }
  }

  transcript.sort((left, right) => left.order - right.order);
  entries.sort((left, right) => left.sequence - right.sequence);
  return { transcript: markSuperseded(transcript), entries, snapshots, visits, path, activeNodeId, pendingInterrupt, state, status };
}

/** A tool step in words. The provider's web search says what it looked for. */
export function toolCallText(name: string, args: unknown): string {
  if (name === 'web_search' && args && typeof args === 'object') {
    const query = (args as { query?: unknown }).query;
    if (typeof query === 'string' && query.trim()) return `Searching the web for "${query.trim()}"`;
  }
  return name;
}

/** A finished tool step in words: a web search says how many pages it found. */
export function toolResultText(name: string, result: unknown): string {
  if (name === 'web_search' && result && typeof result === 'object') {
    const found = (result as { results?: unknown }).results;
    if (Array.isArray(found)) return found.length === 1 ? 'Found 1 page' : `Found ${found.length} pages`;
  }
  return `${name} completed`;
}
