import { describe, expect, it } from 'vitest';
import { evaluate, type GuideContext } from './guide';
import type { Project } from './types';

function project(over: Partial<Project> = {}): Project {
  return {
    id: 'x', version: '3.0', name: 'Acme pod', description: '',
    runtime: 'graph', provider: 'gemini',
    team: {
      label: 'Acme pod', coordinator: null,
      members: [{ id: 'm0', label: 'Main', workflow: 'main', position: [0, 0] }],
      edges: [], swarms: [], execution: 'sequential', max_depth: 2, shared_guardrails: false,
    },
    workflows: {
      main: {
        label: 'workflow', description: '', channels: [], edges: [],
        nodes: [
          { id: 'start', label: 'START', kind: 'start', ports: [], position: [0, 0] },
          { id: 'entry', label: 'Manual', kind: 'trigger', mode: 'manual', ports: [], position: [0, 0] },
        ],
      },
    },
    services: { artifact: 'none', rag: null, memory: 'none', telemetry: null },
    cases: [],
    ...over,
  };
}

const ctx = (over: Partial<GuideContext> = {}): GuideContext => ({
  project: project(), findings: [], run: null, generated: false, ...over,
});

describe('the guide is gated on state, never on a timer', () => {
  it('counts a blank project as partly done, because the entry point is placed', () => {
    const g = evaluate(ctx());
    const by = Object.fromEntries(g.steps.map((s) => [s.id, s.ok]));
    expect(by.name).toBe(true);
    expect(by.entry).toBe(true);   // arrives placed
    expect(by.agent).toBe(false);
    expect(by.clean).toBe(true);   // nothing needs anything yet: self-clearing
    expect(g.done).toBeLessThan(g.required);
  });

  it('marks the first unfinished required step as current', () => {
    const g = evaluate(ctx());
    expect(g.steps.find((s) => s.current)?.id).toBe('agent');
  });

  it('advances only when the project actually satisfies the step', () => {
    const p = project();
    p.workflows.main!.nodes.push({
      id: 'a1', label: 'a1', kind: 'agent', model: 'gemini-2.5-flash',
      instruction: 'Classify.', tools: [], ports: [], position: [0, 0],
    });
    const before = evaluate(ctx()).done;
    const after = evaluate(ctx({ project: p })).done;
    expect(after).toBe(before + 1);
  });

  it('an outstanding error holds the clean step open', () => {
    const g = evaluate(ctx({
      findings: [{
        code: 'service_unmet', severity: 'error', message: 'x',
        workflow: 'main', node: 'a1', member: null, edge: null,
      }],
    }));
    expect(g.steps.find((s) => s.id === 'clean')!.ok).toBe(false);
  });

  it('a warning does not', () => {
    const g = evaluate(ctx({
      findings: [{
        code: 'orphan_workflow', severity: 'warning', message: 'x',
        workflow: null, node: null, member: null, edge: null,
      }],
    }));
    expect(g.steps.find((s) => s.id === 'clean')!.ok).toBe(true);
  });

  it('passing cases are not enough if one became unjudgeable', () => {
    const run = {
      summary: '', passed: 1, total: 2, unrunnable: ['c2'],
      regressions: [], outcomes: [], has_baseline: true,
    };
    expect(evaluate(ctx({ run })).steps.find((s) => s.id === 'verify')!.ok).toBe(false);
  });

  it('tests in the project file that pass count as verified and built', () => {
    const g = evaluate(ctx({ testsPassed: true }));
    expect(g.steps.find((s) => s.id === 'verify')!.ok).toBe(true);
    expect(g.steps.find((s) => s.id === 'builds')!.ok).toBe(true);
    expect(evaluate(ctx({ testsPassed: false })).steps.find((s) => s.id === 'verify')!.ok).toBe(false);
  });

  it('excludes optional steps from the count', () => {
    const g = evaluate(ctx());
    expect(g.required).toBe(g.steps.filter((s) => !s.optional).length);
    expect(g.steps.some((s) => s.optional)).toBe(true);
  });

  it('never marks an optional step as the current one', () => {
    // Everything required done except publish, which is deliberately never done.
    const p = project();
    p.workflows.main!.nodes.push({
      id: 'a1', label: 'a1', kind: 'agent', model: 'm', instruction: 'i',
      tools: [], ports: [], position: [0, 0],
    });
    const run = { summary: '', passed: 1, total: 1, unrunnable: [], regressions: [], outcomes: [], has_baseline: true };
    const g = evaluate({ project: p, findings: [], run, generated: true });
    expect(g.steps.find((s) => s.current)?.id).toBe('ship');
  });
});
