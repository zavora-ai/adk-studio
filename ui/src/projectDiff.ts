/** What changed between two versions of a project, in canvas terms.
 *
 *  Used when the project file changes underneath the canvas: the person sees
 *  which steps an agent (or an editor, or `git checkout`) added, changed or
 *  removed, and can keep or revert the change. Positions are ignored: moving a
 *  node is layout, not a change to what the project does.
 */

import type { NodeSchema, Project } from './types';

export interface ProjectDiff {
  /** Node ids present now and not before. */
  added: string[];
  /** Node ids present in both whose content differs. */
  changed: string[];
  /** Labels of nodes that are gone, since the ids no longer resolve. */
  removed: string[];
  edgesAdded: number;
  edgesRemoved: number;
  /** The project's own name or description changed. */
  metadata: boolean;
}

const STRUCTURAL = new Set(['start', 'end']);

function nodes(project: Project): Map<string, NodeSchema> {
  const out = new Map<string, NodeSchema>();
  for (const workflow of Object.values(project.workflows)) {
    for (const node of workflow.nodes) {
      if (!STRUCTURAL.has(node.kind)) out.set(node.id, node);
    }
  }
  return out;
}

function edges(project: Project): Set<string> {
  const out = new Set<string>();
  for (const [key, workflow] of Object.entries(project.workflows)) {
    for (const edge of workflow.edges) out.add(`${key}:${edge.from}->${edge.to}:${edge.channel}`);
  }
  return out;
}

/** A node's content with its position removed, for comparison. An agent's
 *  content includes the tool servers it has, as they are defined: a server
 *  whose command changed has changed what every agent holding it can do. */
function content(node: NodeSchema, project: Project): string {
  const { position: _position, ...rest } = node;
  const servers = node.kind === 'agent'
    ? (node.toolServers ?? []).map((id) => project.toolServers?.find((server) => server.id === id) ?? id)
    : [];
  return JSON.stringify([rest, servers]);
}

/** Tool servers no agent holds: a change to one alters no node. */
function spareServers(project: Project): string {
  const held = new Set([...nodes(project).values()]
    .flatMap((node) => (node.kind === 'agent' ? node.toolServers ?? [] : [])));
  return JSON.stringify((project.toolServers ?? []).filter((server) => !held.has(server.id)));
}

export function diffProjects(before: Project, after: Project): ProjectDiff {
  const was = nodes(before);
  const now = nodes(after);
  const added: string[] = [];
  const changed: string[] = [];
  for (const [id, node] of now) {
    const previous = was.get(id);
    if (!previous) added.push(id);
    else if (content(previous, before) !== content(node, after)) changed.push(id);
  }
  const removed = [...was].filter(([id]) => !now.has(id)).map(([, node]) => node.label);
  const edgesWas = edges(before);
  const edgesNow = edges(after);
  return {
    added,
    changed,
    removed,
    edgesAdded: [...edgesNow].filter((edge) => !edgesWas.has(edge)).length,
    edgesRemoved: [...edgesWas].filter((edge) => !edgesNow.has(edge)).length,
    metadata: before.name !== after.name || before.description !== after.description ||
      spareServers(before) !== spareServers(after),
  };
}

export function isEmpty(diff: ProjectDiff): boolean {
  return (
    diff.added.length === 0 && diff.changed.length === 0 && diff.removed.length === 0 &&
    diff.edgesAdded === 0 && diff.edgesRemoved === 0 && !diff.metadata
  );
}

const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** One line a person can read at a glance: "2 steps added (Refunds, Approve), 1 changed". */
export function summarize(diff: ProjectDiff, after: Project): string {
  const label = (id: string) => nodes(after).get(id)?.label ?? id;
  const parts: string[] = [];
  if (diff.added.length) {
    const names = diff.added.slice(0, 3).map(label).join(', ');
    const more = diff.added.length > 3 ? ', …' : '';
    parts.push(`${count(diff.added.length, 'step', 'steps')} added (${names}${more})`);
  }
  if (diff.changed.length) parts.push(`${diff.changed.length} changed`);
  if (diff.removed.length) {
    parts.push(`${diff.removed.length} removed (${diff.removed.slice(0, 3).join(', ')}${diff.removed.length > 3 ? ', …' : ''})`);
  }
  const wiring = diff.edgesAdded + diff.edgesRemoved;
  if (wiring && !diff.added.length && !diff.removed.length) {
    parts.push(count(wiring, 'connection changed', 'connections changed'));
  }
  if (diff.metadata) parts.push('project details changed');
  return parts.length ? parts.join(', ') : 'layout only';
}
