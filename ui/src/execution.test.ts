import { describe, expect, it } from 'vitest';
import { deriveExecution, toolFailure, type RunInput } from './execution';
import type { TargetEvent } from './api';
import type { Project } from './types';

const project = {
  id: 'p', version: '3.0', name: 'Run test', description: '', runtime: 'managed', provider: 'openai',
  team: { label: 'Run test', coordinator: null, members: [{ id: 'member', label: 'Main', workflow: 'main', position: [0, 0] }], edges: [], swarms: [], execution: 'sequential', max_depth: 2, shared_guardrails: false },
  workflows: { main: { label: 'main', description: '', channels: [], nodes: [
    { id: 'start', label: 'START', kind: 'start', ports: [], position: [0, 0] },
    { id: 'trigger', label: 'Chat', kind: 'trigger', mode: 'conversation', ports: [], position: [10, 0] },
    { id: 'agent-id', label: 'Assistant', kind: 'agent', model: 'gpt-5-mini', instruction: '', tools: [], ports: [], position: [20, 0] },
    { id: 'end', label: 'END', kind: 'end', ports: [], position: [30, 0] },
  ], edges: [], } }, services: { artifact: 'none', rag: null, memory: 'none', telemetry: null }, cases: [],
} as Project;

const event = (sequence: number, kind: string, payload: Record<string, unknown> | null = null): TargetEvent => ({
  protocol_version: '1.0', request_id: null, session_id: 'run', sequence, event: kind, payload,
});

describe('deriveExecution', () => {
  it('keeps multiple turns in protocol order and joins streamed chunks', () => {
    const inputs: RunInput[] = [
      { id: 'i1', runId: 'run', text: 'First', afterSequence: 1, sentAt: 1 },
      { id: 'i2', runId: 'run', text: 'Second', afterSequence: 5, sentAt: 2 },
    ];
    const model = deriveExecution(project, 'main', [
      event(1, 'session_started', {}),
      event(2, 'output_chunk', { text: 'One ' }),
      event(3, 'output_chunk', { text: 'reply' }),
      event(4, 'completed'),
      event(6, 'output_chunk', { text: 'Two' }),
      event(7, 'completed'),
    ], inputs);
    expect(model.transcript.map((item) => `${item.role}:${item.text}`)).toEqual([
      'user:First', 'agent:One reply', 'user:Second', 'agent:Two',
    ]);
  });

  it('turns trace node lifecycle and state deltas into animation and timeline data', () => {
    const model = deriveExecution(project, 'main', [
      event(1, 'trace', { value: { type: 'node_start', node: 'Assistant', step: 1 } }),
      event(2, 'state_change', { delta: { answer: 42 } }),
      event(3, 'trace', { value: { type: 'node_end', node: 'Assistant', duration_ms: 12 } }),
      event(4, 'response', { content: { text: 'Done' } }),
      event(5, 'completed'),
    ], []);
    expect(model.visits[0]).toMatchObject({ nodeId: 'agent-id', startSequence: 1, endSequence: 3, durationMs: 12 });
    expect(model.snapshots[0]?.state).toEqual({ answer: 42 });
    expect(model.path).toContain('agent-id');
    expect(model.transcript[0]).toMatchObject({ label: 'Assistant', nodeId: 'agent-id' });
    expect(model.status).toBe('completed');
  });

  it('surfaces failures and pending interrupts', () => {
    const interrupted = deriveExecution(project, 'main', [
      event(1, 'interrupt', { interrupt_id: 'interrupt-1', request: { message: 'Approve deployment?' } }),
    ], []);
    expect(interrupted.pendingInterrupt?.message).toBe('Approve deployment?');
    expect(interrupted.status).toBe('interrupted');

    const failed = deriveExecution(project, 'main', [
      event(1, 'failure', { code: 'model_failed', message: 'Provider unavailable' }),
    ], []);
    expect(failed.transcript[0]).toMatchObject({ role: 'error', text: 'Provider unavailable' });
    expect(failed.entries[0]).toMatchObject({ level: 'error', category: 'error' });
  });

  it('keeps a steered message inside the turn it was sent to', () => {
    const inputs: RunInput[] = [
      { id: 'i1', runId: 'run', text: 'Start', afterSequence: 1, sentAt: 1 },
      { id: 's1', runId: 'run', text: 'Use metric units', afterSequence: 3, sentAt: 2, steered: true },
    ];
    const model = deriveExecution(project, 'main', [
      event(1, 'session_started', {}),
      event(2, 'trace', { value: { type: 'node_start', node: 'Assistant' } }),
      event(3, 'output_chunk', { text: 'Working. ', node: 'Assistant' }),
      event(4, 'steer', { status: 'accepted', steer_id: 'steer-1' }),
      event(5, 'steer', { status: 'delivered', steer_id: 'steer-1' }),
      event(6, 'output_chunk', { text: 'In metres.', node: 'Assistant' }),
    ], inputs);
    // Still the one running turn on the one node: a steer starts nothing.
    expect(model.status).toBe('running');
    expect(model.activeNodeId).toBe('agent-id');
    expect(model.visits).toHaveLength(1);
    expect(model.transcript.map((item) => `${item.role}:${item.text}`)).toEqual([
      'user:Start', 'agent:Working. In metres.', 'user:Use metric units',
    ]);
    expect(model.entries.filter((entry) => entry.summary.startsWith('Steering message')).map((entry) => entry.level))
      .toEqual(['info', 'info']);
  });

  it('warns when a steered message came back unused', () => {
    const model = deriveExecution(project, 'main', [
      event(1, 'completed'),
      event(2, 'steer', { status: 'returned', steer_id: 'steer-1', message: 'steer_returned_no_safe_point' }),
    ], []);
    expect(model.status).toBe('completed');
    expect(model.entries.at(-1)).toMatchObject({
      level: 'warning',
      summary: 'Steering message not used: the turn ended before its next model call',
    });
  });

  it('treats usage as accounting and a budget stop as the end of the run', () => {
    const model = deriveExecution(project, 'main', [
      event(1, 'trace', { value: { type: 'node_start', node: 'Assistant' } }),
      event(2, 'trace', { value: { phase: 'usage', total_tokens: 40, turn_tokens: 40, node: 'Assistant' } }),
      event(3, 'cancelled', { reason: 'run_token_budget_exceeded: the run used 120 of its 100 tokens' }),
    ], []);
    expect(model.visits).toHaveLength(1);
    expect(model.entries[1]).toMatchObject({ category: 'model', summary: 'Model call used 40 tokens' });
    expect(model.status).toBe('cancelled');
    expect(model.transcript.at(-1)).toMatchObject({
      role: 'error',
      label: 'Stopped',
      text: 'This run reached its token ceiling and was stopped. Start a new run to go on.',
    });
  });
});

describe('drawings in the conversation', () => {
  it('shows a draw tool as the drawing it made, and only the newest version of a surface live', async () => {
    const { refundForm } = await import('./drawn/fixtures');
    const first = refundForm(1);
    const second = refundForm(2);
    const model = deriveExecution(project, 'main', [
      event(1, 'tool_call', { name: 'render_form', call_id: 'c1', arguments: {} }),
      event(2, 'tool_result', { name: 'render_form', call_id: 'c1', result: { drawn: first } }),
      event(3, 'tool_call', { name: 'lookup_order', call_id: 'c2', arguments: {} }),
      event(4, 'tool_result', { name: 'lookup_order', call_id: 'c2', result: { order: 'A1' } }),
      event(5, 'tool_result', { name: 'patch_surface', call_id: 'c3', result: { drawn: second } }),
    ], []);
    const roles = model.transcript.map((item) => item.role);
    expect(roles).toEqual(['drawn', 'tool', 'tool', 'drawn']);
    expect(model.transcript.some((item) => item.text === 'render_form')).toBe(false);
    const drawings = model.transcript.filter((item) => item.role === 'drawn');
    expect(drawings.map((item) => [item.drawn?.version, item.superseded ?? false])).toEqual([[1, true], [2, false]]);
    // The Events view still has the draw tool's call and result.
    expect(model.entries.some((entry) => entry.summary === 'Calling render_form')).toBe(true);
  });
});

describe('a tool that failed', () => {
  it('reads as the reason, not as completed', () => {
    expect(toolFailure({ error: "tool 'render_form' failed: tool.forbidden (genui.refused.cannot_show): Not shown: this home can't show it." }))
      .toBe("Not shown: this home can't show it.");
    expect(toolFailure({ error: "tool 'render_form' was not run: the call was cut off before its arguments were complete." }))
      .toBe('the call was cut off before its arguments were complete.');
    expect(toolFailure({ ok: true })).toBeNull();
    expect(toolFailure('error')).toBeNull();
    expect(toolFailure({ error: 'x'.repeat(400) })!.length).toBe(160);
  });
});

describe('an agent message', () => {
  it('starts again after a tool step instead of running on', () => {
    const model = deriveExecution(project, 'main', [
      event(1, 'output_chunk', { text: 'Here is a form.', node: 'Assistant' }),
      event(2, 'tool_call', { name: 'issue_refund', call_id: 'c1', arguments: {}, node: 'Assistant' }),
      event(3, 'tool_result', { name: 'issue_refund', call_id: 'c1', result: { ok: true }, node: 'Assistant' }),
      event(4, 'output_chunk', { text: 'Your refund went through.', node: 'Assistant' }),
    ], []);
    expect(model.transcript.filter((item) => item.role === 'agent').map((item) => item.text))
      .toEqual(['Here is a form.', 'Your refund went through.']);
  });

  it('does not show the hold for a person as a failed tool', () => {
    const model = deriveExecution(project, 'main', [
      event(1, 'tool_result', { name: 'issue_refund', call_id: 'c1', result: { error: "Tool 'issue_refund' requires confirmation: a person asked for it" } }),
    ], []);
    expect(model.transcript.some((item) => item.text.includes('failed'))).toBe(false);
  });
});

describe('a workflow run', () => {
  it('follows a step reported under its runtime name to the node drawn for it', () => {
    const routed = structuredClone(project);
    const nodes = routed.workflows.main!.nodes;
    nodes.splice(3, 0, {
      id: 'desk-agent', label: 'Billing desk', kind: 'agent', model: 'gpt-5-mini', instruction: '', tools: [], ports: [],
      position: [25, 0], step: { workflow: 'w', workflowName: 'Support triage', workflowDescription: '', node: 'n', key: 'billing', name: 'Billing' },
    });
    const model = deriveExecution(routed, 'main', [
      event(1, 'trace', { value: { type: 'node_start', node: 'Support triage' } }),
      event(2, 'trace', { value: { type: 'node_start', node: 'billing' } }),
      event(3, 'output_chunk', { text: 'Billing has it.' }),
      event(4, 'trace', { value: { type: 'node_end', node: 'billing', duration_ms: 5 } }),
      event(5, 'completed'),
    ], []);
    expect(model.path).toContain('desk-agent');
    expect(model.visits.some((visit) => visit.nodeId === 'desk-agent')).toBe(true);
  });
});

describe('the provider\'s web search as a step', () => {
  it('says what it searched for and how much it found', async () => {
    const { toolCallText, toolResultText } = await import('./execution');
    expect(toolCallText('web_search', { query: 'latest Rust release' })).toBe('Searching the web for "latest Rust release"');
    expect(toolResultText('web_search', { results: [{ url: 'https://a' }, { url: 'https://b' }] })).toBe('Found 2 pages');
    expect(toolResultText('web_search', { results: [{ url: 'https://a' }] })).toBe('Found 1 page');
    expect(toolCallText('lookup_order', { id: 4 })).toBe('lookup_order');
    expect(toolResultText('lookup_order', {})).toBe('lookup_order completed');
  });
});

describe('steps that report nothing of their own', () => {
  it('lights a router the run went through between two agent steps, and an action before END', () => {
    const routed = structuredClone(project);
    const main = routed.workflows.main!;
    const step = (node: string, key: string) => ({ workflow: 'w', workflowName: 'Triage', workflowDescription: '', node, key, name: key });
    main.nodes.splice(2, 1,
      { id: 'triage', label: 'Triage', kind: 'agent', model: 'm', instruction: '', tools: [], ports: [], position: [0, 0], step: step('n1', 'triage') },
      { id: 'route', label: 'Route', kind: 'action', action: 'router', ports: [], position: [0, 0], step: step('n2', 'route') },
      { id: 'billing', label: 'Billing', kind: 'agent', model: 'm', instruction: '', tools: [], ports: [], position: [0, 0], step: step('n3', 'billing') },
      { id: 'stamp', label: 'Stamp', kind: 'action', action: 'set', ports: [], position: [0, 0], step: step('n4', 'stamp') },
    );
    main.edges = [
      { from: 'start', to: 'trigger', channel: '' },
      { from: 'trigger', to: 'triage', channel: 'input' },
      { from: 'triage', to: 'route', channel: '' },
      { from: 'route', to: 'billing', channel: 'billing' },
      { from: 'billing', to: 'stamp', channel: '' },
      { from: 'stamp', to: 'end', channel: '' },
    ];
    const model = deriveExecution(routed, 'main', [
      event(1, 'trace', { value: { type: 'node_start', node: 'triage' } }),
      event(2, 'output_chunk', { text: 'billing' }),
      event(3, 'trace', { value: { type: 'node_end', node: 'triage', duration_ms: 4 } }),
      event(4, 'trace', { value: { type: 'node_start', node: 'billing' } }),
      event(5, 'output_chunk', { text: 'Billing has it.' }),
      event(6, 'trace', { value: { type: 'node_end', node: 'billing', duration_ms: 6 } }),
      event(7, 'response', { content: { text: 'Billing has it.' } }),
      event(8, 'completed'),
    ], [{ id: 'i1', runId: 'run', text: 'Charged twice', afterSequence: 0, sentAt: 1 }]);
    expect(model.path).toEqual(['start', 'trigger', 'triage', 'route', 'billing', 'stamp', 'end']);
    expect(model.visits.map((visit) => `${visit.nodeId}${visit.passedThrough ? ' (passed)' : ''}`))
      .toEqual(['triage', 'route (passed)', 'billing', 'stamp (passed)']);
    // The answer is said once.
    expect(model.transcript.filter((item) => item.role === 'agent').map((item) => item.text))
      .toEqual(['billing', 'Billing has it.']);
  });
});

describe('a model router\'s choice', () => {
  it('is a step, and the specialist\'s reply is its own message', () => {
    const at = (sequence: number, text: string, node: string) => ({
      protocol_version: '1', sequence, event: 'output_chunk', payload: { text, node },
    }) as unknown as TargetEvent;
    const view = deriveExecution(null, null, [
      at(1, '[Routing to: billing]', 'Desk'),
      at(2, 'I can help with that charge.', 'Billing'),
    ], []);
    const texts = view.transcript.map((item) => [item.role, item.text]);
    expect(texts).toContainEqual(['tool', 'Routed to billing']);
    expect(texts).toContainEqual(['agent', 'I can help with that charge.']);
    expect(texts.some(([, text]) => String(text).includes('[Routing'))).toBe(false);
  });
});

describe('a run that continues an earlier conversation', () => {
  it('says so at the start, with how much the agent remembers', () => {
    const view = deriveExecution(null, null, [
      { protocol_version: '1', sequence: 2, event: 'trace', payload: { value: { phase: 'remembered', count: 3 } } } as unknown as TargetEvent,
    ], []);
    expect(view.transcript.map((item) => item.text)).toEqual([
      'Continues an earlier conversation: the agent remembers 3 earlier exchanges',
    ]);
  });
});
