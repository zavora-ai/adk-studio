import { describe, expect, it } from 'vitest';
import { approvalOutcome, argumentRows } from './approvals';
import { deriveExecution } from './execution';
import type { TargetEvent } from './api';
import type { Project } from './types';

describe('reading a tool call before deciding', () => {
  it('gives one row per argument, strings plain and the rest as JSON', () => {
    expect(argumentRows({ path: '/tmp/a.txt', recursive: true, tags: ['x'] })).toEqual([
      { name: 'path', value: '/tmp/a.txt' },
      { name: 'recursive', value: 'true' },
      { name: 'tags', value: '[\n  "x"\n]' },
    ]);
    expect(argumentRows({})).toEqual([]);
    expect(argumentRows(null)).toEqual([]);
    expect(argumentRows('all')).toEqual([{ name: 'input', value: 'all' }]);
    expect(argumentRows({ body: 'x'.repeat(900) })[0]!.value).toHaveLength(600);
  });

  it('says what became of the call', () => {
    const call = { callId: 'c', name: 'delete_file', arguments: {} };
    expect(approvalOutcome({ ...call, state: 'waiting' })).toBe('Waiting for you');
    expect(approvalOutcome({ ...call, state: 'allowed' })).toBe('You allowed this');
    expect(approvalOutcome({ ...call, state: 'denied' })).toBe('You did not allow this');
    expect(approvalOutcome({ ...call, state: 'denied', reason: 'wrong folder' }))
      .toBe('You did not allow this: wrong folder');
    expect(approvalOutcome({ ...call, state: 'expired' })).toBe('Nobody answered in time, so it was not run');
  });
});

const project = {
  team: { members: [{ id: 'm0', label: 'Main', workflow: 'main', position: [0, 0] }] },
  workflows: { main: { label: 'workflow', description: '', nodes: [], edges: [], channels: [] } },
} as unknown as Project;

const event = (sequence: number, name: string, payload: Record<string, unknown> | null = null): TargetEvent => ({
  protocol_version: '1.1', request_id: null, session_id: 's', sequence, event: name, payload,
});

const held = (events: TargetEvent[]) =>
  deriveExecution(project, 'main', events, []).transcript
    .filter((item) => item.role === 'approval')
    .map((item) => item.approval);

describe('held tool calls in the conversation', () => {
  const requested = event(2, 'tool_approval', {
    status: 'requested', call_id: 'c1', name: 'delete_file', arguments: { path: '/tmp/a.txt' }, node: 'Assistant',
  });

  it('shows a held call as waiting, then as decided', () => {
    expect(held([requested])).toEqual([
      { callId: 'c1', name: 'delete_file', arguments: { path: '/tmp/a.txt' }, state: 'waiting' },
    ]);
    expect(held([requested, event(3, 'tool_approval', { status: 'allowed', call_id: 'c1' })])[0]!.state).toBe('allowed');
    const denied = held([requested, event(3, 'tool_approval', { status: 'denied', call_id: 'c1', reason: 'not that one' })])[0]!;
    expect(denied).toMatchObject({ state: 'denied', reason: 'not that one' });
    expect(held([requested, event(3, 'tool_approval', { status: 'expired', call_id: 'c1', reason: 'too late' })])[0]!)
      .toMatchObject({ state: 'expired', reason: 'too late' });
  });

  it('stops waiting when the turn ends without an answer', () => {
    const ended = held([requested, event(3, 'cancelled', { reason: 'stopped' })])[0]!;
    expect(ended.state).toBe('expired');
    expect(ended.reason).toBe('The turn ended before this was answered');
  });

  it('ignores an answer about a call it never saw', () => {
    expect(held([event(2, 'tool_approval', { status: 'unknown', call_id: 'zz' })])).toEqual([]);
  });
});
