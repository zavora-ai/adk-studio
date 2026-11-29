import { describe, expect, it } from 'vitest';
import type { TargetEvent } from './api';
import {
  budgetView, canSteer, filterRuns, runActivity, runBucket, runCounts, runState,
  runsListUnsupported, shouldPoll, steerNote, steerOutcomes, waitingCount, type RunSummary,
} from './runs';

const run = (over: Partial<RunSummary> = {}): RunSummary => ({
  id: 'run', project_id: 'project', project_name: 'Helper', entrypoint_id: 'entry',
  entrypoint_name: 'Chat', target: 'native', status: 'running', started_at: '2026-11-19T10:00:00Z',
  last_sequence: 4, pending_interrupt: false, tokens_used: 0, steps_started: 0, steps_total: 1,
  ...over,
});

const steer = (sequence: number, status: string, steerId?: string): TargetEvent => ({
  protocol_version: '1.1', request_id: null, session_id: 'run', sequence, event: 'steer',
  payload: { status, ...(steerId ? { steer_id: steerId } : {}) },
});

describe('run buckets', () => {
  it('puts a run with an unanswered interrupt in Waiting whatever its status', () => {
    expect(runBucket(run({ status: 'ready', pending_interrupt: true }))).toBe('waiting');
    expect(runBucket(run({ status: 'running', pending_interrupt: true }))).toBe('waiting');
  });

  it('does not wait on a run whose worker is gone', () => {
    expect(runBucket(run({ status: 'stopped', pending_interrupt: true }))).toBe('finished');
    expect(runBucket(run({ status: 'failed', pending_interrupt: true }))).toBe('finished');
  });

  it('sorts every status into running or finished', () => {
    expect(['starting', 'ready', 'running'].map((status) =>
      runBucket(run({ status: status as RunSummary['status'] })))).toEqual(['running', 'running', 'running']);
    expect(['completed', 'cancelled', 'failed', 'stopped'].map((status) =>
      runBucket(run({ status: status as RunSummary['status'] })))).toEqual(['finished', 'finished', 'finished', 'finished']);
  });

  it('counts and filters the same way', () => {
    const runs = [
      run({ id: 'a', status: 'running' }),
      run({ id: 'b', status: 'ready', pending_interrupt: true }),
      run({ id: 'c', status: 'completed' }),
      run({ id: 'd', status: 'failed' }),
    ];
    expect(runCounts(runs)).toEqual({ all: 4, running: 1, waiting: 1, finished: 2 });
    expect(filterRuns(runs, 'all').map((item) => item.id)).toEqual(['a', 'b', 'c', 'd']);
    expect(filterRuns(runs, 'waiting').map((item) => item.id)).toEqual(['b']);
    expect(filterRuns(runs, 'finished').map((item) => item.id)).toEqual(['c', 'd']);
    expect(waitingCount(runs)).toBe(1);
    expect(waitingCount([])).toBe(0);
  });
});

describe('run labels', () => {
  it('names the step while the count is inside one pass', () => {
    expect(runActivity(run({ steps_started: 2, steps_total: 5 }))).toBe('Step 2 of 5');
    expect(runActivity(run({ status: 'stopped', stop_reason: 'host_stopped' }))).toBe('Ended when Studio stopped');
    expect(runState(run({ status: 'stopped', stop_reason: 'host_stopped' })).word).toBe('Stopped');
    expect(runActivity(run({ steps_started: 2, steps_total: 5, current_step: 'Reviewer' })))
      .toBe('Step 2 of 5 · Reviewer');
  });

  it('drops the total once a loop has gone past it, and for a single step', () => {
    expect(runActivity(run({ steps_started: 7, steps_total: 5 }))).toBe('Step 7');
    expect(runActivity(run({ steps_started: 1, steps_total: 1 }))).toBe('Step 1');
    expect(runActivity(run({ steps_started: 0 }))).toBe('Working');
  });

  it('says what a still or ended run is doing', () => {
    expect(runActivity(run({ status: 'ready', pending_interrupt: true }))).toBe('Waiting for your answer');
    expect(runActivity(run({ status: 'starting' }))).toBe('Starting');
    expect(runActivity(run({ status: 'ready' }))).toBe('Ready for a message');
    expect(runActivity(run({ status: 'completed' }))).toBe('Finished');
    expect(runActivity(run({ status: 'cancelled' }))).toBe('Turn cancelled');
    expect(runActivity(run({ status: 'failed' }))).toBe('Failed');
    expect(runActivity(run({ status: 'stopped' }))).toBe('Stopped');
  });

  it('says a run was stopped at its ceiling, before and after its worker is stopped', () => {
    expect(runActivity(run({ status: 'cancelled', stop_reason: 'token_budget_exceeded' })))
      .toBe('Stopped at the token ceiling');
    expect(runActivity(run({ status: 'stopped', stop_reason: 'token_budget_exceeded' })))
      .toBe('Stopped at the token ceiling');
  });

  it('gives each row one state word and tone', () => {
    expect(runState(run())).toEqual({ word: 'Running', tone: 'running' });
    expect(runState(run({ status: 'ready' }))).toEqual({ word: 'Ready', tone: 'running' });
    expect(runState(run({ pending_interrupt: true }))).toEqual({ word: 'Waiting', tone: 'waiting' });
    expect(runState(run({ status: 'completed' }))).toEqual({ word: 'Finished', tone: 'finished' });
    expect(runState(run({ status: 'cancelled' }))).toEqual({ word: 'Stopped', tone: 'finished' });
    expect(runState(run({ status: 'failed' }))).toEqual({ word: 'Failed', tone: 'failed' });
  });
});

describe('steering and polling', () => {
  it('steers only a turn that is running and not waiting on a person', () => {
    expect(canSteer(run())).toBe(true);
    expect(canSteer(run({ pending_interrupt: true }))).toBe(false);
    expect(canSteer(run({ status: 'ready' }))).toBe(false);
    expect(canSteer(run({ status: 'completed' }))).toBe(false);
    expect(canSteer(null)).toBe(false);
  });

  it('polls while the view is open or a run is moving, and not otherwise', () => {
    expect(shouldPoll(true, [])).toBe(true);
    expect(shouldPoll(false, [])).toBe(false);
    expect(shouldPoll(false, [run({ status: 'completed' }), run({ status: 'ready' })])).toBe(false);
    expect(shouldPoll(false, [run({ status: 'completed' }), run({ status: 'running' })])).toBe(true);
    expect(shouldPoll(false, [run({ status: 'starting' })])).toBe(true);
  });

  it('hides the feature on a host without the route, and only then', () => {
    expect(runsListUnsupported(404)).toBe(true);
    expect(runsListUnsupported(405)).toBe(true);
    expect(runsListUnsupported(500)).toBe(false);
    expect(runsListUnsupported(401)).toBe(false);
    expect(runsListUnsupported(null)).toBe(false);
  });

  it('keeps the furthest outcome of each steering message', () => {
    const outcomes = steerOutcomes([
      steer(3, 'accepted', 'steer-1'),
      steer(4, 'accepted', 'steer-2'),
      steer(6, 'delivered', 'steer-1'),
      steer(9, 'returned', 'steer-2'),
      steer(10, 'no_active_turn'),
      { ...steer(11, 'accepted', 'steer-3'), event: 'trace' },
    ]);
    expect([...outcomes]).toEqual([['steer-1', 'delivered'], ['steer-2', 'returned']]);
  });

  it('does not let a late accepted overwrite a delivery', () => {
    expect(steerOutcomes([steer(6, 'delivered', 'steer-1'), steer(7, 'accepted', 'steer-1')]).get('steer-1'))
      .toBe('delivered');
  });

  it('tells the person plainly when a message was not used', () => {
    expect(steerNote('accepted').warn).toBe(false);
    expect(steerNote('delivered').warn).toBe(false);
    expect(steerNote('returned')).toEqual({
      text: 'The turn ended before its next model call, so this was not used. Send it as the next message.',
      warn: true,
    });
    expect(steerNote('no_active_turn').warn).toBe(true);
  });
});

describe('budgetView', () => {
  it('shows used of ceiling with a fraction for the bar', () => {
    expect(budgetView(1204, 8000, 'en-US')).toEqual({
      label: '1,204 of 8,000 tokens',
      fraction: 1204 / 8000,
      tone: 'ok',
      note: 'The run stops by itself at the ceiling.',
    });
  });

  it('warns from 80% and is spent at the ceiling, never past a full bar', () => {
    expect(budgetView(6400, 8000, 'en-US').tone).toBe('near');
    expect(budgetView(6399, 8000, 'en-US').tone).toBe('ok');
    const spent = budgetView(9100, 8000, 'en-US');
    expect(spent.tone).toBe('spent');
    expect(spent.fraction).toBe(1);
    expect(spent.label).toBe('9,100 of 8,000 tokens');
    expect(spent.note).toBe('The run reached its ceiling and was stopped. Start a new run to go on.');
  });

  it('says so when there is no ceiling', () => {
    expect(budgetView(1, null, 'en-US')).toEqual({
      label: '1 token', fraction: null, tone: 'ok', note: 'This run has no token ceiling.',
    });
    expect(budgetView(0, undefined, 'en-US').label).toBe('0 tokens');
    expect(budgetView(12, 0, 'en-US').fraction).toBeNull();
  });
});

describe('runs holding a tool call', () => {
  const base = {
    id: 'r', project_id: 'p', project_name: 'Desk', entrypoint_id: 'e', entrypoint_name: 'Chat',
    target: 'native' as const, status: 'running' as const, started_at: '', last_sequence: 4,
    pending_interrupt: false, tokens_used: 0, steps_started: 1, steps_total: 1,
  };
  const call = (name: string) => ({ call_id: name, name, arguments: {} });

  it('count as waiting for you and say what for', () => {
    const one = { ...base, held_tool_calls: [call('delete_file')] };
    expect(runBucket(one)).toBe('waiting');
    expect(waitingCount([one, base])).toBe(1);
    expect(runActivity(one)).toBe('Waiting for you to allow delete_file');
    expect(runActivity({ ...base, held_tool_calls: [call('a'), call('b')] }))
      .toBe('Waiting for you to allow 2 tool calls');
    expect(runBucket({ ...base, held_tool_calls: [] })).toBe('running');
    // A run whose worker has exited is not waiting for anybody.
    expect(runBucket({ ...one, status: 'stopped' })).toBe('finished');
  });
});
