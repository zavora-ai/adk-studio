import type { CanonicalAuthoringProject } from './generated/CanonicalAuthoringProject';
import type { AuthoringAgent } from './generated/AuthoringAgent';
import type { AuthoringManualEntrypoint } from './generated/AuthoringManualEntrypoint';
import type { AuthoringTeam } from './generated/AuthoringTeam';
import type { AuthoringTeamMember } from './generated/AuthoringTeamMember';
import type { AuthoringTeamRelationship } from './generated/AuthoringTeamRelationship';
import type { AuthoringWorkflow } from './generated/AuthoringWorkflow';
import type { AuthoringWorkflowEdge } from './generated/AuthoringWorkflowEdge';
import type { AuthoringWorkflowNode } from './generated/AuthoringWorkflowNode';
import type { AuthoringWorkflowNodeKind } from './generated/AuthoringWorkflowNodeKind';
import type { AuthoringWorkflowRoute } from './generated/AuthoringWorkflowRoute';
import type { AuthoringWorkflowRouter } from './generated/AuthoringWorkflowRouter';
import type { AgentKind, EdgeSchema, NodeSchema, Project, Provider, WorkflowSchema } from './types';

export class CanonicalViewError extends Error {}

type IdFactory = () => string;

const emptyServices = {
  artifact: 'none' as const,
  rag: null,
  memory: 'none' as const,
  telemetry: null,
};

/** Render the canonical Sprint 4 subset through the established Studio Next canvas. */
export function authoringToProject(authoring: CanonicalAuthoringProject): Project {
  const provider = commonProvider(authoring);
  const agentNodes: NodeSchema[] = authoring.agents.map((agent) => ({
    id: agent.id,
    label: agent.name,
    kind: 'agent',
    agentKind: agent.kind,
    model: agent.model ?? '',
    instruction: agent.instruction ?? '',
    tools: [],
    sharedState: agent.shared_state,
    maxIterations: agent.max_iterations,
    condition: agent.condition ?? '',
    codeRuntime: agent.code_runtime ?? '',
    maxErrorChars: agent.max_error_chars,
    toolServers: [...(agent.toolsets ?? [])],
    askBeforeTools: agent.ask_before_tools ?? false,
    askServers: (agent.ask_toolsets ?? []).map((approval) => ({
      serverId: approval.toolset_id, tools: [...approval.tools],
    })),
    ports: [],
    config: {
      ...(agent.description === '' ? {} : { description: agent.description }),
      ...(agent.temperature === null ? {} : { temperature: String(agent.temperature) }),
      ...(agent.max_output_tokens === null ? {} : { max_output_tokens: String(agent.max_output_tokens) }),
    },
    position: [agent.x, agent.y],
  }));
  const workflows = authoring.workflows ?? [];
  const agentById = new Map(agentNodes.map((node) => [node.id, node]));
  // A workflow step is drawn as the agent it runs, or as an action node of
  // its own. `drawn` finds the canvas node for a step.
  const stepNodes: NodeSchema[] = [];
  const drawn = new Map<string, string>();
  for (const workflow of workflows) {
    for (const node of workflow.nodes) {
      const step = {
        workflow: workflow.id, workflowName: workflow.name, workflowDescription: workflow.description,
        node: node.id, key: node.key, name: node.name,
      };
      if (node.kind === 'agent') {
        const agent = node.agent_id ? agentById.get(node.agent_id) : undefined;
        if (!agent) throw new CanonicalViewError(`step ${node.name} runs an agent the project does not have`);
        if (agent.step) {
          throw new CanonicalViewError(
            `${agent.label} runs in two workflow steps; the canvas draws each agent once`,
          );
        }
        agent.step = step;
        if (node.fan_in) agent.fanIn = node.fan_in;
        drawn.set(`${workflow.id}:${node.id}`, agent.id);
      } else {
        if (agentById.has(node.id) || stepNodes.some((other) => other.id === node.id)) {
          throw new CanonicalViewError(`step ${node.name} shares its id with another component`);
        }
        stepNodes.push({
          id: node.id,
          label: node.name,
          kind: 'action',
          action: node.kind === 'passthrough' ? ROUTER_ACTION : node.kind,
          ports: [],
          config: textValues(node.values),
          position: [node.x, node.y],
          step,
          ...(node.fan_in ? { fanIn: node.fan_in } : {}),
        });
        drawn.set(`${workflow.id}:${node.id}`, node.id);
      }
    }
  }
  const placed = (workflow: AuthoringWorkflow, node: string) => drawn.get(`${workflow.id}:${node}`) ?? node;
  // A passthrough step is a router waiting for its routes: it reads what the
  // agent step before it said until its connections are labelled.
  for (const workflow of workflows) {
    for (const node of workflow.nodes) {
      if (node.kind !== 'passthrough') continue;
      if (workflow.edges.some((edge) => edge.kind === 'conditional' && edge.source === node.id)) continue;
      const before = workflow.edges.flatMap((edge) =>
        edge.kind === 'direct' && edge.target === node.id ? [edge.source] : []);
      const agentStep = workflow.nodes.find((candidate) => candidate.kind === 'agent' && before.includes(candidate.id));
      const router = stepNodes.find((candidate) => candidate.id === node.id);
      if (router) router.router = { kind: 'state_field', field: agentStep?.key ?? '' };
    }
  }
  const entryTargets = (workflow: AuthoringWorkflow) => workflow.edges.flatMap((edge) =>
    edge.kind === 'entry' ? edge.targets.map((target) => placed(workflow, target)) : []);
  // A team is a box leading to its coordinator; each relationship is a
  // connection between two of its members' agents, labelled delegate or handoff.
  const teams = authoring.teams ?? [];
  const teamNodes: NodeSchema[] = [];
  const teamEdges: EdgeSchema[] = [];
  for (const team of teams) {
    teamNodes.push({
      id: team.id, label: team.name, kind: 'team', mode: team.mode, description: team.description,
      ports: [], position: [team.x, team.y],
    });
    const agentOf = new Map(team.members.map((member) => [member.id, member.agent_id]));
    for (const member of team.members) {
      const agent = agentById.get(member.agent_id);
      if (!agent) throw new CanonicalViewError(`team member ${member.name} runs an agent the project does not have`);
      if (agent.teamMember) {
        throw new CanonicalViewError(`${agent.label} is in two teams; the canvas draws each agent once`);
      }
      agent.teamMember = { team: team.id, member: member.id, name: member.name, role: member.role };
    }
    const coordinator = agentOf.get(team.coordinator);
    if (coordinator) teamEdges.push({ from: team.id, to: coordinator, channel: 'coordinator' });
    for (const relationship of team.relationships) {
      const from = agentOf.get(relationship.from);
      const to = agentOf.get(relationship.to);
      if (from && to) teamEdges.push({ from, to, channel: relationship.interaction });
    }
  }
  const triggerNodes: NodeSchema[] = authoring.entrypoints.map((entrypoint, index) => {
    const workflow = workflows.find((candidate) => candidate.id === entrypoint.workflow_id);
    const first = workflow
      ? [...agentNodes, ...stepNodes].find((node) => node.id === entryTargets(workflow)[0])
      : entrypoint.team_id
        ? teamNodes.find((candidate) => candidate.id === entrypoint.team_id)
        : agentNodes.find((candidate) => candidate.id === entrypoint.agent_id);
    return {
      id: entrypoint.id,
      label: entrypoint.name,
      kind: 'trigger',
      mode: entrypoint.mode,
      ports: [],
      config: { entrypoint_key: entrypoint.key },
      ...(entrypoint.starters?.length ? { starters: entrypoint.starters } : {}),
      position: [
        Math.max(150, (first?.position[0] ?? 400) - 250),
        (first?.position[1] ?? 180) + index * 56,
      ],
    };
  });
  // Agents first: their positions are saved, so they must not be moved by a
  // trigger, whose position is derived from its agent on every load. Moving an
  // agent out of a trigger's way would be saved, move the trigger with it, and
  // push the agent again on the next load.
  separate([...agentNodes, ...stepNodes, ...teamNodes, ...triggerNodes]);
  // An agent an entrypoint runs ends the turn; a workflow says where it ends.
  const linkedAgents = new Set(authoring.entrypoints
    .map((entrypoint) => entrypoint.agent_id)
    .filter((agent): agent is string => !!agent && !agentById.get(agent)?.step && !agentById.get(agent)?.teamMember));
  const right = Math.max(680, ...[...agentNodes, ...stepNodes].map((node) => node.position[0] + 270));
  const workflowEdges: EdgeSchema[] = [];
  for (const workflow of workflows) {
    const runBy = authoring.entrypoints.filter((entrypoint) => entrypoint.workflow_id === workflow.id);
    if (!runBy.length) {
      for (const target of entryTargets(workflow)) workflowEdges.push({ from: 'start', to: target, channel: '' });
    }
    const routed = new Set<string>();
    for (const edge of workflow.edges) {
      if (edge.kind === 'direct') {
        workflowEdges.push({
          from: placed(workflow, edge.source),
          to: edge.target === null ? 'end' : placed(workflow, edge.target),
          channel: '',
        });
      } else if (edge.kind === 'conditional') {
        const source = placed(workflow, edge.source);
        if (routed.has(source)) {
          throw new CanonicalViewError('a step has two routers; the canvas shows one router per step');
        }
        routed.add(source);
        const node = [...agentNodes, ...stepNodes].find((candidate) => candidate.id === source);
        if (node) node.router = { ...edge.router };
        // Routes to one place share a connection, labelled with all of them.
        const labels = new Map<string, string[]>();
        for (const route of edge.routes) {
          const to = route.target === null ? 'end' : placed(workflow, route.target);
          labels.set(to, [...(labels.get(to) ?? []), route.label]);
        }
        for (const [to, names] of labels) workflowEdges.push({ from: source, to, channel: names.join(', ') });
      }
    }
  }
  return {
    id: authoring.project_id,
    version: '3.0',
    name: authoring.name,
    description: authoring.description,
    runtime: 'managed',
    provider,
    team: {
      label: authoring.name,
      coordinator: null,
      members: [{ id: 'm0', label: 'Main', workflow: 'main', position: [320, 200] }],
      edges: [],
      swarms: [],
      execution: 'sequential',
      max_depth: 2,
      shared_guardrails: false,
    },
    workflows: {
      main: {
        label: 'workflow',
        description: '',
        nodes: [
          { id: 'start', label: 'START', kind: 'start', ports: [], position: [40, 218] },
          ...triggerNodes,
          ...agentNodes,
          ...stepNodes,
          ...teamNodes,
          { id: 'end', label: 'END', kind: 'end', ports: [], position: [right, 218] },
        ],
        edges: [
          ...authoring.entrypoints.flatMap((entrypoint) => {
            const workflow = workflows.find((candidate) => candidate.id === entrypoint.workflow_id);
            const targets = workflow
              ? entryTargets(workflow)
              : entrypoint.team_id ? [entrypoint.team_id] : entrypoint.agent_id ? [entrypoint.agent_id] : [];
            return [
              { from: 'start', to: entrypoint.id, channel: '' },
              ...targets.map((target) => ({ from: entrypoint.id, to: target, channel: 'input' })),
            ];
          }),
          ...authoring.agents
            .filter((agent) => linkedAgents.has(agent.id))
            .map((agent) => ({ from: agent.id, to: 'end', channel: 'output' })),
          ...authoring.agents.flatMap(compositionEdges),
          ...workflowEdges,
          ...teamEdges,
        ],
        channels: ['input', 'output'],
      },
    },
    services: emptyServices,
    cases: [],
    toolServers: (authoring.toolsets ?? []).map((toolset) => ({
      id: toolset.id,
      key: toolset.key,
      name: toolset.name,
      command: toolset.command,
      arguments: [...toolset.arguments],
      credentials: [...(toolset.credentials ?? [])],
      ...(toolset.url ? { url: toolset.url, headers: (toolset.headers ?? []).map((header) => ({ ...header })) } : {}),
      ...(toolset.builtin ? { builtin: toolset.builtin } : {}),
    })),
    ...(authoring.tests ? { tests: authoring.tests } : {}),
  };
}

/** Footprint a node needs on the canvas, with room for its wires. */
const NODE_W = 200;
const NODE_H = 90;
const NUDGE = 110;

/** Move apart nodes that would be drawn on top of each other.
 *
 *  A component written into the project file by hand or by an agent has no
 *  saved position, so it arrives at the default spot, usually under something
 *  else. Earlier nodes keep their place; a later one that collides moves down
 *  until it is clear. The new position is saved with the next edit. */
export function separate(nodes: NodeSchema[]): void {
  const placed: NodeSchema[] = [];
  for (const node of nodes) {
    let [x, y] = node.position;
    const collides = () => placed.some((other) =>
      Math.abs(other.position[0] - x) < NODE_W && Math.abs(other.position[1] - y) < NODE_H);
    for (let attempts = 0; collides() && attempts < 200; attempts += 1) y += NUDGE;
    node.position = [x, y];
    placed.push(node);
  }
}

/** Apply the established canvas view back to the generated Rust-owned contract. */
export function projectToAuthoring(
  project: Project,
  baseline: CanonicalAuthoringProject,
  id: IdFactory = () => crypto.randomUUID(),
): CanonicalAuthoringProject {
  assertSupportedShell(project);
  const workflow = project.workflows.main!;
  const agentNodes = workflow.nodes.filter((node) => node.kind === 'agent');
  const triggerNodes = workflow.nodes.filter((node) => node.kind === 'trigger');
  const baselineEntrypoints = new Map(baseline.entrypoints.map((entrypoint) => [entrypoint.id, entrypoint]));
  const serverIds = new Set((project.toolServers ?? []).map((server) => server.id));
  const agents = agentNodes.map((node): AuthoringAgent => {
    if (node.kind !== 'agent') throw new CanonicalViewError('only LLM agents can be saved in Sprint 4');
    if (node.tools.length) {
      throw new CanonicalViewError(
        `${node.label} has ${node.tools.map((tool) => tool.name).join(', ')} attached, which cannot be saved yet. ` +
        'Remove it and give the agent a tool server in the inspector instead.',
      );
    }
    assertConfigKeys(node, ['description', 'temperature', 'max_output_tokens']);
    const kind = node.agentKind ?? 'llm';
    const outgoing = workflow.edges.filter((edge) => edge.from === node.id && agentNodes.some((candidate) => candidate.id === edge.to));
    const memberRefs = outgoing.map((edge) => localAgent(edge.to));
    const branch = (name: string, fallbackIndex: number) => {
      const exact = outgoing.find((edge) => edge.channel === name);
      const fallback = outgoing[fallbackIndex];
      return exact ? localAgent(exact.to) : fallback ? localAgent(fallback.to) : null;
    };
    const routes = kind === 'llm_conditional'
      ? outgoing
          .filter((edge) => edge.channel !== 'default')
          .map((edge, index) => ({
            label: edge.channel.startsWith('route:') ? edge.channel.slice(6) : `route_${index + 1}`,
            runnable: localAgent(edge.to),
          }))
      : [];
    return {
      id: node.id,
      name: node.label,
      description: node.config?.description ?? '',
      kind,
      provider: isModelKind(kind) ? project.provider : null,
      model: isModelKind(kind) ? node.model : null,
      instruction: isModelKind(kind) ? node.instruction : null,
      temperature: kind === 'llm' || kind === 'code_act' ? optionalNumber(node.config?.temperature) : null,
      max_output_tokens: kind === 'llm' || kind === 'code_act' ? optionalInteger(node.config?.max_output_tokens) : null,
      members: ['sequential', 'parallel', 'loop'].includes(kind) ? memberRefs : [],
      shared_state: kind === 'parallel' ? node.sharedState ?? 'isolated' : null,
      max_iterations: kind === 'loop' ? node.maxIterations ?? 3 : null,
      condition: kind === 'conditional' ? node.condition ?? '' : null,
      if_true: kind === 'conditional' ? branch('if_true', 0) : null,
      if_false: kind === 'conditional' ? branch('if_false', 1) : null,
      routes,
      default_route: kind === 'llm_conditional'
        ? outgoing.find((edge) => edge.channel === 'default') ? localAgent(outgoing.find((edge) => edge.channel === 'default')!.to) : null
        : null,
      code_runtime: kind === 'code_act' ? node.codeRuntime ?? 'python' : null,
      max_error_chars: kind === 'code_act' ? node.maxErrorChars ?? 4096 : null,
      // Only agents that run a model loop take tools, and only servers the
      // project still has: removing a server detaches it everywhere.
      toolsets: kind === 'llm' || kind === 'code_act'
        ? (node.toolServers ?? []).filter((id) => serverIds.has(id))
        : [],
      // Asking only means something for an agent that can call tools.
      ask_before_tools: (kind === 'llm' || kind === 'code_act') && (node.askBeforeTools ?? false),
      // Per server, only for servers this agent still has.
      ask_toolsets: kind === 'llm' || kind === 'code_act'
        ? (node.askServers ?? [])
            .filter((approval) => (node.toolServers ?? []).includes(approval.serverId) && serverIds.has(approval.serverId))
            .map((approval) => ({ toolset_id: approval.serverId, tools: [...approval.tools] }))
        : [],
      x: node.position[0],
      y: node.position[1],
    };
  });
  const plan = planWorkflows(workflow, baseline, id);
  const entrypoints = triggerNodes.map((node, index): AuthoringManualEntrypoint => {
    assertConfigKeys(node, ['entrypoint_key']);
    const target = plan.entrypoints.get(node.id)!;
    const previous = baselineEntrypoints.get(node.id);
    return {
      id: node.id,
      activation_id: previous?.activation_id ?? id(),
      key: previous?.key ?? node.config?.entrypoint_key ?? uniqueKey(triggerNodes, index),
      name: node.label,
      mode: previous?.mode ?? (node.mode === 'single_turn' ? 'single_turn' : 'conversation'),
      agent_id: target.agent ?? null,
      workflow_id: target.workflow ?? null,
      ...(target.team ? { team_id: target.team } : {}),
    };
  });
  const unsupported = workflow.edges.find((edge) => !plan.saved.has(`${edge.from}>${edge.to}`));
  if (unsupported) {
    const name = (end: string) => workflow.nodes.find((node) => node.id === end)?.label ?? end;
    throw new CanonicalViewError(
      `the connection ${name(unsupported.from)} → ${name(unsupported.to)} cannot be saved: ` +
      'connect a trigger or START to the first step, and steps to each other or to END',
    );
  }
  return {
    schema_version: baseline.schema_version,
    project_id: baseline.project_id,
    name: project.name,
    description: project.description,
    agents,
    entrypoints,
    toolsets: (project.toolServers ?? []).map((server) => ({
      id: server.id,
      key: server.key,
      name: server.name,
      // A remote server has a URL and no command; a local one, the reverse;
      // a built-in toolset, neither.
      ...(server.builtin !== undefined
        ? { command: '', arguments: [], credentials: [], builtin: server.builtin }
        : server.url !== undefined
        ? {
            command: '', arguments: [], credentials: [],
            url: server.url,
            headers: (server.headers ?? []).map((header) => ({ ...header })),
          }
        : { command: server.command, arguments: [...server.arguments], credentials: [...server.credentials] }),
    })),
    workflows: plan.workflows,
    ...(plan.teams.length ? { teams: plan.teams } : {}),
    // `null` tells the host to leave the tests as they are.
    tests: project.tests ?? null,
  };
}

/** The canvas action that stands for a passthrough step, where a router sits. */
export const ROUTER_ACTION = 'router';

/** Action kinds a workflow step can be: the ones the native target builds. */
export const STEP_ACTIONS: readonly string[] = ['trigger', 'set', 'transform', 'switch', 'loop', 'merge', 'wait'];

/** The step kind a canvas action node saves as, or null for one it cannot. */
export function stepKindOf(action: string): AuthoringWorkflowNodeKind | null {
  if (action === ROUTER_ACTION) return 'passthrough';
  // The palette names the loop action apart from the Loop agent.
  if (action === 'action_loop') return 'loop';
  return STEP_ACTIONS.includes(action) ? action as AuthoringWorkflowNodeKind : null;
}

/** State channels a router reads, which its workflow must declare. */
export function routerChannel(router: AuthoringWorkflowRouter): string | null {
  switch (router.kind) {
    case 'state_field':
    case 'boolean_field': return router.field.trim() || null;
    case 'maximum_iterations': return 'iteration';
    case 'error_presence': return 'error';
  }
}

/** Route labels on a connection: it may carry several, comma separated. */
export function routeLabels(channel: string): string[] {
  return channel.split(',').map((label) => label.trim()).filter(Boolean);
}

/** An action step's settings as the inspector edits them: text. */
function textValues(values: Record<string, unknown>): Record<string, string> {
  return Object.fromEntries(Object.entries(values ?? {}).map(([key, value]) =>
    [key, typeof value === 'string' ? value : JSON.stringify(value)]));
}

/** Text settings back to the file's values. A value the file held as JSON
 *  other than text stays as it was while its text is unchanged; a field
 *  cleared in the inspector is left out. */
function fileValues(config: Record<string, string>, before: Record<string, unknown>): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [key, text] of Object.entries(config)) {
    const prior = before[key];
    if (prior !== undefined && typeof prior !== 'string' && JSON.stringify(prior) === text) out[key] = prior;
    else if (text !== '' || prior === '') out[key] = text;
  }
  return out;
}

interface WorkflowPlan {
  workflows: AuthoringWorkflow[];
  /** What each trigger runs. */
  entrypoints: Map<string, { agent?: string; workflow?: string; team?: string }>;
  teams: AuthoringTeam[];
  /** Every canvas connection the save accounts for, as `from>to`. */
  saved: Set<string>;
}

/** Read the workflows off the plane.
 *
 *  A workflow is a group of agents and action steps joined by connections
 *  (a composition agent's connections to its members do not count). A lone
 *  agent a trigger runs is that trigger's agent, as before; anything else
 *  wired up (a step, a router, two agents in a row, a start or an end) is a
 *  workflow. Each group keeps the id of the file's workflow most of its steps
 *  came from, so editing never renames or renumbers what is already there. */
function planWorkflows(plane: WorkflowSchema, baseline: CanonicalAuthoringProject, id: IdFactory): WorkflowPlan {
  const byId = new Map(plane.nodes.map((node) => [node.id, node]));
  const works = (nodeId: string) => {
    const node = byId.get(nodeId);
    return node?.kind === 'agent' || node?.kind === 'action';
  };
  const composition = (edge: EdgeSchema) => {
    const from = byId.get(edge.from);
    return from?.kind === 'agent' && isCompositionKind(from.agentKind ?? 'llm') && byId.get(edge.to)?.kind === 'agent';
  };
  const saved = new Set<string>();
  const save = (edge: { from: string; to: string }) => saved.add(`${edge.from}>${edge.to}`);
  for (const edge of plane.edges) if (composition(edge)) save(edge);
  // A delegate or handoff connection between two agents is a team
  // relationship, not a step of a workflow.
  const wires = plane.edges.filter((edge) => works(edge.from) && (works(edge.to) || edge.to === 'end')
    && !composition(edge) && !teamRelationship(byId, edge));

  const root = new Map<string, string>();
  for (const node of plane.nodes) if (works(node.id)) root.set(node.id, node.id);
  const find = (nodeId: string): string => {
    let at = nodeId;
    while (root.get(at) !== at) at = root.get(at)!;
    root.set(nodeId, at);
    return at;
  };
  for (const edge of wires) if (edge.to !== 'end') root.set(find(edge.from), find(edge.to));
  const groups = new Map<string, NodeSchema[]>();
  for (const node of plane.nodes) {
    if (!works(node.id)) continue;
    groups.set(find(node.id), [...(groups.get(find(node.id)) ?? []), node]);
  }

  const triggers = plane.nodes.filter((node) => node.kind === 'trigger');
  const targetsOf = (trigger: string) => plane.edges
    .filter((edge) => edge.from === trigger && works(edge.to))
    .map((edge) => edge.to);
  const started = new Set(plane.edges.filter((edge) => edge.from === 'start' && works(edge.to)).map((edge) => edge.to));
  const triggered = new Set(triggers.flatMap((trigger) => targetsOf(trigger.id)));
  const baselineEntrypoints = new Map(baseline.entrypoints.map((entrypoint) => [entrypoint.id, entrypoint]));

  const isWorkflow = (members: NodeSchema[]) => {
    if (members.length > 1) return true;
    const [only] = members;
    if (!only || only.kind !== 'agent') return true;
    if (only.step || only.router || started.has(only.id)) return true;
    // A lone agent a trigger runs ends the turn itself; its wire to END is
    // only drawn. A lone agent wired to END with nothing running it is the
    // start of a workflow.
    // The END wire drawn while an entrypoint ran it alone is only a drawing.
    return !triggered.has(only.id)
      && wires.some((edge) => edge.from === only.id && !(edge.to === 'end' && edge.channel === 'output'));
  };

  const prior = new Map((baseline.workflows ?? []).map((workflow) => [workflow.id, workflow]));
  const claimed = new Set<string>();
  const memberOf = new Map<string, string>();
  const planned: { id: string; members: NodeSchema[] }[] = [];
  for (const members of groups.values()) {
    if (!isWorkflow(members)) continue;
    const counts = new Map<string, number>();
    for (const member of members) {
      const workflow = member.step?.workflow;
      if (workflow && prior.has(workflow) && !claimed.has(workflow)) counts.set(workflow, (counts.get(workflow) ?? 0) + 1);
    }
    const best = [...counts.entries()].sort((a, b) => b[1] - a[1])[0]?.[0];
    const workflowId = best ?? id();
    claimed.add(workflowId);
    planned.push({ id: workflowId, members });
    for (const member of members) memberOf.set(member.id, workflowId);
  }

  // What each trigger runs: its agent, when that agent is in no workflow, or
  // when the file already had the entrypoint run an agent that is also a
  // workflow step; otherwise the workflow its targets belong to.
  const entrypoints = new Map<string, { agent?: string; workflow?: string; team?: string }>();
  for (const trigger of triggers) {
    save({ from: 'start', to: trigger.id });
    const team = plane.edges.find((edge) => edge.from === trigger.id && byId.get(edge.to)?.kind === 'team');
    if (team) {
      entrypoints.set(trigger.id, { team: team.to });
      save(team);
      continue;
    }
    const targets = targetsOf(trigger.id);
    const previous = baselineEntrypoints.get(trigger.id);
    const only = targets.length === 1 && byId.get(targets[0]!)?.kind === 'agent' ? targets[0]! : null;
    if (only && (!memberOf.has(only) || (previous?.agent_id === only && byId.get(only)?.step))) {
      entrypoints.set(trigger.id, { agent: only });
      save({ from: trigger.id, to: only });
      if (!memberOf.has(only)) save({ from: only, to: 'end' });
      continue;
    }
    const workflowIds = new Set(targets.map((target) => memberOf.get(target)));
    const [workflowId] = [...workflowIds];
    if (!targets.length || workflowIds.size !== 1 || !workflowId) {
      throw new CanonicalViewError(
        `manual entrypoint ${trigger.label} must connect to one agent, a team, or the first steps of one workflow`,
      );
    }
    entrypoints.set(trigger.id, { workflow: workflowId });
    for (const target of targets) save({ from: trigger.id, to: target });
  }
  const runsWorkflow = (trigger: string) => entrypoints.get(trigger)?.workflow;
  // A drawn END wire from an agent in no workflow (one a team now runs, say)
  // is left as it is.
  for (const edge of wires) {
    if (edge.to === 'end' && edge.channel === 'output' && !memberOf.has(edge.from)) save(edge);
  }

  const workflows = planned.map(({ id: workflowId, members }): AuthoringWorkflow => {
    const before = prior.get(workflowId);
    const priorNodes = new Map((before?.nodes ?? []).map((node) => [node.id, node]));
    const ids = new Set<string>();
    const stepId = new Map<string, string>();
    for (const member of members) {
      let nodeId = member.kind === 'agent' && member.step?.workflow === workflowId ? member.step.node : member.kind === 'agent' ? id() : member.id;
      if (ids.has(nodeId)) nodeId = id();
      ids.add(nodeId);
      stepId.set(member.id, nodeId);
    }
    // Keys a step already has stay; a new step's key comes from its name.
    const keys = new Map<string, string>();
    const taken = new Set<string>();
    for (const member of members) {
      const key = member.step?.workflow === workflowId ? member.step.key : undefined;
      if (key && !taken.has(key)) { keys.set(member.id, key); taken.add(key); }
    }
    for (const member of members) {
      if (keys.has(member.id)) continue;
      const base = slug(member.label) || (member.kind === 'action' ? member.action : 'step');
      let key = base;
      for (let n = 2; taken.has(key); n += 1) key = `${base}_${n}`;
      keys.set(member.id, key);
      taken.add(key);
    }
    const nodes = members.map((member): AuthoringWorkflowNode => {
      const nodeId = stepId.get(member.id)!;
      if (member.kind === 'agent') {
        return {
          id: nodeId, key: keys.get(member.id)!,
          name: member.step?.workflow === workflowId ? member.step.name : member.label,
          kind: 'agent', agent_id: member.id, values: {}, fan_in: member.fanIn ?? null,
          x: member.position[0], y: member.position[1],
        };
      }
      if (member.kind !== 'action') throw new CanonicalViewError(`${member.label} cannot be a workflow step`);
      const kind = stepKindOf(member.action);
      if (!kind) throw new CanonicalViewError(`${member.label}: ${member.action} steps cannot be saved yet`);
      if (kind === 'passthrough') assertConfigKeys(member, []);
      return {
        id: nodeId, key: keys.get(member.id)!, name: member.label, kind, agent_id: null,
        values: kind === 'passthrough' ? {} : fileValues(member.config ?? {}, priorNodes.get(nodeId)?.values ?? {}),
        fan_in: member.fanIn ?? null,
        x: member.position[0], y: member.position[1],
      };
    });

    // Steps in the order the file had them; new ones after.
    const order = new Map((before?.nodes ?? []).map((node, index) => [node.id, index]));
    nodes.sort((a, b) => (order.get(a.id) ?? Infinity) - (order.get(b.id) ?? Infinity));
    const inWorkflow = new Set(members.map((member) => member.id));
    const entry = members
      .filter((member) => started.has(member.id) || triggers.some((trigger) =>
        runsWorkflow(trigger.id) === workflowId && targetsOf(trigger.id).includes(member.id)))
      .map((member) => stepId.get(member.id)!);
    for (const member of members) if (started.has(member.id)) save({ from: 'start', to: member.id });
    const directs: { source: string; target: string | null }[] = [];
    const routed = new Map<string, { router: AuthoringWorkflowRouter; routes: AuthoringWorkflowRoute[] }>();
    for (const member of members) {
      if (member.router) routed.set(stepId.get(member.id)!, { router: { ...member.router }, routes: [] });
    }
    // The wire drawn from an agent an entrypoint ran to END is only a
    // drawing; once the agent leads somewhere else, it is not a way out.
    const drawnOnly = (edge: EdgeSchema) => edge.to === 'end' && edge.channel === 'output' &&
      !byId.get(edge.from)?.router &&
      wires.some((other) => other.from === edge.from && other.to !== 'end');
    for (const edge of wires) {
      if (!inWorkflow.has(edge.from)) continue;
      save(edge);
      if (drawnOnly(edge)) continue;
      const source = stepId.get(edge.from)!;
      const target = edge.to === 'end' ? null : stepId.get(edge.to)!;
      const table = routed.get(source);
      const labels = routeLabels(edge.channel);
      if (table && labels.length) {
        for (const label of labels) {
          if (table.routes.some((route) => route.label === label)) {
            throw new CanonicalViewError(`${byId.get(edge.from)!.label} has two connections labelled ${label}`);
          }
          table.routes.push({ label, target });
        }
      } else if (!directs.some((direct) => direct.source === source && direct.target === target)) {
        directs.push({ source, target });
      }
    }
    for (const [source, table] of routed) {
      // A router whose connections carry no label yet chooses nothing: its
      // connections run as plain ones until they are labelled, and the
      // router waits on the canvas.
      if (!table.routes.length) routed.delete(source);
      table.routes.sort((a, b) => (a.label < b.label ? -1 : a.label > b.label ? 1 : 0));
    }
    const channels = [...(before?.channels ?? [])];
    for (const { router } of routed.values()) {
      const channel = routerChannel(router);
      if (channel && !channels.includes(channel)) channels.push(channel);
    }
    const runBy = triggers.find((trigger) => runsWorkflow(trigger.id) === workflowId);
    // The inspector edits the name on every step of the workflow alike.
    const named = members.find((member) => member.step?.workflow === workflowId);
    const edges = orderEdges(entry, directs, routed, before);
    // A step several connections lead to needs to say how it takes them;
    // unless it says otherwise, it collects them.
    const arrivals = new Map<string, number>();
    const arrive = (target: string | null) => { if (target) arrivals.set(target, (arrivals.get(target) ?? 0) + 1); };
    for (const edge of edges) {
      if (edge.kind === 'entry') edge.targets.forEach(arrive);
      else if (edge.kind === 'direct') arrive(edge.target);
      else edge.routes.forEach((route) => arrive(route.target));
    }
    for (const node of nodes) {
      if (!node.fan_in && (arrivals.get(node.id) ?? 0) > 1) node.fan_in = 'collect';
    }
    return {
      id: workflowId,
      name: named?.step?.workflowName ?? before?.name ?? runBy?.label ?? `${members[0]!.label} workflow`,
      description: named?.step?.workflowDescription ?? before?.description ?? '',
      nodes,
      edges,
      channels,
    };
  });
  return { workflows, entrypoints, saved, teams: planTeams(plane, baseline, id, save) };
}

/** A delegate or handoff connection from one agent to another: a team
 *  relationship. A router's labelled connection is a route instead. */
function teamRelationship(byId: Map<string, NodeSchema>, edge: EdgeSchema): boolean {
  const from = byId.get(edge.from);
  return from?.kind === 'agent' && !from.router && byId.get(edge.to)?.kind === 'agent'
    && (edge.channel === 'delegate' || edge.channel === 'handoff');
}

/** Read the teams off the plane. A team box leads to its coordinator; the
 *  members are the agents the coordinator reaches by delegate and handoff
 *  connections, and on from them. Members keep the ids, names and roles the
 *  file gave them. */
function planTeams(
  plane: WorkflowSchema,
  baseline: CanonicalAuthoringProject,
  id: IdFactory,
  save: (edge: { from: string; to: string }) => void,
): AuthoringTeam[] {
  const byId = new Map(plane.nodes.map((node) => [node.id, node]));
  const prior = new Map((baseline.teams ?? []).map((team) => [team.id, team]));
  const claimed = new Map<string, string>();
  return plane.nodes.flatMap((node): AuthoringTeam[] => {
    if (node.kind !== 'team') return [];
    const before = prior.get(node.id);
    const lead = plane.edges.find((edge) => edge.from === node.id && byId.get(edge.to)?.kind === 'agent');
    if (!lead) {
      throw new CanonicalViewError(`${node.label} has no coordinator yet: connect the team to the agent that leads it`);
    }
    save(lead);
    const agents = [lead.to];
    const relations: EdgeSchema[] = [];
    for (let at = 0; at < agents.length; at += 1) {
      for (const edge of plane.edges) {
        if (edge.from !== agents[at] || !teamRelationship(byId, edge)) continue;
        save(edge);
        relations.push(edge);
        if (!agents.includes(edge.to)) agents.push(edge.to);
      }
    }
    for (const agent of agents) {
      const other = claimed.get(agent);
      if (other) {
        throw new CanonicalViewError(`${byId.get(agent)?.label ?? agent} is in two teams; an agent can be in one team`);
      }
      claimed.set(agent, node.id);
    }
    const priorMembers = before?.members ?? [];
    const members = agents.map((agentId): AuthoringTeamMember => {
      const agent = byId.get(agentId)!;
      const known = agent.teamMember?.team === node.id ? agent.teamMember : undefined;
      return {
        id: known?.member ?? priorMembers.find((member) => member.agent_id === agentId)?.id ?? id(),
        name: known?.name ?? agent.label,
        agent_id: agentId,
        role: known?.role ?? (agentId === lead.to ? 'coordinator' : ''),
      };
    });
    const memberOf = (agentId: string) => members.find((member) => member.agent_id === agentId)!.id;
    const order = (memberId: string) => {
      const index = priorMembers.findIndex((member) => member.id === memberId);
      return index < 0 ? Infinity : index;
    };
    members.sort((a, b) => order(a.id) - order(b.id));
    const relationships: AuthoringTeamRelationship[] = relations.map((edge) => ({
      from: memberOf(edge.from), to: memberOf(edge.to),
      interaction: edge.channel === 'handoff' ? 'handoff' : 'delegate',
    }));
    const priorRelationships = before?.relationships ?? [];
    const rank = (relationship: AuthoringTeamRelationship) => {
      const index = priorRelationships.findIndex((candidate) =>
        candidate.from === relationship.from && candidate.to === relationship.to);
      return index < 0 ? Infinity : index;
    };
    relationships.sort((a, b) => rank(a) - rank(b));
    return [{
      id: node.id, name: node.label, description: node.description, coordinator: memberOf(lead.to),
      mode: node.mode, members, relationships, x: node.position[0], y: node.position[1],
    }];
  });
}

/** The workflow's connections in the order the file had them, so saving an
 *  unchanged workflow changes nothing; new ones follow. */
function orderEdges(
  entry: string[],
  directs: { source: string; target: string | null }[],
  routed: Map<string, { router: AuthoringWorkflowRouter; routes: AuthoringWorkflowRoute[] }>,
  before: AuthoringWorkflow | undefined,
): AuthoringWorkflowEdge[] {
  const out: AuthoringWorkflowEdge[] = [];
  const entryLeft = [...entry];
  const directKey = (source: string, target: string | null) => `${source}>${target ?? 'end'}`;
  const directLeft = new Map(directs.map((direct) => [directKey(direct.source, direct.target), direct]));
  const routedLeft = new Map(routed);
  for (const edge of before?.edges ?? []) {
    if (edge.kind === 'entry') {
      const kept = edge.targets.filter((target) => entryLeft.includes(target));
      for (const target of kept) entryLeft.splice(entryLeft.indexOf(target), 1);
      if (kept.length) out.push({ kind: 'entry', targets: kept });
    } else if (edge.kind === 'direct') {
      const direct = directLeft.get(directKey(edge.source, edge.target));
      if (direct) {
        out.push({ kind: 'direct', source: direct.source, target: direct.target });
        directLeft.delete(directKey(edge.source, edge.target));
      }
    } else {
      const table = routedLeft.get(edge.source);
      if (table) {
        out.push({ kind: 'conditional', source: edge.source, router: table.router, routes: table.routes });
        routedLeft.delete(edge.source);
      }
    }
  }
  if (entryLeft.length) {
    const first = out.find((edge): edge is Extract<AuthoringWorkflowEdge, { kind: 'entry' }> => edge.kind === 'entry');
    if (first) first.targets.push(...entryLeft);
    else out.unshift({ kind: 'entry', targets: entryLeft });
  }
  for (const direct of directLeft.values()) out.push({ kind: 'direct', ...direct });
  for (const [source, table] of routedLeft) {
    out.push({ kind: 'conditional', source, router: table.router, routes: table.routes });
  }
  return out;
}

function isCompositionKind(kind: AgentKind): boolean {
  return ['sequential', 'parallel', 'loop', 'conditional', 'llm_conditional'].includes(kind);
}

function assertConfigKeys(node: NodeSchema, allowed: string[]): void {
  const unknown = Object.keys(node.config ?? {}).find((key) => !allowed.includes(key));
  if (unknown) {
    throw new CanonicalViewError(
      `${unknown} on ${node.label} becomes canonical in a later sprint; clear it before saving`,
    );
  }
}

function commonProvider(authoring: CanonicalAuthoringProject): Provider {
  const providers = new Set(authoring.agents.map((agent) => agent.provider).filter((provider): provider is string => provider !== null));
  if (providers.size > 1) {
    throw new CanonicalViewError('the existing project toolbar supports one provider per Sprint 4 project');
  }
  const provider = providers.values().next().value ?? 'openai';
  if (provider !== 'gemini' && provider !== 'openai' && provider !== 'anthropic') {
    throw new CanonicalViewError(`provider ${provider} is not available in this Studio view`);
  }
  return provider;
}

function assertSupportedShell(project: Project): void {
  if (Object.keys(project.workflows).length !== 1 || !project.workflows.main) {
    throw new CanonicalViewError('multiple workflows become canonical in the workflow sprint');
  }
  if (project.team.coordinator || project.team.members.length !== 1 || project.team.edges.length || project.team.swarms.length) {
    throw new CanonicalViewError('team composition becomes canonical in the team sprint');
  }
  if (JSON.stringify(project.services) !== JSON.stringify(emptyServices)) {
    throw new CanonicalViewError('service bindings become canonical in a later sprint');
  }
  if (project.cases.length) throw new CanonicalViewError('evaluation cases become canonical in the evaluation sprint');
  const unsupported = project.workflows.main.nodes.find((node) =>
    !['start', 'end', 'trigger', 'agent', 'action', 'team'].includes(node.kind),
  );
  if (unsupported) throw new CanonicalViewError(`${unsupported.kind} nodes become canonical in a later sprint`);
  const action = project.workflows.main.nodes.find((node) => node.kind === 'action' && !stepKindOf(node.action));
  if (action?.kind === 'action') {
    throw new CanonicalViewError(`${action.label}: ${action.action} steps cannot be built by the native target yet`);
  }
}

function localAgent(component_id: string) {
  return { kind: 'agent' as const, component_id };
}

function isModelKind(kind: AgentKind): boolean {
  return kind === 'llm' || kind === 'code_act' || kind === 'llm_conditional';
}

function compositionEdges(agent: AuthoringAgent): { from: string; to: string; channel: string }[] {
  const assertAgent = (kind: string, componentId: string) => {
    if (kind !== 'agent') {
      throw new CanonicalViewError(`${agent.name} references a ${kind}; cross-kind runnable adapters enter a later sprint`);
    }
    return componentId;
  };
  if (agent.kind === 'sequential' || agent.kind === 'parallel' || agent.kind === 'loop') {
    return agent.members.map((member, index) => ({
      from: agent.id,
      to: assertAgent(member.kind, member.component_id),
      channel: `member:${index}`,
    }));
  }
  if (agent.kind === 'conditional') {
    return [
      ...(agent.if_true ? [{ from: agent.id, to: assertAgent(agent.if_true.kind, agent.if_true.component_id), channel: 'if_true' }] : []),
      ...(agent.if_false ? [{ from: agent.id, to: assertAgent(agent.if_false.kind, agent.if_false.component_id), channel: 'if_false' }] : []),
    ];
  }
  if (agent.kind === 'llm_conditional') {
    return [
      ...agent.routes.map((route) => ({
        from: agent.id,
        to: assertAgent(route.runnable.kind, route.runnable.component_id),
        channel: `route:${route.label}`,
      })),
      ...(agent.default_route ? [{
        from: agent.id,
        to: assertAgent(agent.default_route.kind, agent.default_route.component_id),
        channel: 'default',
      }] : []),
    ];
  }
  return [];
}

function optionalNumber(value: string | undefined): number | null {
  if (value === undefined || value.trim() === '') return null;
  const parsed = Number(value);
  if (!Number.isFinite(parsed)) throw new CanonicalViewError(`${value} is not a number`);
  return parsed;
}

function optionalInteger(value: string | undefined): number | null {
  const parsed = optionalNumber(value);
  if (parsed === null) return null;
  if (!Number.isSafeInteger(parsed) || parsed < 0) throw new CanonicalViewError(`${value} is not a valid token limit`);
  return parsed;
}

function uniqueKey(nodes: NodeSchema[], index: number): string {
  const base = slug(nodes[index]?.label ?? 'manual') || 'manual';
  const preceding = nodes.slice(0, index).map((node) => slug(node.label));
  const count = preceding.filter((key) => key === base).length;
  return count ? `${base}_${count + 1}` : base;
}

function slug(value: string): string {
  return value.toLowerCase().replace(/[^a-z0-9]+/g, '_').replace(/^_+|_+$/g, '');
}
