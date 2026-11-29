/** Canvas geometry and hit-testing.
 *
 *  Pure functions, kept out of the components so the rules that matter — what a
 *  thing may be dropped on, which edge the pointer is over — are testable
 *  without a DOM.
 */

import type { NodeSchema, Project } from './types';
import type { Scope } from './scope';
import { composable } from './scope';

export interface Viewport { x: number; y: number; k: number }
export const IDENTITY: Viewport = { x: 40, y: 30, k: 1 };

export const NODE_W = 176;
export const NODE_H = 44;

/** Screen point → canvas coordinates, given the element's own rect. */
export function toCanvas(
  clientX: number, clientY: number,
  rect: { left: number; top: number }, v: Viewport,
): { x: number; y: number } {
  return { x: (clientX - rect.left - v.x) / v.k, y: (clientY - rect.top - v.y) / v.k };
}

/** Whether a screen point is over the canvas at all.
 *
 *  Without this, a release over the palette or the inspector still resolved to
 *  `{ on: 'canvas' }` — and since the palette is ~272px wide, the point mapped
 *  to a negative canvas x, so the node landed off-screen to the left where
 *  nothing showed it had been created. */
export function withinCanvas(
  clientX: number, clientY: number,
  rect: { left: number; top: number; width: number; height: number },
): boolean {
  return (
    clientX >= rect.left && clientX <= rect.left + rect.width &&
    clientY >= rect.top && clientY <= rect.top + rect.height
  );
}

/** The 16px grid the canvas snaps to. */
export const snap = (n: number) => Math.round(n / 16) * 16;

/** Where an edge leaves and arrives.
 *
 *  Sizes are measured rather than assumed: a terminal pill and an agent with an
 *  "Open subgraph" button are nothing like the same shape, and using one figure
 *  for both attaches wires beside their nodes. */
export function anchors(
  from: NodeSchema | undefined,
  to: NodeSchema | undefined,
  size: (id: string) => { w: number; h: number },
) {
  if (!from || !to) return null;
  const a = size(from.id);
  const b = size(to.id);
  return {
    x1: from.position[0] + a.w, y1: from.position[1] + a.h / 2,
    x2: to.position[0], y2: to.position[1] + b.h / 2,
  };
}

/** A cubic that leaves horizontally, matching how the prototype drew them. */
export function wirePath(x1: number, y1: number, x2: number, y2: number): string {
  const mx = (x1 + x2) / 2;
  return `M ${x1} ${y1} C ${mx} ${y1}, ${mx} ${y2}, ${x2} ${y2}`;
}

/** Distance from a point to a cubic, sampled. Cheap and good enough for a
 *  26px hit radius, and it needs no DOM path API. */
export function distanceToWire(
  px: number, py: number,
  x1: number, y1: number, x2: number, y2: number,
  samples = 24,
): number {
  const mx = (x1 + x2) / 2;
  let best = Infinity;
  for (let i = 0; i <= samples; i++) {
    const t = i / samples;
    const u = 1 - t;
    // Cubic with control points (mx,y1) and (mx,y2).
    const x = u * u * u * x1 + 3 * u * u * t * mx + 3 * u * t * t * mx + t * t * t * x2;
    const y = u * u * u * y1 + 3 * u * u * t * y1 + 3 * u * t * t * y2 + t * t * t * y2;
    const d = Math.hypot(x - px, y - py);
    if (d < best) best = d;
  }
  return best;
}

/** Which edge the pointer is over, if any. The radius grows as you zoom out so
 *  a wire stays grabbable. */
export function edgeUnder(
  point: { x: number; y: number },
  edges: { from: string; to: string }[],
  nodeById: (id: string) => NodeSchema | undefined,
  k: number,
  size: (id: string) => { w: number; h: number },
): number | null {
  let bestIndex = -1;
  let bestDistance = Infinity;
  edges.forEach((e, i) => {
    const a = anchors(nodeById(e.from), nodeById(e.to), size);
    if (!a) return;
    const d = distanceToWire(point.x, point.y, a.x1, a.y1, a.x2, a.y2);
    if (d < bestDistance) {
      bestDistance = d;
      bestIndex = i;
    }
  });
  const limit = 26 / Math.max(k, 0.4);
  return bestIndex >= 0 && bestDistance < limit ? bestIndex : null;
}

/** What a palette item may be dropped on. */
export type DropKind =
  | { on: 'canvas' }
  | { on: 'agent'; node: string }
  | { on: 'edge'; index: number }
  | { on: 'swarm'; node: string }
  | { on: 'nothing'; why: string };

const ATTACHES = (key: string) =>
  key.startsWith('guard_') || key.startsWith('t_') || key.startsWith('mem_') || key.startsWith('art_');

/** A swarm contains agents rather than sitting beside them, so a workflow
 *  dropped on one joins it. */
const JOINS = (key: string) => key.startsWith('wf_');

/** Resolve a drop. The reasons are phrased for the ghost label, because a
 *  refusal that does not say why is just a dead cursor. */
export function resolveDrop(
  key: string,
  over: { node?: NodeSchema | undefined; kind?: string | undefined; edge?: number | undefined },
  scope: Scope,
  project: Project,
): DropKind {
  if (ATTACHES(key)) {
    if (!over.node) return { on: 'nothing', why: 'drop on an agent' };
    if (over.kind === 'remote') return { on: 'nothing', why: 'the callee owns its tools' };
    if (over.kind === 'subgraph') return { on: 'nothing', why: 'attach inside the subgraph' };
    // The renderer calls an agent box `llm`; the schema calls the node `agent`.
    // Accepting both keeps this rule from being coupled to either spelling.
    if (over.kind !== 'llm' && over.kind !== 'agent') {
      return { on: 'nothing', why: 'drop on an agent' };
    }
    return { on: 'agent', node: over.node.id };
  }
  if (JOINS(key) && over.kind === 'swarm' && over.node) {
    return { on: 'swarm', node: over.node.id };
  }
  if (key.startsWith('sg_')) {
    const target = key.slice(3);
    if (!composable(scope, project).includes(target)) {
      return { on: 'nothing', why: 'that would compose itself or a parent' };
    }
  }
  if (over.edge !== undefined) return { on: 'edge', index: over.edge };
  if (over.node) return { on: 'nothing', why: 'drop on empty canvas' };
  return { on: 'canvas' };
}

/** Bounds of everything placed, for fit-to-view. */
export function bounds(
  nodes: NodeSchema[],
  size: (id: string) => { w: number; h: number } = () => ({ w: NODE_W, h: NODE_H }),
) {
  if (nodes.length === 0) return { x: 0, y: 0, w: NODE_W, h: NODE_H };
  const xs = nodes.map((n) => n.position[0]);
  const ys = nodes.map((n) => n.position[1]);
  const x = Math.min(...xs);
  const y = Math.min(...ys);
  const right = Math.max(...nodes.map((n) => n.position[0] + size(n.id).w));
  const bottom = Math.max(...nodes.map((n) => n.position[1] + size(n.id).h));
  return { x, y, w: right - x, h: bottom - y };
}

/** A viewport that fits the given nodes inside a box. */
export function fitTo(
  nodes: NodeSchema[], width: number, height: number,
  size: (id: string) => { w: number; h: number } = () => ({ w: NODE_W, h: NODE_H }),
  pad = 70,
): Viewport {
  const b = bounds(nodes, size);
  const k = Math.min(1.2, Math.max(0.3, Math.min((width - pad * 2) / b.w, (height - pad * 2) / b.h)));
  return { k, x: pad - b.x * k, y: pad - b.y * k };
}

/** The margin a fit leaves around the graph: 70px on a roomy canvas, less on
 *  a short or narrow one (an editor tab with the dock and a banner open), where
 *  a fixed margin would leave the graph too small to read. */
export function fitPadding(width: number, height: number): number {
  return Math.round(Math.min(70, Math.max(18, Math.min(width, height) * 0.1)));
}

/** Left-to-right layout by depth, with START pinned left and END right — the
 *  arrangement the prototype settled on after the ends kept drifting inward. */
export function arrange(nodes: NodeSchema[], edges: { from: string; to: string }[]): NodeSchema[] {
  const depth = new Map<string, number>();
  const incoming = new Map<string, number>();
  for (const n of nodes) incoming.set(n.id, 0);
  for (const e of edges) if (incoming.has(e.to)) incoming.set(e.to, (incoming.get(e.to) ?? 0) + 1);

  let frontier = nodes.filter((n) => (incoming.get(n.id) ?? 0) === 0).map((n) => n.id);
  for (const id of frontier) depth.set(id, 0);
  const guard = nodes.length + 1;
  for (let pass = 0; frontier.length && pass < guard; pass++) {
    const next: string[] = [];
    for (const id of frontier) {
      for (const e of edges.filter((x) => x.from === id)) {
        const d = (depth.get(id) ?? 0) + 1;
        if ((depth.get(e.to) ?? -1) < d) {
          depth.set(e.to, d);
          next.push(e.to);
        }
      }
    }
    frontier = next;
  }

  const maxDepth = Math.max(0, ...[...depth.values()]);
  const byDepth = new Map<number, string[]>();
  for (const n of nodes) {
    // END is always outermost right, START outermost left — otherwise a short
    // branch pulls the terminal inward and the graph reads backwards.
    const d = n.kind === 'end' ? maxDepth + 1 : n.kind === 'start' ? 0 : depth.get(n.id) ?? 0;
    if (!byDepth.has(d)) byDepth.set(d, []);
    byDepth.get(d)!.push(n.id);
  }

  const COL = 250;
  const ROW = 120;
  return nodes.map((n) => {
    const d = n.kind === 'end' ? maxDepth + 1 : n.kind === 'start' ? 0 : depth.get(n.id) ?? 0;
    const column = byDepth.get(d)!;
    const row = column.indexOf(n.id);
    const offset = ((column.length - 1) * ROW) / 2;
    return { ...n, position: [40 + d * COL, snap(220 - offset + row * ROW)] as [number, number] };
  });
}
