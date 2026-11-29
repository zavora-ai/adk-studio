/** Planned execution order.
 *
 *  v2 shipped a timeline scrubber over emitted events. Scrubbing needs a live
 *  run and `adk_graph::TimeTravelHandle` behind it; without one, a scrubber is
 *  theatre. What *is* knowable before a run is the order the graph determines,
 *  and the channel each step consumes and produces — so that is what this
 *  computes.
 */

import type { Project, WorkflowSchema } from './types';

export interface Step {
  node: string;
  label: string;
  kind: string;
  /** Channels arriving at this step. */
  consumes: string[];
  /** Channels leaving it. */
  produces: string[];
  /** Steps at the same depth run independently of each other. */
  depth: number;
  /** True when more than one step shares this depth. */
  parallel: boolean;
}

/** Topological order from START, with depth so a fan-out is visible.
 *  Returns null when the graph has a cycle, rather than looping. */
export function plannedOrder(wf: WorkflowSchema): Step[] | null {
  const incoming = new Map<string, number>();
  const out = new Map<string, string[]>();
  for (const n of wf.nodes) {
    incoming.set(n.id, 0);
    out.set(n.id, []);
  }
  for (const e of wf.edges) {
    if (!incoming.has(e.to) || !out.has(e.from)) continue;
    incoming.set(e.to, (incoming.get(e.to) ?? 0) + 1);
    out.get(e.from)!.push(e.to);
  }

  const depth = new Map<string, number>();
  let frontier = wf.nodes.filter((n) => (incoming.get(n.id) ?? 0) === 0).map((n) => n.id);
  for (const id of frontier) depth.set(id, 0);
  let seen = 0;
  const order: string[] = [];
  while (frontier.length > 0) {
    const next: string[] = [];
    for (const id of frontier) {
      order.push(id);
      seen++;
      for (const to of out.get(id) ?? []) {
        incoming.set(to, (incoming.get(to) ?? 1) - 1);
        if ((incoming.get(to) ?? 0) === 0) {
          depth.set(to, (depth.get(id) ?? 0) + 1);
          next.push(to);
        }
      }
    }
    frontier = next;
  }
  // Not every node reached: the graph has a cycle.
  if (seen !== wf.nodes.length) return null;

  const atDepth = new Map<number, number>();
  for (const id of order) {
    const d = depth.get(id) ?? 0;
    atDepth.set(d, (atDepth.get(d) ?? 0) + 1);
  }

  return order.map((id) => {
    const n = wf.nodes.find((x) => x.id === id)!;
    const d = depth.get(id) ?? 0;
    return {
      node: id,
      label: n.label,
      kind: n.kind,
      consumes: wf.edges.filter((e) => e.to === id && e.channel).map((e) => e.channel),
      produces: wf.edges.filter((e) => e.from === id && e.channel).map((e) => e.channel),
      depth: d,
      parallel: (atDepth.get(d) ?? 0) > 1,
    };
  });
}

/** Every reachable workflow's order, for the team view. */
export function projectOrder(p: Project): Record<string, Step[] | null> {
  const out: Record<string, Step[] | null> = {};
  for (const [key, wf] of Object.entries(p.workflows)) out[key] = plannedOrder(wf);
  return out;
}
