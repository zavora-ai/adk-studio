/** The builder: an agent inside Studio that edits the project on request.
 *
 *  The server runs it and streams what it does. This module is the client: the
 *  three calls, and a pure reducer that turns the event stream into what the
 *  panel shows. The reducer is keyed by sequence, so a stream that reconnects
 *  and replays from the start changes nothing.
 */

const BASE = '/api/v1/studio/builder';

export interface BuilderAvailability {
  available: boolean;
  provider: string | null;
  model: string | null;
  /** What to do when it is not available. */
  reason: string | null;
  token_budget: number;
  /** The provider's endpoint, when it is one the person set (OPENAI_BASE_URL, ANTHROPIC_BASE_URL). */
  endpoint?: string;
}

export type BuilderState = 'running' | 'idle' | 'stopped' | 'failed' | 'budget_spent';

export interface PlanStep {
  title: string;
  status: string;
}

export type BuilderEvent = { sequence: number } & (
  | { type: 'status'; state: BuilderState; message: string | null }
  | { type: 'user'; text: string; steered: boolean }
  | { type: 'text'; text: string }
  | { type: 'tool'; call_id: string; name: string; summary: string }
  | { type: 'tool_result'; call_id: string; name: string; ok: boolean; summary: string }
  | { type: 'plan'; steps: PlanStep[] }
  | { type: 'usage'; tokens: number; budget: number }
  | { type: 'handoff'; task: string; files?: string[] }
);

/** One line of the conversation as the panel draws it. */
export type Turn =
  | { kind: 'user'; text: string; steered: boolean }
  | { kind: 'builder'; text: string }
  | { kind: 'tool'; callId: string; name: string; summary: string; result: string | null; ok: boolean | null }
  | { kind: 'note'; text: string; failed: boolean }
  /** Code the builder wrote up for the person's coding agent. */
  | { kind: 'handoff'; task: string; files: string[] };

export interface BuilderView {
  /** Highest sequence applied; anything at or below it is ignored. */
  sequence: number;
  state: BuilderState | null;
  turns: Turn[];
  plan: PlanStep[];
  tokens: number;
  budget: number;
}

export const EMPTY_VIEW: BuilderView = {
  sequence: 0, state: null, turns: [], plan: [], tokens: 0, budget: 0,
};

/** The plan tool is not conversation; its result is the plan card. */
// Shown as what they produce (the plan, the handoff card), not as tool rows.
const QUIET_TOOLS = new Set(['update_plan', 'studio_handoff']);

export function applyEvent(view: BuilderView, event: BuilderEvent): BuilderView {
  if (event.sequence <= view.sequence) return view;
  const next: BuilderView = { ...view, sequence: event.sequence };
  switch (event.type) {
    case 'status': {
      next.state = event.state;
      if (event.message) {
        next.turns = [...view.turns, { kind: 'note', text: event.message, failed: event.state === 'failed' }];
      }
      return next;
    }
    case 'user':
      next.turns = [...view.turns, { kind: 'user', text: event.text, steered: event.steered }];
      return next;
    case 'text': {
      const last = view.turns[view.turns.length - 1];
      // Pieces of one reply arrive one after another: grow the last bubble.
      next.turns = last?.kind === 'builder'
        ? [...view.turns.slice(0, -1), { kind: 'builder', text: last.text + event.text }]
        : [...view.turns, { kind: 'builder', text: event.text }];
      return next;
    }
    case 'tool':
      if (QUIET_TOOLS.has(event.name)) return next;
      next.turns = [...view.turns, {
        kind: 'tool', callId: event.call_id, name: event.name, summary: event.summary, result: null, ok: null,
      }];
      return next;
    case 'tool_result':
      if (QUIET_TOOLS.has(event.name)) return next;
      next.turns = view.turns.map((turn) =>
        turn.kind === 'tool' && turn.callId === event.call_id && turn.result === null
          ? { ...turn, result: event.summary, ok: event.ok }
          : turn);
      return next;
    case 'plan':
      next.plan = event.steps;
      return next;
    case 'handoff':
      next.turns = [...view.turns, { kind: 'handoff', task: event.task, files: event.files ?? [] }];
      return next;
    case 'usage':
      next.tokens = event.tokens;
      next.budget = event.budget;
      return next;
  }
}

async function post<T>(path: string, body: unknown): Promise<T | null> {
  const res = await fetch(BASE + path, {
    method: 'POST',
    credentials: 'include',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
  if (!res.ok) {
    const detail = await res.json().catch(() => null) as { error?: string } | null;
    throw new Error(detail?.error ?? `${res.status} ${res.statusText}`);
  }
  return res.status === 202 ? null : (await res.json()) as T;
}

export const builderApi = {
  /** `null` on a host that has no builder. */
  availability: async (): Promise<BuilderAvailability | null> => {
    const res = await fetch(BASE, { credentials: 'include' });
    if (!res.ok) return null;
    return (await res.json()) as BuilderAvailability;
  },
  /** The newest session about this project, if the server still has one. */
  latest: async (projectId: string): Promise<string | null> => {
    const res = await fetch(`${BASE}/sessions/latest?project_id=${encodeURIComponent(projectId)}`, { credentials: 'include' });
    if (!res.ok) return null;
    return ((await res.json()) as { id: string | null }).id;
  },
  start: async (projectId: string, message: string) =>
    (await post<{ id: string }>('/sessions', { project_id: projectId, message }))!.id,
  send: (sessionId: string, message: string) => post<null>(`/sessions/${sessionId}/messages`, { message }),
  stop: (sessionId: string) => post<null>(`/sessions/${sessionId}/stop`, {}),
  eventsUrl: (sessionId: string) => `${BASE}/sessions/${sessionId}/events`,
};

/** "61.8k of 400k tokens". */
export function formatUsage(tokens: number, budget: number): string {
  const short = (n: number) => (n >= 1000 ? `${(n / 1000).toFixed(n >= 100_000 ? 0 : 1)}k` : String(n));
  return budget > 0 ? `${short(tokens)} of ${short(budget)} tokens` : `${short(tokens)} tokens`;
}
