import { describe, expect, it } from 'vitest';
import { EMPTY_VIEW, applyEvent, formatUsage, type BuilderEvent } from './builderClient';

const run = (events: BuilderEvent[]) => events.reduce(applyEvent, EMPTY_VIEW);

describe('the builder view', () => {
  const events: BuilderEvent[] = [
    { sequence: 1, type: 'user', text: 'Add refunds', steered: false },
    { sequence: 2, type: 'status', state: 'running', message: null },
    { sequence: 3, type: 'tool', call_id: 'a', name: 'studio_read_project', summary: 'Reading the project' },
    { sequence: 4, type: 'tool_result', call_id: 'a', name: 'studio_read_project', ok: true, summary: 'Revision 1' },
    { sequence: 5, type: 'tool', call_id: 'b', name: 'update_plan', summary: 'Updating the plan' },
    { sequence: 6, type: 'plan', steps: [{ title: 'Add Refunds', status: 'active' }] },
    { sequence: 7, type: 'tool_result', call_id: 'b', name: 'update_plan', ok: true, summary: 'Plan updated' },
    { sequence: 8, type: 'text', text: 'I added ' },
    { sequence: 9, type: 'text', text: 'a Refunds agent.' },
    { sequence: 10, type: 'usage', tokens: 61837, budget: 400000 },
    { sequence: 11, type: 'status', state: 'idle', message: null },
  ];

  it('turns the stream into a conversation, a plan and a spend', () => {
    const view = run(events);
    expect(view.state).toBe('idle');
    expect(view.turns).toEqual([
      { kind: 'user', text: 'Add refunds', steered: false },
      { kind: 'tool', callId: 'a', name: 'studio_read_project', summary: 'Reading the project', result: 'Revision 1', ok: true },
      { kind: 'builder', text: 'I added a Refunds agent.' },
    ]);
    expect(view.plan).toEqual([{ title: 'Add Refunds', status: 'active' }]);
    expect(formatUsage(view.tokens, view.budget)).toBe('61.8k of 400k tokens');
  });

  it('is unchanged by a stream that reconnects and replays', () => {
    expect(run([...events, ...events])).toEqual(run(events));
  });

  it('shows why a turn failed', () => {
    const view = run([{ sequence: 1, type: 'status', state: 'failed', message: 'The builder stopped: no credits' }]);
    expect(view.turns).toEqual([{ kind: 'note', text: 'The builder stopped: no credits', failed: true }]);
  });
});

describe('a handoff', () => {
  it('becomes a card, and its tool call is not shown as a step', async () => {
    const { applyEvent, EMPTY_VIEW } = await import('./builderClient');
    let view = applyEvent(EMPTY_VIEW, { sequence: 1, type: 'tool', call_id: 'h1', name: 'studio_handoff', summary: 'Writing a task for your coding agent' });
    view = applyEvent(view, { sequence: 2, type: 'handoff', task: 'Create tools/orders.', files: ['tools/orders'] });
    view = applyEvent(view, { sequence: 3, type: 'tool_result', call_id: 'h1', name: 'studio_handoff', ok: true, summary: 'Done' });
    expect(view.turns).toEqual([{ kind: 'handoff', task: 'Create tools/orders.', files: ['tools/orders'] }]);
  });
});
