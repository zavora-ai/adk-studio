import { describe, expect, it } from 'vitest';
import { plannedOrder } from './order';
import type { WorkflowSchema } from './types';

const node = (id: string, kind: 'start' | 'end' | 'agent' = 'agent') =>
  kind === 'agent'
    ? { id, label: id, kind: 'agent' as const, model: 'm', instruction: 'i', tools: [], ports: [], position: [0, 0] as [number, number] }
    : { id, label: id, kind, ports: [], position: [0, 0] as [number, number] };

const wf = (nodes: ReturnType<typeof node>[], edges: [string, string, string?][]): WorkflowSchema => ({
  label: 'w', description: '', channels: [], nodes,
  edges: edges.map(([from, to, channel]) => ({ from, to, channel: channel ?? '' })),
});

describe('planned order', () => {
  it('walks a chain in order and records the channels', () => {
    const steps = plannedOrder(wf(
      [node('start', 'start'), node('a'), node('b'), node('end', 'end')],
      [['start', 'a'], ['a', 'b', 'lead'], ['b', 'end', 'score']],
    ))!;
    expect(steps.map((s) => s.node)).toEqual(['start', 'a', 'b', 'end']);
    expect(steps.find((s) => s.node === 'b')!.consumes).toEqual(['lead']);
    expect(steps.find((s) => s.node === 'b')!.produces).toEqual(['score']);
  });

  it('marks a fan-out as parallel', () => {
    const steps = plannedOrder(wf(
      [node('start', 'start'), node('a'), node('b'), node('c')],
      [['start', 'a'], ['a', 'b'], ['a', 'c']],
    ))!;
    const b = steps.find((s) => s.node === 'b')!;
    const c = steps.find((s) => s.node === 'c')!;
    expect(b.depth).toBe(c.depth);
    expect(b.parallel).toBe(true);
    // The step before the split is not parallel with anything.
    expect(steps.find((s) => s.node === 'a')!.parallel).toBe(false);
  });

  it('returns null on a cycle rather than looping forever', () => {
    // A graph that contains a loop has no topological order; saying so beats
    // spinning.
    expect(plannedOrder(wf(
      [node('a'), node('b')],
      [['a', 'b'], ['b', 'a']],
    ))).toBeNull();
  });

  it('handles a workflow with no edges', () => {
    const steps = plannedOrder(wf([node('a'), node('b')], []))!;
    expect(steps).toHaveLength(2);
    expect(steps.every((s) => s.depth === 0)).toBe(true);
    expect(steps.every((s) => s.parallel)).toBe(true);
  });
});
