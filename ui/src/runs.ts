/** The runs a host is holding, and what to say about each one.
 *
 *  Everything here is pure: the Processes list, the topbar chip and the run
 *  panel all read a run the same way, and none of it needs a browser to test. */

import type { LocalRunStatus, TargetEvent } from './api';

/** One row of `GET /api/v1/studio/runs`, as `LocalRunSummary` in the host. */
export interface RunSummary {
  id: string;
  project_id: string;
  project_name: string;
  entrypoint_id: string;
  entrypoint_name: string;
  target: 'native' | 'managed';
  status: LocalRunStatus;
  started_at: string;
  last_sequence: number;
  pending_interrupt: boolean;
  /** Tool calls the run is holding until a person allows or denies them. */
  held_tool_calls?: HeldToolCall[];
  tokens_used: number;
  max_tokens?: number | null;
  stop_reason?: string | null;
  steps_started: number;
  steps_total: number;
  current_step?: string | null;
}

/** A tool call an agent is waiting to be allowed to make. */
export interface HeldToolCall {
  call_id: string;
  name: string;
  arguments: unknown;
  node?: string | null;
}

/** `stop_reason` of a run the host stopped at its token ceiling. */
export const STOPPED_AT_CEILING = 'token_budget_exceeded';
/** `stop_reason` of a run that was live when Studio stopped: it is history now. */
export const ENDED_WITH_STUDIO = 'host_stopped';

export type RunBucket = 'running' | 'waiting' | 'finished';
export type RunFilter = 'all' | RunBucket;

export const RUN_FILTERS: readonly { key: RunFilter; label: string }[] = [
  { key: 'all', label: 'All' },
  { key: 'running', label: 'Running' },
  { key: 'waiting', label: 'Waiting' },
  { key: 'finished', label: 'Finished' },
];

const ENDED: readonly LocalRunStatus[] = ['completed', 'cancelled', 'failed', 'stopped'];
const EXITED: readonly LocalRunStatus[] = ['failed', 'stopped'];

/** Which of the three groups a run belongs to. A run waiting on a person is
 *  `waiting` whatever its status says, unless its worker has already exited:
 *  nobody can answer a run that is gone. */
export function runBucket(run: RunSummary): RunBucket {
  if ((run.pending_interrupt || (run.held_tool_calls?.length ?? 0) > 0) && !EXITED.includes(run.status)) return 'waiting';
  return ENDED.includes(run.status) ? 'finished' : 'running';
}

export function filterRuns(runs: readonly RunSummary[], filter: RunFilter): RunSummary[] {
  return filter === 'all' ? [...runs] : runs.filter((run) => runBucket(run) === filter);
}

export function runCounts(runs: readonly RunSummary[]): Record<RunFilter, number> {
  const counts: Record<RunFilter, number> = { all: runs.length, running: 0, waiting: 0, finished: 0 };
  for (const run of runs) counts[runBucket(run)] += 1;
  return counts;
}

/** How many runs are waiting for the person: the number on the topbar chip. */
export function waitingCount(runs: readonly RunSummary[]): number {
  return runs.filter((run) => runBucket(run) === 'waiting').length;
}

export type RunTone = 'running' | 'waiting' | 'finished' | 'failed';

/** The one state word a row shows, and the colour it is shown in. */
export function runState(run: RunSummary): { word: string; tone: RunTone } {
  const bucket = runBucket(run);
  if (bucket === 'waiting') return { word: 'Waiting', tone: 'waiting' };
  if (bucket === 'running') return { word: run.status === 'ready' ? 'Ready' : 'Running', tone: 'running' };
  if (run.status === 'failed') return { word: 'Failed', tone: 'failed' };
  if (run.status === 'cancelled' || run.stop_reason) return { word: 'Stopped', tone: 'finished' };
  return { word: 'Finished', tone: 'finished' };
}

/** One line saying what the run is doing now. */
export function runActivity(run: RunSummary): string {
  if (runBucket(run) === 'waiting') {
    const held = run.held_tool_calls ?? [];
    if (held.length === 1) return `Waiting for you to allow ${held[0]!.name}`;
    if (held.length > 1) return `Waiting for you to allow ${held.length} tool calls`;
    return 'Waiting for your answer';
  }
  if (run.stop_reason === STOPPED_AT_CEILING) return 'Stopped at the token ceiling';
  if (run.stop_reason === ENDED_WITH_STUDIO) return 'Ended when Studio stopped';
  switch (run.status) {
    case 'starting': return 'Starting';
    case 'ready': return 'Ready for a message';
    case 'running': return runStep(run);
    case 'completed': return 'Finished';
    case 'cancelled': return 'Turn cancelled';
    case 'failed': return 'Failed';
    case 'stopped': return 'Stopped';
  }
}

/** "Step 2 of 5" while the count is inside one pass; a loop that goes round
 *  again has no honest total, so it is "Step 7". */
function runStep(run: RunSummary): string {
  if (run.steps_started <= 0) return 'Working';
  const step = run.steps_total > 1 && run.steps_started <= run.steps_total
    ? `Step ${run.steps_started} of ${run.steps_total}`
    : `Step ${run.steps_started}`;
  return run.current_step ? `${step} · ${run.current_step}` : step;
}

/** A turn is in flight, so a steering message has something to reach. */
export function canSteer(run: Pick<RunSummary, 'status' | 'pending_interrupt'> | null | undefined): boolean {
  return !!run && run.status === 'running' && !run.pending_interrupt;
}

/** The host has no runs list: no such route (404), or no such method on a
 *  route that happens to match (405). Anything else is a blip to retry. */
export function runsListUnsupported(status: number | null): boolean {
  return status === 404 || status === 405;
}

/** The list is worth fetching again: someone is looking at it, or a run is
 *  moving. An idle host is left alone. */
export function shouldPoll(viewOpen: boolean, runs: readonly RunSummary[]): boolean {
  return viewOpen || runs.some((run) => run.status === 'starting' || run.status === 'running');
}

export interface BudgetView {
  /** "1,204 of 8,000 tokens", or "1,204 tokens" for a run with no ceiling. */
  label: string;
  /** 0–1, or null when there is no ceiling to measure against. */
  fraction: number | null;
  tone: 'ok' | 'near' | 'spent';
  /** What happens at the ceiling, or that there is none. */
  note: string;
}

/** The Budget section's numbers. `near` starts at 80% of the ceiling. */
export function budgetView(
  used: number,
  ceiling: number | null | undefined,
  locale?: string,
): BudgetView {
  const spent = Math.max(0, Math.round(used));
  const count = (value: number) => value.toLocaleString(locale);
  if (!ceiling || ceiling <= 0) {
    return {
      label: `${count(spent)} ${spent === 1 ? 'token' : 'tokens'}`,
      fraction: null,
      tone: 'ok',
      note: 'This run has no token ceiling.',
    };
  }
  const fraction = Math.min(1, spent / ceiling);
  const tone = spent >= ceiling ? 'spent' : fraction >= 0.8 ? 'near' : 'ok';
  return {
    label: `${count(spent)} of ${count(ceiling)} tokens`,
    fraction,
    tone,
    note: tone === 'spent'
      ? 'The run reached its ceiling and was stopped. Start a new run to go on.'
      : 'The run stops by itself at the ceiling.',
  };
}

export type SteerStatus = 'accepted' | 'delivered' | 'returned' | 'no_active_turn' | 'rejected';

const STEER_ORDER: Record<SteerStatus, number> = {
  accepted: 0, no_active_turn: 1, rejected: 1, delivered: 2, returned: 2,
};

/** The furthest each steering message got, by steer id, from a run's events. */
export function steerOutcomes(events: readonly TargetEvent[]): Map<string, SteerStatus> {
  const outcomes = new Map<string, SteerStatus>();
  for (const event of events) {
    if (event.event !== 'steer') continue;
    const id = event.payload?.steer_id;
    const status = event.payload?.status;
    if (typeof id !== 'string' || typeof status !== 'string' || !(status in STEER_ORDER)) continue;
    const next = status as SteerStatus;
    const current = outcomes.get(id);
    if (!current || STEER_ORDER[next] >= STEER_ORDER[current]) outcomes.set(id, next);
  }
  return outcomes;
}

/** What to tell the person about the message they sent to the running turn. */
export function steerNote(status: SteerStatus): { text: string; warn: boolean } {
  switch (status) {
    case 'accepted':
      return { text: 'Queued. The turn takes it before its next model call.', warn: false };
    case 'delivered':
      return { text: 'Delivered. The next model call carries it.', warn: false };
    case 'returned':
      return { text: 'The turn ended before its next model call, so this was not used. Send it as the next message.', warn: true };
    case 'no_active_turn':
      return { text: 'No turn is running. Send it as the next message.', warn: true };
    case 'rejected':
      return { text: 'The run did not take this message.', warn: true };
  }
}
