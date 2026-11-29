import { describe, expect, it } from 'vitest';
import { anchors, arrange, bounds, edgeUnder, fitPadding, fitTo, resolveDrop, snap, toCanvas, withinCanvas } from './canvas';
import { colorFor, iconFor } from './icons';
import { wf, TEAM } from './scope';
import type { NodeSchema, Project } from './types';

const node = (id: string, kind: NodeSchema['kind'] = 'agent', pos: [number, number] = [0, 0]): NodeSchema => {
  const base = { id, label: id, ports: [], position: pos, config: {} } as unknown as NodeSchema;
  if (kind === 'agent') return { ...base, kind: 'agent', model: 'm', instruction: 'i', tools: [] } as NodeSchema;
  if (kind === 'action') return { ...base, kind: 'action', action: 'http' } as NodeSchema;
  if (kind === 'subgraph') return { ...base, kind: 'subgraph', workflow: 'child' } as NodeSchema;
  if (kind === 'remote') return { ...base, kind: 'remote', agent: 'a', environment: 'prod' } as NodeSchema;
  if (kind === 'trigger') return { ...base, kind: 'trigger', mode: 'manual' } as NodeSchema;
  return { ...base, kind } as NodeSchema;
};

function project(): Project {
  const empty = (label: string) => ({ label, description: '', channels: [], edges: [], nodes: [] });
  const p: Project = {
    id: 'x', version: '3.0', name: 'p', description: '', runtime: 'graph', provider: 'gemini',
    team: { label: 't', coordinator: null, members: [{ id: 'm0', label: 'M', workflow: 'main', position: [0, 0] }],
      edges: [], swarms: [], execution: 'sequential', max_depth: 2, shared_guardrails: false },
    workflows: { main: empty('main'), child: empty('child') },
    services: { artifact: 'none', rag: null, memory: 'none', telemetry: null },
    cases: [],
  };
  p.workflows.main!.nodes.push(node('sg', 'subgraph'));
  return p;
}

describe('coordinates', () => {
  it('maps a screen point through the viewport', () => {
    const pt = toCanvas(300, 200, { left: 100, top: 50 }, { x: 40, y: 30, k: 2 });
    expect(pt).toEqual({ x: (300 - 100 - 40) / 2, y: (200 - 50 - 30) / 2 });
  });
  it('snaps to the 16px grid', () => {
    expect(snap(23)).toBe(16);
    expect(snap(25)).toBe(32);
    expect(snap(-9)).toBe(-16);
  });
});

describe('edge hit-testing', () => {
  const nodes = [node('a', 'agent', [0, 0]), node('b', 'agent', [400, 0])];
  const byId = (id: string) => nodes.find((n) => n.id === id);
  const edges = [{ from: 'a', to: 'b' }];
  // Fixed sizes here; the point of these cases is the hit radius, not layout.
  const size = () => ({ w: 176, h: 44 });

  it('finds the edge under the pointer', () => {
    // Midway along the wire, which runs from a's right to b's left at y=22.
    expect(edgeUnder({ x: 290, y: 22 }, edges, byId, 1, size)).toBe(0);
  });
  it('ignores a pointer far from any wire', () => {
    expect(edgeUnder({ x: 290, y: 400 }, edges, byId, 1, size)).toBeNull();
  });
  it('widens the radius as you zoom out, so a wire stays grabbable', () => {
    const far = { x: 290, y: 60 };
    expect(edgeUnder(far, edges, byId, 1, size)).toBeNull();
    expect(edgeUnder(far, edges, byId, 0.4, size)).toBe(0);
  });
});

describe('drop rules', () => {
  const p = project();
  const agent = node('a1', 'agent');
  const remote = node('r', 'remote');
  const sub = node('sg', 'subgraph');

  it('an attachment lands on an agent, by either spelling', () => {
    // The renderer says `llm`, the schema says `agent`.
    for (const kind of ['agent', 'llm']) {
      expect(resolveDrop('guard_pii', { node: agent, kind }, wf('main'), p))
        .toEqual({ on: 'agent', node: 'a1' });
    }
  });
  it('an attachment is refused on a remote agent, with the reason', () => {
    // The callee owns its tools, vault and permissions.
    expect(resolveDrop('art_load', { node: remote, kind: 'remote' }, wf('main'), p))
      .toEqual({ on: 'nothing', why: 'the callee owns its tools' });
  });
  it('an attachment is refused on a subgraph, pointing inside it', () => {
    expect(resolveDrop('t_gsearch', { node: sub, kind: 'subgraph' }, wf('main'), p))
      .toEqual({ on: 'nothing', why: 'attach inside the subgraph' });
  });
  it('an attachment dropped on empty canvas says where it belongs', () => {
    expect(resolveDrop('mem_rag', {}, wf('main'), p))
      .toEqual({ on: 'nothing', why: 'drop on an agent' });
  });
  it('a node lands on empty canvas and is refused on another node', () => {
    expect(resolveDrop('http', {}, wf('main'), p)).toEqual({ on: 'canvas' });
    expect(resolveDrop('http', { node: agent, kind: 'agent' }, wf('main'), p))
      .toEqual({ on: 'nothing', why: 'drop on empty canvas' });
  });
  it('a node dropped on a wire inserts between its ends', () => {
    expect(resolveDrop('http', { edge: 2 }, wf('main'), p)).toEqual({ on: 'edge', index: 2 });
  });
  it('a workflow joins a swarm rather than sitting beside it', () => {
    const swarm = node('sw', 'agent');
    expect(resolveDrop('wf_child', { node: swarm, kind: 'swarm' }, TEAM, p))
      .toEqual({ on: 'swarm', node: 'sw' });
  });
  it('refuses a composition that would contain itself', () => {
    // main already composes child, so inside child, main is an ancestor.
    expect(resolveDrop('sg_main', {}, wf('child'), p))
      .toEqual({ on: 'nothing', why: 'that would compose itself or a parent' });
    expect(resolveDrop('sg_child', {}, wf('main'), p)).toEqual({ on: 'canvas' });
  });
});

describe('layout', () => {
  it('puts START outermost left and END outermost right', () => {
    // Regression from the prototype: a short branch used to pull END inward, so
    // the graph read as though it finished in the middle.
    const nodes = [node('start', 'start'), node('a'), node('b'), node('end', 'end')];
    const edges = [{ from: 'start', to: 'a' }, { from: 'a', to: 'b' }, { from: 'b', to: 'end' },
                   { from: 'start', to: 'end' }];
    const laid = arrange(nodes, edges);
    const x = (id: string) => laid.find((n) => n.id === id)!.position[0];
    expect(x('start')).toBeLessThan(x('a'));
    expect(x('end')).toBeGreaterThan(x('b'));
  });

  it('stacks independent nodes in the same column', () => {
    const nodes = [node('start', 'start'), node('a'), node('b')];
    const edges = [{ from: 'start', to: 'a' }, { from: 'start', to: 'b' }];
    const laid = arrange(nodes, edges);
    const a = laid.find((n) => n.id === 'a')!;
    const b = laid.find((n) => n.id === 'b')!;
    expect(a.position[0]).toBe(b.position[0]);
    expect(a.position[1]).not.toBe(b.position[1]);
  });

  it('terminates on a cycle instead of looping', () => {
    const nodes = [node('a'), node('b')];
    expect(() => arrange(nodes, [{ from: 'a', to: 'b' }, { from: 'b', to: 'a' }])).not.toThrow();
  });
});

describe('viewport', () => {
  it('fits the placed nodes with padding', () => {
    const nodes = [node('a', 'agent', [0, 0]), node('b', 'agent', [800, 400])];
    const v = fitTo(nodes, 600, 400);
    expect(v.k).toBeLessThan(1);
    expect(v.k).toBeGreaterThan(0.29);
  });
  it('handles an empty canvas', () => {
    expect(bounds([]).w).toBeGreaterThan(0);
    expect(() => fitTo([], 600, 400)).not.toThrow();
  });
});

describe('the node vocabulary is Studio\'s own', () => {
  it('keeps the action colours and gives every kind an icon', () => {
    expect(colorFor('http')).toBe('#3B82F6');
    expect(colorFor('database')).toBe('#14B8A6');
    expect(iconFor('switch')).toBe('switch');
    expect(iconFor('llm')).toBe('agent');
    expect(iconFor('guard_pii')).toBe('guardrail');
    expect(iconFor('something_new')).toBe('agent');
  });
  it('gives agent kinds a theme token so they follow light and dark', () => {
    expect(colorFor('llm')).toBe('var(--node-agent)');
    expect(colorFor('subgraph')).toBe('var(--node-subgraph)');
  });
  it('gives each attachment family one colour', () => {
    expect(colorFor('guard_pii')).toBe(colorFor('guard_schema'));
    expect(colorFor('art_load')).toBe(colorFor('art_save'));
    expect(colorFor('guard_pii')).not.toBe(colorFor('art_load'));
  });
});

describe('the pointer must be over the canvas', () => {
  // The left panel is ~272px wide, so a point over the palette maps to a
  // negative canvas x. Without this check a release there placed a node
  // off-screen, where nothing showed it had been created.
  const rect = { left: 272, top: 46, width: 700, height: 600 };

  it('accepts a point inside', () => {
    expect(withinCanvas(400, 300, rect)).toBe(true);
    expect(withinCanvas(272, 46, rect)).toBe(true);
    expect(withinCanvas(972, 646, rect)).toBe(true);
  });

  it('rejects a point over the palette or the inspector', () => {
    expect(withinCanvas(100, 300, rect)).toBe(false);   // palette
    expect(withinCanvas(1100, 300, rect)).toBe(false);  // inspector
    expect(withinCanvas(400, 20, rect)).toBe(false);    // topbar
  });

  it('a point over the palette would otherwise map to a negative coordinate', () => {
    const p = toCanvas(100, 300, rect, { x: 40, y: 30, k: 1 });
    expect(p.x).toBeLessThan(0);
  });
});

describe('anchoring uses measured sizes, not a fixed footprint', () => {
  const start = node('start', 'start', [40, 218]);
  const agent = node('a', 'agent', [410, 210]);
  const byId = (id: string) => [start, agent].find((n) => n.id === id);

  // A terminal is a small pill; an agent card is much larger. Using one figure
  // for both is what made Arrange look disconnected and dropping an edge onto a
  // terminal miss.
  const measured = (id: string) => (id === 'start' ? { w: 64, h: 26 } : { w: 176, h: 44 });
  const fixed = () => ({ w: 176, h: 44 });

  it('leaves a terminal at its own right edge', () => {
    const a = anchors(byId('start'), byId('a'), measured)!;
    expect(a.x1).toBe(40 + 64);
    expect(a.y1).toBe(218 + 13);
  });

  it('a fixed footprint puts the same anchor 112px into empty space', () => {
    const wrong = anchors(byId('start'), byId('a'), fixed)!;
    const right = anchors(byId('start'), byId('a'), measured)!;
    expect(wrong.x1 - right.x1).toBe(112);
    expect(wrong.y1 - right.y1).toBe(9);
  });

  it('arrives at the left edge of the target, at its own mid-height', () => {
    const a = anchors(byId('start'), byId('a'), measured)!;
    expect(a.x2).toBe(410);
    expect(a.y2).toBe(210 + 22);
  });

  it('bounds and fit use measured sizes too', () => {
    const b = bounds([start, agent], measured);
    // Right edge is the agent's, not the terminal's over-wide assumption.
    expect(b.w).toBe(410 + 176 - 40);
    expect(() => fitTo([start, agent], 600, 400, measured)).not.toThrow();
  });
});

describe('fit padding', () => {
  it('keeps the full margin on a roomy canvas and shrinks it on a cramped one', () => {
    expect(fitPadding(1200, 800)).toBe(70);
    expect(fitPadding(790, 240)).toBe(24);
    expect(fitPadding(300, 100)).toBe(18);
  });
});
