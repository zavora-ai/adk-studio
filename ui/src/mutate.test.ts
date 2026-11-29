import { describe, expect, it } from 'vitest';
import { mutate } from './mutate';
import { TEAM, wf } from './scope';
import type { Project } from './types';

function project(): Project {
  const p: Project = {
    id: 'x', version: '3.0', name: 'p', description: '', runtime: 'graph', provider: 'gemini',
    team: {
      label: 't', coordinator: null,
      members: [{ id: 'm0', label: 'Main', workflow: 'main', position: [0, 0] }],
      edges: [], swarms: [], execution: 'sequential', max_depth: 2, shared_guardrails: false,
    },
    workflows: {
      main: {
        label: 'main', description: '', channels: [],
        nodes: [
          { id: 'start', label: 'START', kind: 'start', ports: [], position: [0, 200] },
          { id: 'a', label: 'Intake', kind: 'agent', model: 'm', instruction: 'i', tools: [], ports: [], position: [200, 200] },
          { id: 'end', label: 'END', kind: 'end', ports: [], position: [600, 200] },
        ],
        edges: [{ from: 'start', to: 'a', channel: '' }, { from: 'a', to: 'end', channel: 'out' }],
      },
      child: { label: 'child', description: '', channels: [], nodes: [], edges: [] },
    },
    services: { artifact: 'none', rag: null, memory: 'none', telemetry: null },
    cases: [],
  };
  return p;
}

describe('moving', () => {
  it('moves a workflow node', () => {
    const next = mutate.moveBox(project(), wf('main'), 'a', [320, 160]);
    expect(next.workflows.main!.nodes.find((n) => n.id === 'a')!.position).toEqual([320, 160]);
  });
  it('moves a team member and a coordinator', () => {
    const p = project();
    p.team.coordinator = { id: 'c', label: 'C', model: 'm', instruction: 'i', position: [0, 0] };
    expect(mutate.moveBox(p, TEAM, 'm0', [80, 90]).team.members[0]!.position).toEqual([80, 90]);
    expect(mutate.moveBox(p, TEAM, 'c', [10, 20]).team.coordinator!.position).toEqual([10, 20]);
  });
});

describe('dropping on the workflow plane', () => {
  it('places a node snapped to the grid', () => {
    const r = mutate.applyDrop(project(), wf('main'), 'http', 'HTTP', { on: 'canvas' }, { x: 313, y: 207 });
    const added = r.project.workflows.main!.nodes.find((n) => n.kind === 'action')!;
    expect(added.position).toEqual([320, 208]);
    expect(r.select).toBe(added.id);
  });

  it('attaches a tool to an agent, keeping the palette key', () => {
    const r = mutate.applyDrop(project(), wf('main'), 'art_load', 'Load Artifact',
      { on: 'agent', node: 'a' }, { x: 0, y: 0 });
    const agent = r.project.workflows.main!.nodes.find((n) => n.id === 'a')!;
    expect(agent.kind === 'agent' && agent.tools).toEqual([{ key: 'art_load', name: 'Load Artifact' }]);
    // The key is what makes the service requirement recoverable later.
    expect(r.note).toContain('Attached');
  });

  it('does not attach the same tool twice', () => {
    let p = project();
    p = mutate.applyDrop(p, wf('main'), 'art_load', 'Load Artifact', { on: 'agent', node: 'a' }, { x: 0, y: 0 }).project;
    p = mutate.applyDrop(p, wf('main'), 'art_load', 'Load Artifact', { on: 'agent', node: 'a' }, { x: 0, y: 0 }).project;
    const agent = p.workflows.main!.nodes.find((n) => n.id === 'a')!;
    expect(agent.kind === 'agent' && agent.tools.length).toBe(1);
  });

  it('inserting on a wire splits it and carries the channel upstream', () => {
    const r = mutate.applyDrop(project(), wf('main'), 'http', 'HTTP', { on: 'edge', index: 1 }, { x: 400, y: 200 });
    const w = r.project.workflows.main!;
    const added = w.nodes.find((n) => n.kind === 'action')!;
    // a → new (keeps 'out'), new → end (unlabelled until it declares one)
    expect(w.edges).toEqual([
      { from: 'start', to: 'a', channel: '' },
      { from: 'a', to: added.id, channel: 'out' },
      { from: added.id, to: 'end', channel: '' },
    ]);
  });

  it('a composed workflow arrives labelled with what it contains', () => {
    const r = mutate.applyDrop(project(), wf('main'), 'sg_child', 'child', { on: 'canvas' }, { x: 0, y: 0 });
    const added = r.project.workflows.main!.nodes.find((n) => n.kind === 'subgraph')!;
    expect(added.kind === 'subgraph' && added.workflow).toBe('child');
    expect(added.label).toBe('child');
  });

  it('refuses a subgraph for a workflow that does not exist', () => {
    const p = project();
    const r = mutate.applyDrop(p, wf('main'), 'sg_ghost', 'ghost', { on: 'canvas' }, { x: 0, y: 0 });
    expect(r.project).toBe(p);
    expect(r.note).toContain('does not exist');
  });
});

describe('dropping on the team plane', () => {
  it('adds a member bound to its workflow', () => {
    const r = mutate.applyDrop(project(), TEAM, 'wf_child', 'child', { on: 'canvas' }, { x: 300, y: 100 });
    const added = r.project.team.members.find((m) => m.workflow === 'child')!;
    expect(added.label).toBe('child');
    expect(r.note).toContain('draw an edge');
  });

  it('adds one coordinator and refuses a second', () => {
    let p = project();
    const first = mutate.applyDrop(p, TEAM, 'coordinator', 'Coordinator', { on: 'canvas' }, { x: 0, y: 0 });
    p = first.project;
    expect(p.team.coordinator).not.toBeNull();
    const second = mutate.applyDrop(p, TEAM, 'coordinator', 'Coordinator', { on: 'canvas' }, { x: 0, y: 0 });
    expect(second.project).toBe(p);
    expect(second.note).toContain('already has a coordinator');
  });

  it('a workflow dropped on a swarm joins it', () => {
    let p = project();
    p = mutate.applyDrop(p, TEAM, 'swarm', 'Swarm', { on: 'canvas' }, { x: 0, y: 0 }).project;
    const sid = p.team.swarms[0]!.id;
    const r = mutate.applyDrop(p, TEAM, 'wf_main', 'main', { on: 'swarm', node: sid }, { x: 0, y: 0 });
    expect(r.project.team.swarms[0]!.members).toEqual(['m0']);
  });

  it('refuses a workflow-plane node on the team plane', () => {
    const p = project();
    const r = mutate.applyDrop(p, TEAM, 'http', 'HTTP', { on: 'canvas' }, { x: 0, y: 0 });
    expect(r.project).toBe(p);
    expect(r.note).toContain('does not belong');
  });
});

describe('edges', () => {
  it('connects two nodes and refuses a duplicate', () => {
    const p = project();
    const r = mutate.connect(p, wf('main'), 'start', 'end');
    expect(r.project.workflows.main!.edges).toHaveLength(3);
    const again = mutate.connect(r.project, wf('main'), 'start', 'end');
    expect(again.project).toBe(r.project);
    expect(again.note).toContain('already connected');
  });

  it('a team edge records the mode it was drawn with', () => {
    const p = project();
    p.team.members.push({ id: 'm1', label: 'Two', workflow: 'child', position: [0, 0] });
    const r = mutate.connect(p, TEAM, 'm0', 'm1', 'handoff');
    expect(r.project.team.edges[0]).toEqual({ from: 'm0', to: 'm1', mode: 'handoff' });
    expect(r.note).toContain('hands off to');
  });

  it('reconnect moves the dragged end and keeps the pinned one', () => {
    const r = mutate.reconnect(project(), wf('main'), 1, 'to', 'start');
    expect(r.project.workflows.main!.edges[1]).toEqual({ from: 'a', to: 'start', channel: 'out' });
  });

  it('reconnect refuses a self-loop', () => {
    const p = project();
    const r = mutate.reconnect(p, wf('main'), 1, 'to', 'a');
    expect(r.project).toBe(p);
    expect(r.note).toContain('cannot connect to itself');
  });

  it('deletes an edge by index', () => {
    const r = mutate.deleteEdge(project(), wf('main'), 0);
    expect(r.project.workflows.main!.edges).toEqual([{ from: 'a', to: 'end', channel: 'out' }]);
  });

  it('deleting an edge that is gone changes nothing', () => {
    const p = project();
    const r = mutate.deleteEdge(p, wf('main'), 9);
    expect(r.project).toBe(p);
  });
});

describe('layout', () => {
  it('writes the computed positions back', () => {
    const p = project();
    const laid = p.workflows.main!.nodes.map((n) => ({ ...n, position: [n.position[0] + 100, 300] as [number, number] }));
    const next = mutate.applyLayout(p, wf('main'), laid);
    expect(next.workflows.main!.nodes.every((n) => n.position[1] === 300)).toBe(true);
  });
});

describe('node lifecycle commands', () => {
  it('duplicates a node with durable identity and no invented connections', () => {
    const result = mutate.duplicateBox(project(), wf('main'), 'a');
    const copy = result.project.workflows.main!.nodes.find((node) => node.id === result.select)!;
    expect(copy.id).toMatch(/^[0-9a-f-]{36}$/);
    expect(copy.label).toBe('Intake copy');
    expect(result.project.workflows.main!.edges).toHaveLength(2);
  });

  it('deletes a node and all of its connections', () => {
    const result = mutate.deleteBox(project(), wf('main'), 'a');
    expect(result.project.workflows.main!.nodes.some((node) => node.id === 'a')).toBe(false);
    expect(result.project.workflows.main!.edges).toEqual([]);
  });

  it('protects structural terminals', () => {
    const original = project();
    expect(mutate.deleteBox(original, wf('main'), 'start').project).toBe(original);
    expect(mutate.duplicateBox(original, wf('main'), 'end').project).toBe(original);
  });
});

describe('workflow steps', () => {
  it('drops a router that routes on what the step wired into it says', () => {
    let p = project();
    const dropped = mutate.applyDrop(p, wf('main'), 'router', 'Route', { on: 'canvas' }, { x: 400, y: 200 });
    p = dropped.project;
    const router = p.workflows.main!.nodes.find((n) => n.id === dropped.select)!;
    expect(router).toEqual(expect.objectContaining({ kind: 'action', action: 'router', router: { kind: 'state_field', field: '' } }));
    const connected = mutate.connect(p, wf('main'), 'a', router.id);
    expect(connected.note).toContain('routes on what Intake says');
    expect(connected.project.workflows.main!.nodes.find((n) => n.id === router.id)!.router)
      .toEqual({ kind: 'state_field', field: 'intake' });
    // Its connections are routes, named after where they go.
    const routed = mutate.connect(connected.project, wf('main'), router.id, 'a');
    expect(routed.project.workflows.main!.edges.at(-1)).toEqual({ from: router.id, to: 'a', channel: 'intake' });
  });

  it('drops the loop action as a loop step, apart from the Loop agent', () => {
    const dropped = mutate.applyDrop(project(), wf('main'), 'action_loop', 'Loop', { on: 'canvas' }, { x: 400, y: 200 });
    const node = dropped.project.workflows.main!.nodes.find((n) => n.id === dropped.select)!;
    expect(node).toEqual(expect.objectContaining({ kind: 'action', action: 'loop' }));
  });

  it('makes a copy of a step a new step', () => {
    const p = project();
    p.workflows.main!.nodes[1]!.step = { workflow: 'w', workflowName: 'W', workflowDescription: '', node: 's', key: 'intake', name: 'Intake' };
    const copied = mutate.duplicateBox(p, wf('main'), 'a');
    const copy = copied.project.workflows.main!.nodes.find((n) => n.id === copied.select)!;
    expect(copy.step).toBeUndefined();
  });
});
