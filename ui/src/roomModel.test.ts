import { describe, expect, it } from 'vitest';
import type { TargetEvent } from './api';
import { deriveExecution } from './execution';
import {
  BUILDER_TARGET, agentKindOf, awayFor, heldAgentName, stripStatus, kindColor, parseComposer, readRoomQuery, readSeen, stripSteps,
  suggestionsFor, targetsOf, tokenLine, watchSummary, writeSeen,
} from './roomModel';
import type { RunSummary } from './runs';
import type { TestReport } from './testsModel';
import type { Project } from './types';

const project = {
  id: 'p', version: '3.0', name: 'Support desk', description: '', runtime: 'managed', provider: 'anthropic',
  team: { label: 'Support desk', coordinator: null, members: [{ id: 'm', label: 'Main', workflow: 'main', position: [0, 0] }], edges: [], swarms: [], execution: 'sequential', max_depth: 2, shared_guardrails: false },
  workflows: { main: { label: 'main', description: '', channels: [], edges: [], nodes: [
    { id: 'start', label: 'START', kind: 'start', ports: [], position: [0, 0] },
    { id: 'chat', label: 'Chat', kind: 'trigger', mode: 'conversation', ports: [], position: [10, 0] },
    { id: 'triage', label: 'Triage', kind: 'agent', agentKind: 'llm_conditional', model: 'm', instruction: '', tools: [], ports: [], position: [20, 0] },
    { id: 'refunds', label: 'Refunds', kind: 'agent', agentKind: 'llm', model: 'm', instruction: '', tools: [], ports: [], position: [40, 0] },
    { id: 'billing', label: 'Billing', kind: 'agent', model: 'm', instruction: '', tools: [], ports: [], position: [30, 0] },
    { id: 'end', label: 'END', kind: 'end', ports: [], position: [60, 0] },
  ] } }, services: { artifact: 'none', rag: null, memory: 'none', telemetry: null }, cases: [],
} as Project;

const event = (sequence: number, kind: string, payload: Record<string, unknown> | null = null): TargetEvent => ({
  protocol_version: '1.1', request_id: null, session_id: 'run', sequence, event: kind, payload,
});

const trace = (sequence: number, type: string, node: string) => event(sequence, 'trace', { value: { type, node } });

const run = (over: Partial<RunSummary> = {}): RunSummary => ({
  id: 'run', project_id: 'p', project_name: 'Support desk', entrypoint_id: 'chat', entrypoint_name: 'Chat',
  target: 'native', status: 'completed', started_at: '2026-11-21T10:00:00Z', last_sequence: 4,
  pending_interrupt: false, tokens_used: 0, steps_started: 0, steps_total: 1, ...over,
});

describe('reading the room from the address', () => {
  it('knows the room, its project, mode and theme', () => {
    expect(readRoomQuery('?view=room&project=p1&mode=watch&embed=vscode&theme=dark')).toEqual({
      room: true, project: 'p1', mode: 'watch', embed: 'vscode', theme: 'dark',
    });
    expect(readRoomQuery('?project=p1&mode=dance&theme=sepia')).toEqual({
      room: false, project: 'p1', mode: null, embed: null, theme: null,
    });
  });
});

describe('who is speaking', () => {
  it('colours an agent by its node kind, as the canvas does', () => {
    expect(kindColor('llm')).toBe('var(--node-agent)');
    expect(kindColor('llm_conditional')).toBe('var(--node-router)');
    expect(kindColor('sequential')).toBe('var(--node-sequential)');
    expect(kindColor('builder')).toBe('var(--accent-primary)');
    expect(kindColor(undefined)).toBe('var(--node-agent)');
    expect(agentKindOf(project, 'main', 'triage')).toBe('llm_conditional');
    expect(agentKindOf(project, 'main', 'billing')).toBe('llm');
    expect(agentKindOf(project, 'main', 'chat')).toBeUndefined();
  });
});

describe('the live strip', () => {
  it('shows the agents in canvas order before anything runs', () => {
    const idle = deriveExecution(project, 'main', [], []);
    expect(stripSteps(project, 'main', idle)).toEqual([
      { id: 'triage', label: 'Triage', state: 'idle' },
      { id: 'billing', label: 'Billing', state: 'idle' },
      { id: 'refunds', label: 'Refunds', state: 'idle' },
    ]);
  });

  it('follows the run: done, the one working now, and one held for a person', () => {
    const working = deriveExecution(project, 'main', [
      trace(1, 'node_start', 'Triage'), trace(2, 'node_end', 'Triage'), trace(3, 'node_start', 'Refunds'),
    ], [{ id: 'i', runId: 'run', text: 'hi', afterSequence: 0, sentAt: 0 }]);
    expect(stripSteps(project, 'main', working).map((step) => `${step.label}:${step.state}`))
      .toEqual(['Triage:done', 'Refunds:live']);

    const held = deriveExecution(project, 'main', [
      trace(1, 'node_start', 'Triage'), trace(2, 'node_end', 'Triage'),
      event(3, 'tool_approval', { status: 'requested', call_id: 'c1', name: 'issue_refund', node: 'Refunds' }),
    ], []);
    expect(stripSteps(project, 'main', held).map((step) => `${step.label}:${step.state}`))
      .toEqual(['Triage:done', 'Refunds:held']);
  });
});

describe('the composer', () => {
  const targets = targetsOf(project, 'main');

  it('offers the ways in, then the Builder', () => {
    expect(targets.map((target) => target.label)).toEqual(['Chat', 'Builder']);
    expect(targets[1]).toBe(BUILDER_TARGET);
  });

  it('suggests commands after a slash and people after an at sign', () => {
    expect(suggestionsFor('/', targets).map((s) => s.label)).toEqual(['/new', '/test', '/stop']);
    expect(suggestionsFor('/te', targets).map((s) => s.label)).toEqual(['/test']);
    expect(suggestionsFor('@b', targets).map((s) => s.label)).toEqual(['@Builder']);
    expect(suggestionsFor('@', targets)).toHaveLength(2);
    expect(suggestionsFor('hello /new', targets)).toEqual([]);
  });

  it('reads a command, a message, and a message for someone', () => {
    expect(parseComposer('  /test ', targets)).toEqual({ kind: 'command', name: 'test' });
    expect(parseComposer('/dance', targets)).toEqual({ kind: 'message', text: '/dance', target: null });
    expect(parseComposer('Where is my order?', targets)).toEqual({ kind: 'message', text: 'Where is my order?', target: null });
    expect(parseComposer('@Builder add a refunds agent', targets)).toEqual({ kind: 'message', text: 'add a refunds agent', target: BUILDER_TARGET });
    expect(parseComposer('@builder', targets)).toBeNull();
    expect(parseComposer('   ', targets)).toBeNull();
  });

  it('says what has been spent', () => {
    expect(tokenLine(4100, 200_000)).toBe('4.1k of 200k');
    expect(tokenLine(0, null)).toBeNull();
    expect(tokenLine(950, null)).toBe('950 tokens');
  });
});

describe('watch', () => {
  it('remembers when the person last looked, and survives storage that refuses', () => {
    const values = new Map<string, string>();
    const storage = { getItem: (key: string) => values.get(key) ?? null, setItem: (key: string, value: string) => { values.set(key, value); } };
    expect(readSeen(storage, 'p')).toBeNull();
    writeSeen(storage, 'p', 1234);
    expect(readSeen(storage, 'p')).toBe(1234);
    const refusing = { getItem: () => { throw new Error('denied'); }, setItem: () => { throw new Error('denied'); } };
    expect(readSeen(refusing, 'p')).toBeNull();
    expect(() => writeSeen(refusing, 'p', 1)).not.toThrow();
    expect(readSeen(undefined, 'p')).toBeNull();
  });

  it('says how long it has been', () => {
    expect(awayFor(0, 30_000)).toBe('under a minute');
    expect(awayFor(0, 25 * 60_000)).toBe('25 min');
    expect(awayFor(0, (3 * 60 + 12) * 60_000)).toBe('3 h 12 min');
    expect(awayFor(0, 3 * 3_600_000)).toBe('3 h');
    expect(awayFor(0, 72 * 3_600_000)).toBe('3 days');
  });

  it('sums up what ran since the last look', () => {
    const seen = Date.parse('2026-11-21T09:00:00Z');
    const now = Date.parse('2026-11-21T12:12:00Z');
    const report = { totals: { passed: 3, failed: 1, not_run: 0, regressed: 1 } } as TestReport;
    const summary = watchSummary([
      run({ id: 'a' }),
      run({ id: 'b', status: 'failed' }),
      run({ id: 'c', status: 'running' }),
      run({ id: 'd', status: 'running', held_tool_calls: [{ call_id: 'x', name: 'issue_refund', arguments: {} }] }),
      run({ id: 'old', started_at: '2026-11-20T10:00:00Z' }),
    ], seen, report, now);
    expect(summary.title).toBe('While you were away · 3 h 12 min');
    expect(summary.waiting).toBe(1);
    expect(summary.lines).toEqual([
      '4 conversations since you last looked.',
      '1 ended without needing you.',
      '1 failed.',
      '1 running now.',
      '1 test is failing.',
      '1 thing is waiting for you, below.',
    ]);
  });

  it('is plain the first time and when nothing ran', () => {
    expect(watchSummary([], null, null, 0)).toEqual({ title: 'Recent runs', lines: ['Nothing has run yet.'], waiting: 0 });
    expect(watchSummary([run({ started_at: '2026-01-01T00:00:00Z' })], Date.parse('2026-06-01T00:00:00Z'), null, Date.parse('2026-06-01T00:10:00Z')).lines)
      .toEqual(['Nothing new has run.']);
  });
});

describe('names and words on held calls', () => {
  it('shows the agent by its own name, not the host URN', () => {
    expect(heldAgentName('urn:adk:agent:Support%20desk/Refunds', project, 'main', 'Chat')).toBe('Refunds');
    expect(heldAgentName('urn:adk:agent:Support%20desk/refunds', project, 'main', 'Chat')).toBe('Refunds');
    expect(heldAgentName('Somebody%20else', project, 'main', 'Chat')).toBe('Somebody else');
    expect(heldAgentName('bad%zz', project, 'main', 'Chat')).toBe('bad%zz');
    expect(heldAgentName(null, project, 'main', 'Chat')).toBe('Chat');
  });

  it('says the run waits for you when a step is held', () => {
    expect(stripStatus([{ id: 'a', label: 'A', state: 'held' }], 'running')).toBe('waiting for you');
    expect(stripStatus([{ id: 'a', label: 'A', state: 'done' }], 'completed')).toBe('your turn');
    expect(stripStatus([], 'failed')).toBe('failed');
  });
});

describe('teaching from the conversation', () => {
  const exchange = { runId: 'run-7', agent: 'Refunds', asked: 'Can I get my money back?', answered: 'Yes, I have refunded you.\n' };

  it('gives the Builder the run, the exchange and the correction', async () => {
    const { teachMessage } = await import('./roomModel');
    const message = teachMessage(exchange, ' Say a person approves refunds first. ');
    expect(message).toContain('In run run-7, Refunds was asked "Can I get my money back?" and answered "Yes, I have refunded you."');
    expect(message).toContain('It should have: Say a person approves refunds first.');
    expect(message).toContain('replay that run');
    expect(message).toContain('keep the exchange as a test');
  });

  it('asks for a test that says what made the answer right', async () => {
    const { testMessage } = await import('./roomModel');
    const message = testMessage(exchange);
    expect(message).toContain('from run run-7');
    expect(message).toContain('contains_text');
  });

  it('keeps long replies short in the request', async () => {
    const { teachMessage } = await import('./roomModel');
    const message = teachMessage({ ...exchange, answered: 'x'.repeat(2000) }, 'be brief');
    expect(message.length).toBeLessThan(1000);
  });
});
