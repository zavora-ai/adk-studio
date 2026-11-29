import { describe, expect, it } from 'vitest';
import { History, TEAM, composable, trail, wf } from './scope';
import { catalog, dropHint } from './palette';
import type { Project } from './types';

function project(): Project {
  const empty = (label: string) => ({
    label, description: '', channels: [], edges: [],
    nodes: [{ id: 'start', label: 'START', kind: 'start' as const, ports: [], position: [0, 0] as [number, number] }],
  });
  const p: Project = {
    id: 'x', version: '3.0', name: 'pod', description: '', runtime: 'graph', provider: 'gemini',
    team: {
      label: 'Acme pod', coordinator: null,
      members: [{ id: 'm0', label: 'Main', workflow: 'main', position: [0, 0] }],
      edges: [], swarms: [], execution: 'sequential', max_depth: 2, shared_guardrails: false,
    },
    workflows: { main: empty('lead-intake'), child: empty('enrichment'), other: empty('outreach') },
    services: { artifact: 'none', rag: null, memory: 'none', telemetry: null },
    cases: [],
  };
  // main composes child
  p.workflows.main!.nodes.push({
    id: 'sg', label: 'Enrichment', kind: 'subgraph', workflow: 'child',
    ports: [], position: [0, 0],
  });
  return p;
}

describe('scope', () => {
  it('builds a breadcrumb through the composition chain', () => {
    const p = project();
    expect(trail(TEAM, p)).toEqual([TEAM]);
    expect(trail(wf('main'), p)).toEqual([TEAM, wf('main')]);
    // child is composed by main, so the trail goes team / main / child
    expect(trail(wf('child'), p)).toEqual([TEAM, wf('main'), wf('child')]);
  });

  it('never offers a workflow that would compose itself or an ancestor', () => {
    const p = project();
    expect(composable(wf('main'), p)).toEqual(['child', 'other']);
    // inside child, main is its parent — composing it back is a cycle
    expect(composable(wf('child'), p)).toEqual(['other']);
    expect(composable(TEAM, p)).toEqual([]);
  });

  it('survives a cycle in the data without hanging', () => {
    const p = project();
    // child composes main, and main composes child
    p.workflows.child!.nodes.push({
      id: 'back', label: 'Main', kind: 'subgraph', workflow: 'main',
      ports: [], position: [0, 0],
    });
    expect(() => trail(wf('child'), p)).not.toThrow();
    expect(composable(wf('child'), p)).not.toContain('child');
  });
});

describe('history', () => {
  it('tracks back and forward and names the destination', () => {
    const h = new History(wf('main'));
    expect(h.canBack).toBe(false);
    h.go(TEAM);
    expect(h.canBack).toBe(true);
    expect(h.peek(-1)).toEqual(wf('main'));
    h.move(-1);
    expect(h.current).toEqual(wf('main'));
    expect(h.canForward).toBe(true);
    h.move(1);
    expect(h.current).toEqual(TEAM);
  });

  it('ignores a move to where it already is', () => {
    const h = new History(TEAM);
    h.go(TEAM);
    expect(h.canBack).toBe(false);
  });

  it('truncates the forward branch on a new destination, like a browser', () => {
    const h = new History(wf('main'));
    h.go(TEAM);
    h.move(-1);
    h.go(wf('other'));
    expect(h.canForward).toBe(false);
    expect(h.peek(-1)).toEqual(wf('main'));
  });
});

describe('palette', () => {
  it('is a different catalog on each plane', () => {
    const p = project();
    const team = catalog(TEAM, p).map((g) => g.group);
    const work = catalog(wf('main'), p).map((g) => g.group);
    expect(team).toContain('Roles');
    expect(team).toContain('Workflows in this project');
    expect(work).toContain('Agents');
    expect(work).toContain('Integration');
    // Barely overlapping catalogs are the evidence the split is real.
    expect(team.filter((g) => work.includes(g))).toEqual([]);
  });

  it('offers composition only where it is legal', () => {
    const p = project();
    const groups = catalog(wf('child'), p);
    const compose = groups.find((g) => g.group === 'Compose');
    expect(compose!.items.map((i) => i.key)).toEqual(['sg_other']);
    // The team plane never composes: that is a workflow-plane operation.
    expect(catalog(TEAM, p).some((g) => g.group === 'Compose')).toBe(false);
  });

  it('tells an attachment where it may be dropped', () => {
    const items = catalog(wf('main'), null).flatMap((g) => g.items);
    const artifact = items.find((i) => i.key === 'art_load')!;
    const http = items.find((i) => i.key === 'http')!;
    // The inherited tooltip said "Drag onto the canvas" for all 16 attachments.
    expect(dropHint(artifact)).toBe('Drag onto an agent');
    expect(dropHint(http)).toBe('Drag onto the canvas');
    expect(artifact.needs).toBe('artifact');
  });

  it('lists every project workflow as a candidate member', () => {
    const items = catalog(TEAM, project()).flatMap((g) => g.items).map((i) => i.key);
    expect(items).toContain('wf_main');
    expect(items).toContain('wf_child');
    expect(items).toContain('coordinator');
  });
});
