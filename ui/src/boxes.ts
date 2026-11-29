/** Turning a plane's contents into boxes the canvas can lay out.
 *
 *  The two planes hold different things — members, coordinators and swarms on
 *  one; agents, actions, subgraphs and remotes on the other — but the canvas
 *  only needs a position, a kind and a label, so this is where the difference
 *  is resolved rather than inside the renderer.
 */

import { GUARD_DIRECTION } from './palette';
import { GENUI_FORMS } from './toolServerModel';
import type { Box } from './Plane';
import type { Scope } from './scope';
import type { AgentKind, Project, ToolServer } from './types';
import type { AuthoringWorkflowRouter } from './generated/AuthoringWorkflowRouter';

export interface PlaneContents {
  boxes: Box[];
  terminals: Box[];
  edges: { from: string; to: string; label?: string }[];
}

export function planeContents(scope: Scope, p: Project): PlaneContents {
  if (scope.plane === 'team') {
    const boxes: Box[] = [];
    if (p.team.coordinator) {
      const c = p.team.coordinator;
      boxes.push({ id: c.id, label: c.label, kind: 'coordinator', meta: c.model, position: c.position });
    }
    for (const m of p.team.members) {
      const w = p.workflows[m.workflow];
      const count = w ? w.nodes.filter((n) => n.kind !== 'start' && n.kind !== 'end').length : 0;
      boxes.push({
        id: m.id, label: m.label, kind: 'member',
        meta: `${w?.label ?? m.workflow} · ${count} nodes`,
        position: m.position, child: m.workflow,
      });
    }
    for (const s of p.team.swarms) {
      boxes.push({
        id: s.id, label: s.label, kind: 'swarm',
        meta: `${s.members.length} in parallel · ${s.shared_state ? 'shared state' : 'isolated'}`,
        position: s.position,
      });
    }
    return {
      boxes,
      terminals: [],
      // Every team edge is a run-time choice, so the mode is the label.
      edges: p.team.edges.map((e) => ({ from: e.from, to: e.to, label: e.mode })),
    };
  }

  const w = p.workflows[scope.workflow];
  if (!w) return { boxes: [], terminals: [], edges: [] };
  const boxes: Box[] = [];
  const terminals: Box[] = [];
  for (const n of w.nodes) {
    const common = { id: n.id, label: n.label, position: n.position };
    switch (n.kind) {
      case 'start':
      case 'end':
        terminals.push({ ...common, kind: n.kind, meta: '' });
        break;
      case 'agent':
        boxes.push({
          ...common,
          kind: n.agentKind ?? 'llm',
          meta: n.model || agentKindLabel(n.agentKind ?? 'llm'),
          // Guards read on the node because "is this input redacted?" is a
          // question about the graph, answered here rather than by selecting
          // the node and reading a panel.
          guards: n.tools
            .filter((t) => t.key.startsWith('guard_'))
            .map((t) => `${t.name} ${GUARD_DIRECTION[t.key] ?? '·'}`),
          // What an agent can do is as much a fact about the graph as its
          // model, so its tool servers are named on the node.
          tools: (n.toolServers ?? [])
            .map((id) => p.toolServers?.find((server) => server.id === id))
            .filter((server): server is ToolServer => server !== undefined && server.builtin === undefined)
            .map((server) => server.name),
          // Drawing forms and cards changes what a conversation with the
          // agent looks like, so it is on the node too.
          draws: (n.toolServers ?? []).some((id) =>
            p.toolServers?.some((server) => server.id === id && server.builtin === GENUI_FORMS)),
        });
        break;
      case 'subgraph':
        boxes.push({
          ...common, kind: 'subgraph',
          meta: p.workflows[n.workflow]?.label ?? n.workflow,
          child: n.workflow,
          // A subgraph's channel mapping is the whole contract with its parent,
          // so it belongs on the face of the node.
          ports: n.ports,
        });
        break;
      case 'remote':
        boxes.push({ ...common, kind: 'remote', meta: `${n.agent} · ${n.environment}` });
        break;
      case 'action':
        boxes.push({
          ...common,
          kind: n.action,
          // A router reads on its face what it routes on; another step, its
          // address or its kind.
          meta: n.router ? routerMeta(n.router) : n.config?.['url'] ?? n.action,
        });
        break;
      case 'trigger':
        boxes.push({ ...common, kind: 'trigger', meta: n.mode });
        break;
      case 'team':
        boxes.push({ ...common, kind: 'team', meta: `supervisor · ${n.mode}` });
        break;
    }
  }
  return {
    boxes,
    terminals,
    edges: w.edges.map((e) => (e.channel ? { from: e.from, to: e.to, label: e.channel } : { from: e.from, to: e.to })),
  };
}

/** What a router chooses on, in a few words. */
export function routerMeta(router: AuthoringWorkflowRouter): string {
  switch (router.kind) {
    case 'state_field': return router.field ? `on what ${router.field} says` : 'choose what to read';
    case 'boolean_field': return router.field ? `on ${router.field}: true or false` : 'choose a field';
    case 'maximum_iterations': return `up to ${router.maximum} rounds`;
    case 'error_presence': return 'on whether a step failed';
  }
}

/** The short word printed in a node's corner. The stored kind is a key
 *  (`llm_conditional`); on a node it has to leave room for the name. */
export function kindBadge(kind: string): string {
  const short: Record<string, string> = {
    llm: 'llm', code_act: 'code', sequential: 'sequence', parallel: 'parallel', loop: 'loop',
    conditional: 'branch', llm_conditional: 'router',
  };
  return short[kind] ?? kind.replace(/_/g, ' ');
}

function agentKindLabel(kind: AgentKind): string {
  return {
    llm: 'model agent', code_act: 'sandboxed Python', sequential: 'ordered members',
    parallel: 'concurrent members', loop: 'bounded members', conditional: 'expression branch',
    llm_conditional: 'model-classified routes',
  }[kind];
}
