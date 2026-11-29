/** Project edits the canvas performs.
 *
 *  Kept as pure functions over the project so each rule is testable, and so the
 *  canvas never reaches into the schema directly. Every one returns a new
 *  project; the caller saves it, which is what re-runs the checks.
 */

import { snap } from './canvas';
import type { Scope } from './scope';
import type { NodeSchema, Project, Reach, ToolRef } from './types';

const id = () => crypto.randomUUID();

/** Move a node or a team box. */
export function moveBox(p: Project, scope: Scope, boxId: string, to: [number, number]): Project {
  const next = structuredClone(p);
  if (scope.plane === 'team') {
    const m = next.team.members.find((x) => x.id === boxId);
    if (m) { m.position = to; return next; }
    const s = next.team.swarms.find((x) => x.id === boxId);
    if (s) { s.position = to; return next; }
    if (next.team.coordinator?.id === boxId) next.team.coordinator.position = to;
    return next;
  }
  const n = next.workflows[scope.workflow]?.nodes.find((x) => x.id === boxId);
  if (n) n.position = to;
  return next;
}

/** A node built from a palette key. Unknown keys become an action of that name,
 *  which is what the fourteen types are. */
function nodeFor(
  key: string,
  name: string,
  at: [number, number],
  p: Project,
  /** The workflow being edited — a subgraph's ports map against *its* channels. */
  parentKey: string | null,
): NodeSchema | null {
  const base = { id: id(), label: name, ports: [], config: {}, position: at };
  if (key === 'llm') {
    return { ...base, kind: 'agent', agentKind: 'llm', model: 'gemini-2.5-flash', instruction: '', tools: [] };
  }
  if (key === 'trigger') return { ...base, kind: 'trigger', mode: 'manual' };
  // A router is a step that does nothing itself and chooses where to go
  // next, by default on the text a step before it wrote.
  // A supervisor team: drag from it to the agent that leads, then to each
  // member.
  if (key === 'team') return { ...base, kind: 'team', mode: 'delegate', description: '' };
  if (key === 'router') {
    return { ...base, kind: 'action', action: 'router', router: { kind: 'state_field', field: '' } };
  }
  // The palette names the loop action apart from the Loop agent.
  if (key === 'action_loop') return { ...base, kind: 'action', action: 'loop' };
  if (key === 'remote_managed') {
    return { ...base, kind: 'remote', agent: 'support-triage', environment: 'prod' };
  }
  if (key.startsWith('sg_')) {
    const workflow = key.slice(3);
    const child = p.workflows[workflow];
    if (!child) return null;
    // A subgraph's ports are its contract with the parent, and they were being
    // left empty — the field existed, AML rendered it, and nothing ever wrote
    // one. Matching channel *names* is the wrong default: a port exists
    // precisely to map `lead` onto `record`, so the two sides normally differ.
    // Position is what carries the meaning — first in, last out — and the
    // author renames from there.
    type Port = { side: 'in' | 'out'; parent: string; child: string };
    const pc = parentKey ? (p.workflows[parentKey]?.channels ?? []) : [];
    const cc = child.channels;
    const ports: Port[] = [];
    if (pc.length > 0 && cc.length > 0) {
      ports.push({ side: 'in', parent: pc[0]!, child: cc[0]! });
      // A single-channel child is an input; claiming an output from the same
      // name would be a guess rather than a proposal.
      if (cc.length > 1 && pc.length > 1) {
        ports.push({ side: 'out', parent: pc[pc.length - 1]!, child: cc[cc.length - 1]! });
      }
    }
    return { ...base, ports, kind: 'subgraph', workflow, label: child.label };
  }
  if (key === 'code_act') {
    return {
      ...base, kind: 'agent', agentKind: 'code_act', model: 'gemini-2.5-flash',
      instruction: '', tools: [], codeRuntime: 'python', maxErrorChars: 4096,
    };
  }
  if (['sequential', 'parallel', 'loop', 'conditional', 'llm_conditional'].includes(key)) {
    return {
      ...base,
      kind: 'agent',
      agentKind: key as 'sequential' | 'parallel' | 'loop' | 'conditional' | 'llm_conditional',
      model: key === 'llm_conditional' ? 'gemini-2.5-flash' : '',
      instruction: key === 'llm_conditional' ? 'Classify the input and return one route label.' : '',
      tools: [],
      sharedState: key === 'parallel' ? 'isolated' : null,
      maxIterations: key === 'loop' ? 3 : null,
      condition: key === 'conditional' ? 'state.enabled == true' : '',
    };
  }
  return { ...base, kind: 'action', action: key };
}

/** Place a dropped item. */
export function applyDrop(
  p: Project, scope: Scope, key: string, name: string, drop: DropShape, at: { x: number; y: number },
): { project: Project; select: string | null; note: string } {
  const next = structuredClone(p);
  const position: [number, number] = [snap(at.x), snap(at.y)];

  if (drop.on === 'agent') {
    // Attachments land on the agent's tool list, carrying the palette key so
    // the service requirement stays recoverable.
    const wfKey = scope.plane === 'workflow' ? scope.workflow : null;
    const node = wfKey ? next.workflows[wfKey]?.nodes.find((n) => n.id === drop.node) : undefined;
    if (node?.kind === 'agent') {
      const tool: ToolRef = { key, name };
      if (!node.tools.some((t) => t.key === key)) node.tools.push(tool);
      return { project: next, select: node.id, note: `Attached ${name} to ${node.label}.` };
    }
    return { project: p, select: null, note: 'That cannot take an attachment.' };
  }

  if (drop.on === 'swarm') {
    const swarm = next.team.swarms.find((s) => s.id === drop.node);
    const member = next.team.members.find((m) => `wf_${m.workflow}` === key);
    if (swarm && member && !swarm.members.includes(member.id)) {
      swarm.members.push(member.id);
      return { project: next, select: swarm.id, note: `${member.label} joined the swarm.` };
    }
    return { project: p, select: null, note: 'That member is already in the swarm.' };
  }

  if (scope.plane === 'team') {
    if (key === 'coordinator') {
      if (next.team.coordinator) {
        return { project: p, select: null, note: 'The team already has a coordinator.' };
      }
      next.team.coordinator = {
        id: 'coordinator', label: 'Coordinator', model: 'gemini-2.5-flash',
        instruction: `Coordinate this team. Delegate to the members available to you.`,
        position,
      };
      return { project: next, select: 'coordinator', note: 'Coordinator added — wire it to a member.' };
    }
    if (key === 'swarm') {
      const sid = 'sw' + Math.random().toString(36).slice(2, 5);
      next.team.swarms.push({ id: sid, label: 'Swarm', members: [], shared_state: false, position });
      return { project: next, select: sid, note: 'Swarm added — drop workflows onto it.' };
    }
    if (key.startsWith('wf_')) {
      const workflow = key.slice(3);
      if (!next.workflows[workflow]) {
        return { project: p, select: null, note: 'No such workflow.' };
      }
      const mid = 'm' + Math.random().toString(36).slice(2, 5);
      next.team.members.push({
        id: mid, label: next.workflows[workflow]!.label, workflow, position,
      });
      return { project: next, select: mid, note: 'Member added — draw an edge to reach it.' };
    }
    return { project: p, select: null, note: 'That does not belong on the team plane.' };
  }

  const wfKey = scope.workflow;
  const node = nodeFor(key, name, position, next, wfKey);
  if (!node) return { project: p, select: null, note: 'That workflow does not exist.' };
  const w = next.workflows[wfKey];
  if (!w) return { project: p, select: null, note: 'That workflow does not exist.' };
  w.nodes.push(node);

  if (drop.on === 'edge') {
    // Dropping on a wire inserts between its ends. The upstream label stays
    // with the data leaving A; the new hop is unlabelled until the node
    // declares an output.
    const edge = w.edges[drop.index];
    if (edge) {
      const { from, to, channel } = edge;
      w.edges.splice(drop.index, 1,
        { from, to: node.id, channel },
        { from: node.id, to, channel: '' });
      return { project: next, select: node.id, note: `${name} inserted on that connection.` };
    }
  }
  return { project: next, select: node.id, note: `${name} added — drag from a handle to connect it.` };
}

type DropShape =
  | { on: 'canvas' }
  | { on: 'agent'; node: string }
  | { on: 'edge'; index: number }
  | { on: 'swarm'; node: string }
  | { on: 'nothing'; why: string };

/** Connect two boxes. On the team plane the mode is required. */
export function connect(
  p: Project, scope: Scope, from: string, to: string, mode?: Reach,
): { project: Project; note: string } {
  const next = structuredClone(p);
  if (scope.plane === 'team') {
    if (next.team.edges.some((e) => e.from === from && e.to === to)) {
      return { project: p, note: 'Those are already connected.' };
    }
    next.team.edges.push({ from, to, mode: mode ?? 'delegate' });
    return { project: next, note: `${from} ${mode === 'handoff' ? 'hands off to' : 'delegates to'} ${to}.` };
  }
  const w = next.workflows[scope.workflow];
  if (!w) return { project: p, note: 'No such workflow.' };
  if (w.edges.some((e) => e.from === from && e.to === to)) {
    return { project: p, note: 'Those are already connected.' };
  }
  // A team's first connection names its coordinator; the next ones are the
  // coordinator's relationships, delegate or handoff as the team's mode says.
  // An entrypoint runs one thing: connected to a team, it runs the team.
  if (w.nodes.find((n) => n.id === from)?.kind === 'trigger' && w.nodes.find((n) => n.id === to)?.kind === 'team') {
    w.edges = w.edges.filter((e) => e.from !== from);
    w.edges.push({ from, to, channel: 'input' });
    return { project: next, note: 'Connected. This entrypoint now runs the team.' };
  }
  const team = w.nodes.find((n) => n.id === from);
  if (team?.kind === 'team' && w.nodes.find((n) => n.id === to)?.kind === 'agent') {
    const lead = w.edges.find((e) => e.from === from && w.nodes.find((n) => n.id === e.to)?.kind === 'agent');
    if (!lead) {
      w.edges.push({ from, to, channel: 'coordinator' });
      return { project: next, note: 'Connected. This agent leads the team; connect the team to each member next.' };
    }
    if (lead.to === to || w.edges.some((e) => e.from === lead.to && e.to === to)) {
      return { project: p, note: 'That agent is already in the team.' };
    }
    w.edges.push({ from: lead.to, to, channel: team.mode === 'handoff' ? 'handoff' : 'delegate' });
    return { project: next, note: `Connected. The team's lead ${team.mode === 'handoff' ? 'hands off to' : 'delegates to'} it.` };
  }
  const memberSource = w.nodes.find((n) => n.id === from);
  const inTeam = memberSource?.kind === 'agent' && (memberSource.teamMember
    || w.edges.some((e) => e.to === from && (e.channel === 'coordinator' || e.channel === 'delegate' || e.channel === 'handoff')));
  if (inTeam && w.nodes.find((n) => n.id === to)?.kind === 'agent') {
    w.edges.push({ from, to, channel: 'delegate' });
    return { project: next, note: 'Connected. It delegates to that agent; choose handoff in the team inspector.' };
  }
  w.edges.push({ from, to, channel: '' });
  // A router that does not yet know what to read routes on what the step
  // wired into it says: an agent step writes its reply under its name.
  const target = w.nodes.find((n) => n.id === to);
  const source = w.nodes.find((n) => n.id === from);
  if (target?.router?.kind === 'state_field' && !target.router.field.trim() && source && source.kind !== 'start' && source.kind !== 'trigger') {
    const field = source.step?.key ?? stepKey(source.label);
    if (field) {
      target.router = { kind: 'state_field', field };
      return { project: next, note: `Connected. ${target.label} routes on what ${source.label} says.` };
    }
  }
  // A connection leaving a router is a route: it takes the name of where it
  // goes (what a step must say to go there), or the router's next outcome.
  // The way to END is the default, so any reply no route names finishes.
  const router = source?.router;
  if (router && target) {
    const edge = w.edges[w.edges.length - 1]!;
    const used = new Set(w.edges.filter((e) => e.from === from).flatMap((e) => e.channel.split(',').map((l) => l.trim())));
    const outcomes = router.kind === 'maximum_iterations' ? ['continue', 'done']
      : router.kind === 'state_field' ? [target.kind === 'end' ? 'default' : target.step?.key ?? stepKey(target.label)]
      : ['true', 'false'];
    edge.channel = outcomes.find((outcome) => !used.has(outcome)) ?? '';
    return {
      project: next,
      note: edge.channel
        ? `Connected. A run goes to ${target.label} on "${edge.channel}"; change the route in the inspector.`
        : 'Connected. Label the connection with the route it takes, in the inspector.',
    };
  }
  return { project: next, note: 'Connected.' };
}

/** The runtime name a new step gets from its name, as the save gives it. */
export function stepKey(label: string): string {
  return label.toLowerCase().replace(/[^a-z0-9]+/g, '_').replace(/^_+|_+$/g, '');
}

/** Move one end of an existing edge. The pinned end stays. */
export function reconnect(
  p: Project, scope: Scope, index: number, end: 'from' | 'to', node: string,
): { project: Project; note: string } {
  const next = structuredClone(p);
  const list = scope.plane === 'team' ? next.team.edges : next.workflows[scope.workflow]?.edges;
  const edge = list?.[index];
  if (!edge) return { project: p, note: 'That connection is gone.' };
  if (end === 'from') edge.from = node;
  else edge.to = node;
  if (edge.from === edge.to) return { project: p, note: 'A node cannot connect to itself.' };
  return { project: next, note: `Reconnected to ${node}.` };
}

export function deleteEdge(p: Project, scope: Scope, index: number): { project: Project; note: string } {
  const next = structuredClone(p);
  const list = scope.plane === 'team' ? next.team.edges : next.workflows[scope.workflow]?.edges;
  if (!list?.[index]) return { project: p, note: 'That connection is gone.' };
  list.splice(index, 1);
  return { project: next, note: 'Connection removed.' };
}

/** Duplicate a configurable workflow node without inventing new connections. */
export function duplicateBox(
  p: Project,
  scope: Scope,
  boxId: string,
): { project: Project; select: string | null; note: string } {
  if (scope.plane !== 'workflow') return { project: p, select: null, note: 'Duplicate a workflow node from its workflow canvas.' };
  const source = p.workflows[scope.workflow]?.nodes.find((node) => node.id === boxId);
  if (!source || source.kind === 'start' || source.kind === 'end') {
    return { project: p, select: null, note: 'That node cannot be duplicated.' };
  }
  const next = structuredClone(p);
  const copy = structuredClone(source);
  copy.id = id();
  // A copy is a new step, not the one it was copied from.
  delete copy.step;
  copy.label = `${copy.label} copy`;
  copy.position = [copy.position[0] + 32, copy.position[1] + 32];
  next.workflows[scope.workflow]!.nodes.push(copy);
  return { project: next, select: copy.id, note: `${source.label} duplicated without connections.` };
}

/** Delete a workflow node and every connection that names it. */
export function deleteBox(
  p: Project,
  scope: Scope,
  boxId: string,
): { project: Project; note: string } {
  if (scope.plane !== 'workflow') return { project: p, note: 'Delete team members from the team inspector.' };
  const workflow = p.workflows[scope.workflow];
  const source = workflow?.nodes.find((node) => node.id === boxId);
  if (!workflow || !source || source.kind === 'start' || source.kind === 'end') {
    return { project: p, note: 'That node cannot be deleted.' };
  }
  const next = structuredClone(p);
  const target = next.workflows[scope.workflow]!;
  target.nodes = target.nodes.filter((node) => node.id !== boxId);
  target.edges = target.edges.filter((edge) => edge.from !== boxId && edge.to !== boxId);
  return { project: next, note: `${source.label} and its connections were deleted.` };
}

/** Apply a computed layout back to the project. */
export function applyLayout(p: Project, scope: Scope, laid: NodeSchema[]): Project {
  let next = p;
  for (const n of laid) next = moveBox(next, scope, n.id, n.position);
  return next;
}

export const mutate = {
  moveBox, applyDrop, connect, reconnect, deleteEdge, duplicateBox, deleteBox, applyLayout,
};
