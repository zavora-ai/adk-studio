/** The agent sidebar ("the room"), its logic without a browser.
 *
 *  One room for everything a project's agents do: Talk to them, Build with
 *  the Builder, Watch what ran. Everything here is pure, so the strip, the
 *  composer and the "while you were away" summary are tested on their own. */

import type { ExecutionModel } from './execution';
import { runBucket, type RunSummary } from './runs';
import type { TestReport } from './testsModel';
import type { AgentKind, NodeSchema, Project } from './types';

export type RoomMode = 'talk' | 'build' | 'watch';

/** `?view=room&project=<id>&mode=watch&embed=vscode&theme=dark`. */
export interface RoomQuery {
  room: boolean;
  project: string | null;
  mode: RoomMode | null;
  embed: string | null;
  theme: 'light' | 'dark' | null;
}

export function readRoomQuery(search: string): RoomQuery {
  const query = new URLSearchParams(search);
  const mode = query.get('mode');
  const theme = query.get('theme');
  return {
    room: query.get('view') === 'room',
    project: query.get('project'),
    mode: mode === 'talk' || mode === 'build' || mode === 'watch' ? mode : null,
    embed: query.get('embed'),
    theme: theme === 'light' || theme === 'dark' ? theme : null,
  };
}

/* ---- who is speaking ---- */

/** The theme token an agent's avatar is drawn in: its node kind's colour, the
 *  same one the canvas uses, so a speaker is recognisable on both. */
export function kindColor(kind: AgentKind | 'trigger' | 'builder' | undefined): string {
  switch (kind) {
    case 'sequential': return 'var(--node-sequential)';
    case 'parallel': return 'var(--node-parallel)';
    case 'loop': return 'var(--node-loop)';
    case 'conditional':
    case 'llm_conditional': return 'var(--node-router)';
    case 'trigger': return 'var(--node-subgraph)';
    case 'builder': return 'var(--accent-primary)';
    default: return 'var(--node-agent)';
  }
}

function workflowNodes(project: Project | null, workflow: string | null): NodeSchema[] {
  if (!project) return [];
  const key = workflow ?? project.team.members[0]?.workflow ?? 'main';
  return project.workflows[key]?.nodes ?? [];
}

/** The kind of the agent a node id names, for its avatar. */
export function agentKindOf(project: Project | null, workflow: string | null, nodeId: string | undefined): AgentKind | undefined {
  const node = workflowNodes(project, workflow).find((candidate) => candidate.id === nodeId);
  return node?.kind === 'agent' ? node.agentKind ?? 'llm' : undefined;
}

/** The name to show for a held call's agent. The host reports it as an
 *  agent URN (`urn:adk:agent:Support%20desk/Refunds`) or a node name; show the
 *  agent's own name, as the project spells it when it can. */
export function heldAgentName(node: string | null | undefined, project: Project | null, workflow: string | null, fallback: string): string {
  if (!node) return fallback;
  const tail = node.includes('/') ? node.slice(node.lastIndexOf('/') + 1) : node.replace(/^urn:adk:agent:/, '');
  let name = tail;
  try {
    name = decodeURIComponent(tail);
  } catch {
    // Not percent-encoded after all: show it as it is.
  }
  const match = workflowNodes(project, workflow).find((candidate) =>
    candidate.kind === 'agent' && (candidate.label.toLowerCase() === name.toLowerCase() || candidate.id === name));
  return match?.label ?? (name || fallback);
}

/** The word at the end of the strip. */
export function stripStatus(steps: readonly StripStep[], status: ExecutionModel['status']): string {
  if (steps.some((step) => step.state === 'held')) return 'waiting for you';
  if (status === 'completed') return 'your turn';
  return status;
}

/* ---- the live strip ---- */

export type StepState = 'done' | 'live' | 'held' | 'idle';

export interface StripStep {
  id: string;
  label: string;
  state: StepState;
}

/** The run's agents as a row of steps: the ones it went through in the order it
 *  went through them, the one working now, and one held for a person. Before a
 *  run moves, the project's agents in canvas order, all idle. */
export function stripSteps(project: Project | null, workflow: string | null, execution: ExecutionModel): StripStep[] {
  const nodes = workflowNodes(project, workflow);
  const agents = nodes.filter((node) => node.kind === 'agent');
  const byId = new Map(agents.map((node) => [node.id, node]));
  const held = new Set<string>();
  for (const item of execution.transcript) {
    if (item.role === 'approval' && item.approval?.state === 'waiting' && item.nodeId) held.add(item.nodeId);
  }
  if (execution.pendingInterrupt?.nodeId) held.add(execution.pendingInterrupt.nodeId);
  // An agent that answers turn after turn is one step on the strip, not a row of copies.
  const visited = execution.path
    .filter((id) => byId.has(id))
    .filter((id, index, path) => index === 0 || path[index - 1] !== id);
  const running = execution.status === 'running' || execution.status === 'interrupted';
  const steps: StripStep[] = visited.map((id) => ({
    id,
    label: byId.get(id)!.label,
    state: held.has(id) ? 'held' : running && execution.activeNodeId === id ? 'live' : 'done',
  }));
  // A node held for a person may not be on the path yet (the approval came
  // before its trace): it is still where the run is.
  for (const id of held) {
    if (!visited.includes(id) && byId.has(id)) steps.push({ id, label: byId.get(id)!.label, state: 'held' });
  }
  if (steps.length > 0) return steps;
  return [...agents]
    .sort((left, right) => left.position[0] - right.position[0])
    .map((node) => ({ id: node.id, label: node.label, state: 'idle' as const }));
}

/* ---- the composer ---- */

/** Who a message goes to: one of the project's ways in, or the Builder. */
export interface Target {
  key: string;
  label: string;
  builder: boolean;
  /** First messages to offer before a conversation starts. */
  starters: string[];
}

export const BUILDER_TARGET: Target = { key: 'builder', label: 'Builder', builder: true, starters: [] };

/** The project's entrypoints (its triggers on the canvas), then the Builder. */
export function targetsOf(project: Project | null, workflow: string | null): Target[] {
  const entrypoints = workflowNodes(project, workflow)
    .filter((node) => node.kind === 'trigger')
    .map((node) => ({ key: node.id, label: node.label, builder: false, starters: node.starters ?? [] }));
  return [...entrypoints, BUILDER_TARGET];
}

export interface Command {
  name: 'new' | 'test' | 'stop';
  hint: string;
}

export const COMMANDS: readonly Command[] = [
  { name: 'new', hint: 'Start a new conversation' },
  { name: 'test', hint: "Run the project's tests" },
  { name: 'stop', hint: 'End this conversation' },
];

export type Suggestion =
  | { kind: 'command'; label: string; hint: string; insert: string }
  | { kind: 'target'; label: string; hint: string; insert: string; target: Target };

/** What to offer while typing: commands after a leading `/`, who to talk to
 *  after a leading `@`. Nothing otherwise. */
export function suggestionsFor(text: string, targets: readonly Target[]): Suggestion[] {
  const command = /^\/(\w*)$/.exec(text);
  if (command) {
    const typed = command[1]!.toLowerCase();
    return COMMANDS.filter((entry) => entry.name.startsWith(typed))
      .map((entry) => ({ kind: 'command', label: `/${entry.name}`, hint: entry.hint, insert: `/${entry.name}` }));
  }
  const mention = /^@([\w-]*)$/.exec(text);
  if (mention) {
    const typed = mention[1]!.toLowerCase();
    return targets
      .filter((target) => target.label.toLowerCase().replace(/\s+/g, '-').startsWith(typed))
      .map((target) => ({
        kind: 'target', label: `@${target.label}`, target, insert: '',
        hint: target.builder ? 'Changes the project' : 'Talks to your agent',
      }));
  }
  return [];
}

export type Composed =
  | { kind: 'command'; name: Command['name'] }
  | { kind: 'message'; text: string; target: Target | null };

/** Read what was typed: a command, or a message, optionally starting with
 *  `@Name` to say who it is for. */
export function parseComposer(text: string, targets: readonly Target[]): Composed | null {
  const trimmed = text.trim();
  if (!trimmed) return null;
  const command = /^\/(\w+)\s*$/.exec(trimmed);
  if (command) {
    const name = command[1]!.toLowerCase();
    const known = COMMANDS.find((entry) => entry.name === name);
    if (known) return { kind: 'command', name: known.name };
  }
  if (trimmed.startsWith('@')) {
    // The longest label that matches wins, so "@Chat support" beats "@Chat".
    const lower = trimmed.toLowerCase();
    const target = [...targets]
      .sort((left, right) => right.label.length - left.label.length)
      .find((candidate) => lower.startsWith(`@${candidate.label.toLowerCase()}`));
    if (target) {
      const rest = trimmed.slice(target.label.length + 1).trim();
      return rest ? { kind: 'message', text: rest, target } : null;
    }
  }
  return { kind: 'message', text: trimmed, target: null };
}

/** "4.1k of 200k", or null when nothing has been spent and there is no ceiling. */
export function tokenLine(tokens: number, ceiling: number | null | undefined): string | null {
  const short = (n: number) => (n >= 1000 ? `${(n / 1000).toFixed(n >= 100_000 ? 0 : 1)}k` : String(n));
  if (ceiling && ceiling > 0) return `${short(tokens)} of ${short(ceiling)}`;
  return tokens > 0 ? `${short(tokens)} tokens` : null;
}

/* ---- watch ---- */

const SEEN_PREFIX = 'adk-studio.room.seen.';

/** When the person last looked at Watch for this project, or null. Storage
 *  can be missing or refuse access (private windows, blocked site data). */
export function readSeen(storage: Pick<Storage, 'getItem'> | undefined, projectId: string): number | null {
  try {
    const value = Number(storage?.getItem(SEEN_PREFIX + projectId));
    return Number.isFinite(value) && value > 0 ? value : null;
  } catch {
    return null;
  }
}

export function writeSeen(storage: Pick<Storage, 'setItem'> | undefined, projectId: string, at: number): void {
  try {
    storage?.setItem(SEEN_PREFIX + projectId, String(at));
  } catch {
    // A convenience, not a record: nothing to do when storage says no.
  }
}

/** "3 h 12 min", "25 min", "under a minute". */
export function awayFor(since: number, now: number): string {
  const minutes = Math.floor(Math.max(0, now - since) / 60_000);
  if (minutes < 1) return 'under a minute';
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  if (hours < 48) return minutes % 60 ? `${hours} h ${minutes % 60} min` : `${hours} h`;
  return `${Math.floor(hours / 24)} days`;
}

export interface WatchSummary {
  /** The heading: "While you were away · 3 h 12 min", or "Recent runs" the first time. */
  title: string;
  lines: string[];
  waiting: number;
}

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** What happened since the person last looked, in a few sentences. */
export function watchSummary(
  runs: readonly RunSummary[],
  seenAt: number | null,
  report: TestReport | null,
  now: number,
): WatchSummary {
  const since = runs.filter((run) => seenAt === null || (Date.parse(run.started_at) || 0) > seenAt);
  const waiting = runs.filter((run) => runBucket(run) === 'waiting').length;
  const running = runs.filter((run) => runBucket(run) === 'running').length;
  const finished = since.filter((run) => runBucket(run) === 'finished');
  const failed = finished.filter((run) => run.status === 'failed').length;
  const lines: string[] = [];
  if (since.length === 0) {
    lines.push(seenAt === null ? 'Nothing has run yet.' : 'Nothing new has run.');
  } else {
    lines.push(`${plural(since.length, 'conversation', 'conversations')} ${seenAt === null ? 'so far' : 'since you last looked'}.`);
    const alone = finished.length - failed;
    if (alone > 0) lines.push(`${alone} ended without needing you.`);
    if (failed > 0) lines.push(`${failed} failed.`);
  }
  if (running > 0) lines.push(`${running} running now.`);
  const failing = report?.totals.failed ?? 0;
  if (failing > 0) lines.push(`${plural(failing, 'test is', 'tests are')} failing.`);
  if (waiting > 0) lines.push(`${plural(waiting, 'thing is', 'things are')} waiting for you, below.`);
  return {
    title: seenAt === null ? 'Recent runs' : `While you were away · ${awayFor(seenAt, now)}`,
    lines,
    waiting,
  };
}

/* ---- teaching an agent from the conversation ---- */

export interface Exchange {
  /** The run the exchange happened in, which the Builder replays. */
  runId: string;
  /** The agent that answered, by its name on the canvas. */
  agent: string;
  /** What the person said just before. */
  asked: string;
  /** What the agent answered. */
  answered: string;
}

const quote = (text: string, limit = 600) => {
  const flat = text.replace(/\s+/g, ' ').trim();
  return `"${flat.length > limit ? `${flat.slice(0, limit - 1)}…` : flat}"`;
};

/** What the Builder is asked when the person says a reply was not right. */
export function teachMessage(exchange: Exchange, correction: string): string {
  return [
    // The Builder replays the run and reads the whole answer there; a short
    // excerpt is enough to say which answer this is.
    `In run ${exchange.runId}, ${exchange.agent} was asked ${quote(exchange.asked, 300)} and answered ${quote(exchange.answered, 240)}.`,
    `That was not right. It should have: ${correction.trim()}`,
    'Change the agent so it answers correctly, replay that run to check the change, and if the new answer is right keep the exchange as a test.',
  ].join('\n');
}

/** What the Builder is asked to keep an exchange as a test. */
export function testMessage(exchange: Exchange): string {
  return [
    `Keep this exchange from run ${exchange.runId} as a test for its entrypoint: the person asked ${quote(exchange.asked)} and ${exchange.agent} answered ${quote(exchange.answered)}.`,
    'Use the message as the input and the answer as the scripted reply, and choose `contains_text` that says what made the answer right. Then run the tests.',
  ].join('\n');
}
