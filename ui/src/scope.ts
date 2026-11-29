/** Navigation between planes.
 *
 *  One entry point with a history stack. The prototype proved the failure mode:
 *  five ad-hoc call sites each refreshed a different subset, and the palette was
 *  the thing everyone forgot — so it kept showing the previous plane's catalog.
 */

import type { Project } from './types';

/** `null` is the team plane; a string is a workflow key. */
export type Scope = { plane: 'team' } | { plane: 'workflow'; workflow: string };

export const TEAM: Scope = { plane: 'team' };
export const wf = (workflow: string): Scope => ({ plane: 'workflow', workflow });

export const sameScope = (a: Scope, b: Scope) =>
  a.plane === b.plane && (a.plane !== 'workflow' || a.workflow === (b as { workflow: string }).workflow);

export function scopeLabel(s: Scope, p: Project | null): string {
  if (s.plane === 'team') return p?.team.label ?? 'Team';
  return p?.workflows[s.workflow]?.label ?? s.workflow;
}

/** Team → workflow → composed workflow. Used by the breadcrumb. */
export function trail(s: Scope, p: Project | null): Scope[] {
  if (s.plane === 'team') return [TEAM];
  const out: Scope[] = [TEAM];
  const parents = ancestorsOf(s.workflow, p);
  for (const key of parents) out.push(wf(key));
  out.push(s);
  return out;
}

/** Workflows that compose the given one, outermost first. */
function ancestorsOf(key: string, p: Project | null): string[] {
  if (!p) return [];
  const parentOf = (child: string): string | undefined =>
    Object.entries(p.workflows).find(([, w]) =>
      w.nodes.some((n) => n.kind === 'subgraph' && n.workflow === child),
    )?.[0];
  const chain: string[] = [];
  let cur = parentOf(key);
  const seen = new Set<string>([key]);
  while (cur && !seen.has(cur)) {
    chain.unshift(cur);
    seen.add(cur);
    cur = parentOf(cur);
  }
  return chain;
}

/** Workflows the given scope may compose: never itself, never an ancestor.
 *  A graph that contains itself never finishes compiling. */
export function composable(s: Scope, p: Project | null): string[] {
  if (!p || s.plane !== 'workflow') return [];
  const banned = new Set([s.workflow, ...ancestorsOf(s.workflow, p)]);
  return Object.keys(p.workflows).filter((k) => !banned.has(k)).sort();
}

export class History {
  private stack: Scope[];
  private i = 0;
  constructor(initial: Scope) {
    this.stack = [initial];
  }
  get current(): Scope {
    return this.stack[this.i]!;
  }
  get canBack() {
    return this.i > 0;
  }
  get canForward() {
    return this.i < this.stack.length - 1;
  }
  /** Peek at where back/forward would land, so a button can name its target. */
  peek(delta: -1 | 1): Scope | null {
    const j = this.i + delta;
    return j >= 0 && j < this.stack.length ? this.stack[j]! : null;
  }
  go(s: Scope) {
    if (sameScope(s, this.current)) return;
    // A new destination truncates any forward branch, as a browser does.
    this.stack = this.stack.slice(0, this.i + 1);
    this.stack.push(s);
    this.i = this.stack.length - 1;
  }
  move(delta: -1 | 1): Scope {
    const j = this.i + delta;
    if (j >= 0 && j < this.stack.length) this.i = j;
    return this.current;
  }
}
