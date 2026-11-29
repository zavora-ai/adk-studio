import { describe, expect, it } from 'vitest';
import type { CanonicalAuthoringProject } from './generated/CanonicalAuthoringProject';
import type { AuthoringAgent } from './generated/AuthoringAgent';
import type { AuthoringWorkflowNode } from './generated/AuthoringWorkflowNode';
import { CanonicalViewError, authoringToProject, projectToAuthoring } from './canonicalView';
import { mutate } from './mutate';
import { wf } from './scope';

const authoring = (): CanonicalAuthoringProject => ({
  schema_version: '1.0',
  project_id: '00000000-0000-7000-8000-000000000001',
  name: 'Support',
  description: 'Triage project',
  agents: [{
    id: '00000000-0000-7000-8000-000000000002',
    name: 'Triage',
    description: 'Preserved canonical detail',
    kind: 'llm',
    provider: 'openai',
    model: 'gpt-5-mini',
    instruction: 'Classify safely.',
    temperature: 0.2,
    max_output_tokens: 512,
    members: [],
    shared_state: null,
    max_iterations: null,
    condition: null,
    if_true: null,
    if_false: null,
    routes: [],
    default_route: null,
    code_runtime: null,
    max_error_chars: null,
    toolsets: [], ask_before_tools: false, ask_toolsets: [],
    x: 410,
    y: 210,
  }],
  entrypoints: [{
    id: '00000000-0000-7000-8000-000000000003',
    activation_id: '00000000-0000-7000-8000-000000000004',
    key: 'chat',
    name: 'Chat',
    mode: 'conversation',
    agent_id: '00000000-0000-7000-8000-000000000002',
    workflow_id: null,
  }],
  toolsets: [],
  workflows: [],
  tests: [{
    id: '00000000-0000-7000-8000-000000000005',
    name: 'Chat tests',
    entrypoint_id: '00000000-0000-7000-8000-000000000003',
    cases: [{
      id: '00000000-0000-7000-8000-000000000006', name: 'Greets', input: 'hello',
      reply: 'Hello!', contains: ['Hello'], excludes: [], more_in_file: false,
    }],
  }],
});

describe('canonical Studio Next view projection', () => {
  it('round-trips executable fields and layout through the established canvas model', () => {
    const baseline = authoring();
    const view = authoringToProject(baseline);
    const agent = view.workflows.main!.nodes.find((node) => node.kind === 'agent')!;
    agent.label = 'Support triage';
    agent.position = [520, 280];
    if (agent.kind === 'agent') agent.instruction = 'Route safely.';
    const projected = projectToAuthoring(view, baseline);
    expect(projected.agents[0]).toEqual(expect.objectContaining({
      name: 'Support triage', instruction: 'Route safely.', x: 520, y: 280,
      description: 'Preserved canonical detail', temperature: 0.2, max_output_tokens: 512,
    }));
    expect(projected.entrypoints).toEqual(baseline.entrypoints);
  });

  it('fails closed when the canvas contains a capability this slice cannot preserve', () => {
    const baseline = authoring();
    const view = authoringToProject(baseline);
    const agent = view.workflows.main!.nodes.find((node) => node.kind === 'agent');
    if (agent?.kind === 'agent') agent.tools.push({ key: 'search', name: 'Search' });
    expect(() => projectToAuthoring(view, baseline)).toThrow(CanonicalViewError);
  });

  it('round-trips tool servers and which agents have them', () => {
    const baseline = authoring();
    const server = {
      id: '00000000-0000-7000-8000-0000000000a1', key: 'github', name: 'GitHub',
      command: 'npx', arguments: ['-y', '@modelcontextprotocol/server-github'],
      credentials: ['github_token'],
    };
    baseline.toolsets = [server];
    baseline.agents[0]!.toolsets = [server.id];

    const view = authoringToProject(baseline);
    expect(view.toolServers).toEqual([server]);
    const agent = view.workflows.main!.nodes.find((node) => node.kind === 'agent')!;
    expect(agent.kind === 'agent' && agent.toolServers).toEqual([server.id]);
    // Unedited, the view saves back exactly what was read.
    const saved = projectToAuthoring(view, baseline);
    expect(saved.toolsets).toEqual(baseline.toolsets);
    expect(saved.agents[0]!.toolsets).toEqual([server.id]);

    // A server the project no longer has is detached on save, and an agent
    // kind that does not call tools saves none.
    view.toolServers = [];
    expect(projectToAuthoring(view, baseline).agents[0]!.toolsets).toEqual([]);
    view.toolServers = [server];
    if (agent.kind === 'agent') { agent.agentKind = 'sequential'; agent.model = ''; agent.instruction = ''; }
    expect(projectToAuthoring(view, baseline).agents[0]!.toolsets).toEqual([]);
  });

  it('round-trips asking before tools, and only for agents that take tools', () => {
    const baseline = authoring();
    expect(projectToAuthoring(authoringToProject(baseline), baseline).agents[0]!.ask_before_tools).toBe(false);
    const asking = authoring();
    asking.agents[0]!.ask_before_tools = true;
    const view = authoringToProject(asking);
    const agent = view.workflows.main!.nodes.find((node) => node.kind === 'agent')!;
    expect(agent.kind === 'agent' && agent.askBeforeTools).toBe(true);
    expect(projectToAuthoring(view, asking).agents[0]!.ask_before_tools).toBe(true);
    // A router runs no tool loop, so the setting does not follow a change of kind.
    if (agent.kind === 'agent') agent.agentKind = 'sequential';
    expect(projectToAuthoring(view, asking).agents[0]!.ask_before_tools).toBe(false);
  });

  it('reads a project written before tool servers existed', () => {
    const old = authoring() as Partial<CanonicalAuthoringProject> & CanonicalAuthoringProject;
    delete (old as { toolsets?: unknown }).toolsets;
    delete (old.agents[0] as { toolsets?: unknown }).toolsets;
    const view = authoringToProject(old);
    expect(view.toolServers).toEqual([]);
    expect(projectToAuthoring(view, old).toolsets).toEqual([]);
  });

  it('says what to do about an attachment it cannot save', () => {
    const baseline = authoring();
    const view = authoringToProject(baseline);
    const agent = view.workflows.main!.nodes.find((node) => node.kind === 'agent');
    if (agent?.kind === 'agent') agent.tools.push({ key: 'search', name: 'Search' });
    expect(() => projectToAuthoring(view, baseline)).toThrow('give the agent a tool server');
  });

  it('round-trips an agent description edited through the existing Behaviour inspector', () => {
    const baseline = authoring();
    const view = authoringToProject(baseline);
    const agent = view.workflows.main!.nodes.find((node) => node.kind === 'agent')!;
    agent.config = { ...agent.config, description: 'Routes urgent support requests.' };
    expect(projectToAuthoring(view, baseline).agents[0]?.description)
      .toBe('Routes urgent support requests.');
  });

  it('fails closed instead of dropping future-only behavior fields', () => {
    const baseline = authoring();
    const view = authoringToProject(baseline);
    const agent = view.workflows.main!.nodes.find((node) => node.kind === 'agent')!;
    agent.config = { ...agent.config, retry_count: '3' };
    expect(() => projectToAuthoring(view, baseline)).toThrow(
      'retry_count on Triage becomes canonical in a later sprint',
    );
  });

  it('round-trips every composition agent kind and its stable member roles', () => {
    const ids = {
      llm: '00000000-0000-7000-8000-000000000011',
      code: '00000000-0000-7000-8000-000000000012',
      seq: '00000000-0000-7000-8000-000000000013',
      par: '00000000-0000-7000-8000-000000000014',
      loop: '00000000-0000-7000-8000-000000000015',
      cond: '00000000-0000-7000-8000-000000000016',
      router: '00000000-0000-7000-8000-000000000017',
    };
    const base = (id: string, name: string, kind: AuthoringAgent['kind']): AuthoringAgent => ({
      id, name, description: '', kind, provider: null, model: null, instruction: null,
      temperature: null, max_output_tokens: null, members: [], shared_state: null,
      max_iterations: null, condition: null, if_true: null, if_false: null, routes: [],
      default_route: null, code_runtime: null, max_error_chars: null, toolsets: [], ask_before_tools: false, ask_toolsets: [],
      // Distinct positions: nodes drawn on top of each other are moved apart.
      x: 800, y: 100 + 120 * Number(id.slice(-1)),
    });
    const ref = (component_id: string) => ({ kind: 'agent' as const, component_id });
    const llm = base(ids.llm, 'LLM', 'llm');
    Object.assign(llm, { provider: 'openai', model: 'gpt-5-mini', instruction: 'Reply.' });
    const code = base(ids.code, 'CodeAct', 'code_act');
    Object.assign(code, {
      provider: 'openai', model: 'gpt-5-mini', instruction: 'Code.',
      code_runtime: 'python', max_error_chars: 4096,
    });
    const seq = base(ids.seq, 'Sequence', 'sequential');
    seq.members = [ref(ids.llm), ref(ids.code)];
    const par = base(ids.par, 'Parallel', 'parallel');
    par.members = [ref(ids.llm), ref(ids.code)]; par.shared_state = 'merge';
    const loop = base(ids.loop, 'Loop', 'loop');
    loop.members = [ref(ids.llm)]; loop.max_iterations = 3;
    const cond = base(ids.cond, 'Conditional', 'conditional');
    cond.condition = 'state.enabled == true'; cond.if_true = ref(ids.llm); cond.if_false = ref(ids.code);
    const router = base(ids.router, 'Router', 'llm_conditional');
    Object.assign(router, { provider: 'openai', model: 'gpt-5-mini', instruction: 'Choose.' });
    router.routes = [{ label: 'answer', runnable: ref(ids.llm) }];
    router.default_route = ref(ids.code);
    const baseline: CanonicalAuthoringProject = {
      schema_version: '1.0', project_id: '00000000-0000-7000-8000-000000000010',
      name: 'Kinds', description: '', agents: [llm, code, seq, par, loop, cond, router],
      entrypoints: [{
        id: '00000000-0000-7000-8000-000000000018',
        activation_id: '00000000-0000-7000-8000-000000000019',
        key: 'run', name: 'Run', mode: 'single_turn', agent_id: ids.seq, workflow_id: null,
      }],
      toolsets: [],
      workflows: [],
      tests: null,
    };
    expect(projectToAuthoring(authoringToProject(baseline), baseline)).toEqual(baseline);
  });
});

describe('separate', () => {
  it('moves a node that would be drawn on top of another, and leaves the rest', async () => {
    const { separate } = await import('./canonicalView');
    const node = (id: string, position: [number, number]) =>
      ({ id, label: id, kind: 'agent', model: '', instruction: '', tools: [], ports: [], position }) as never;
    const nodes = [node('a', [400, 200]), node('b', [420, 210]), node('c', [900, 200])] as { id: string; position: [number, number] }[];
    separate(nodes as never);
    expect(nodes[0]!.position).toEqual([400, 200]);
    expect(nodes[1]!.position).toEqual([420, 320]);
    expect(nodes[2]!.position).toEqual([900, 200]);
  });
});

describe('tests travel with the project', () => {
  it('carries suites to the view and back, and leaves them alone when the host sent none', () => {
    const baseline = authoring();
    const view = authoringToProject(baseline);
    expect(view.tests).toEqual(baseline.tests);
    expect(projectToAuthoring(view, baseline).tests).toEqual(baseline.tests);

    const without = authoringToProject({ ...baseline, tests: null });
    expect(without.tests).toBeUndefined();
    expect(projectToAuthoring(without, baseline).tests).toBeNull();
  });
});

describe('positions are stable', () => {
  it('does not move an agent because its trigger sits close to it', () => {
    const baseline = authoring();
    baseline.agents[0]!.x = 300;
    baseline.agents[0]!.y = 180;
    const once = projectToAuthoring(authoringToProject(baseline), baseline);
    const twice = projectToAuthoring(authoringToProject(once), once);
    expect([once.agents[0]!.x, once.agents[0]!.y]).toEqual([300, 180]);
    expect([twice.agents[0]!.x, twice.agents[0]!.y]).toEqual([300, 180]);
  });
});

const authoringWithTools = (): CanonicalAuthoringProject => {
  const base = authoring();
  base.toolsets = [{
    id: 'remote-1', key: 'crm', name: 'CRM', command: '', arguments: [], credentials: [],
    url: 'https://mcp.example.com/v1',
    headers: [{ name: 'Authorization', credential: 'crm_token', prefix: 'Bearer ' }],
  }];
  base.agents[0]!.toolsets = ['remote-1'];
  base.agents[0]!.ask_toolsets = [{ toolset_id: 'remote-1', tools: ['create_issue'] }];
  return base;
};

describe('remote tool servers and per-server approvals in the view', () => {
  it('round-trip between the file contract and the canvas', () => {
    const baseline = authoringWithTools();
    const view = authoringToProject(baseline);
    const agent = view.workflows.main!.nodes.find((node) => node.id === baseline.agents[0]!.id)!;
    expect(agent.kind === 'agent' && agent.askServers).toEqual([{ serverId: 'remote-1', tools: ['create_issue'] }]);
    expect(view.toolServers![0]).toMatchObject({ url: 'https://mcp.example.com/v1', command: '' });
    const back = projectToAuthoring(view, baseline);
    expect(back.toolsets[0]).toEqual(baseline.toolsets[0]);
    expect(back.agents[0]!.ask_toolsets).toEqual([{ toolset_id: 'remote-1', tools: ['create_issue'] }]);
  });

  it('round-trips a built-in drawing toolset', () => {
    const baseline = authoring();
    baseline.toolsets = [{
      id: 'draw-1', key: 'draw', name: 'Draws forms and cards', command: '', arguments: [], credentials: [],
      builtin: 'adk_surface_genui_forms',
    }];
    baseline.agents[0]!.toolsets = ['draw-1'];
    const view = authoringToProject(baseline);
    expect(view.toolServers![0]).toMatchObject({ builtin: 'adk_surface_genui_forms', command: '' });
    expect(view.toolServers![0]).not.toHaveProperty('url');
    const back = projectToAuthoring(view, baseline);
    expect(back.toolsets[0]).toEqual(baseline.toolsets[0]);
    expect(back.agents[0]!.toolsets).toEqual(['draw-1']);
  });

  it('drops an approval for a server the agent no longer has', () => {
    const baseline = authoringWithTools();
    const view = authoringToProject(baseline);
    const agent = view.workflows.main!.nodes.find((node) => node.id === baseline.agents[0]!.id)!;
    if (agent.kind === 'agent') agent.toolServers = [];
    expect(projectToAuthoring(view, baseline).agents[0]!.ask_toolsets).toEqual([]);
  });
});

describe('workflows on the canvas', () => {
  const ids = {
    triage: '00000000-0000-7000-8000-000000000a01',
    billing: '00000000-0000-7000-8000-000000000a02',
    support: '00000000-0000-7000-8000-000000000a03',
    flow: '00000000-0000-7000-8000-000000000a10',
    entry: '00000000-0000-7000-8000-000000000a20',
    step: (n: number) => `00000000-0000-7000-8000-000000000b${String(n).padStart(2, '0')}`,
  };
  const agent = (id: string, name: string, x: number, y: number): AuthoringAgent => ({
    ...authoring().agents[0]!, id, name, description: '', temperature: null, max_output_tokens: null, x, y,
  });
  const step = (
    n: number, key: string, kind: AuthoringWorkflowNode['kind'], x: number, y: number,
    extra: Partial<AuthoringWorkflowNode> = {},
  ): AuthoringWorkflowNode => ({
    id: ids.step(n), key, name: key, kind, agent_id: null, values: {}, fan_in: null, x, y, ...extra,
  });

  /** Every step kind the editor writes, every connection kind and every
   *  router kind, run by an entrypoint. */
  const routed = (): CanonicalAuthoringProject => ({
    ...authoring(),
    agents: [
      agent(ids.triage, 'Triage', 400, 100),
      agent(ids.billing, 'Billing', 1000, 100),
      agent(ids.support, 'Support', 1000, 300),
    ],
    entrypoints: [{
      id: ids.entry, activation_id: '00000000-0000-7000-8000-000000000a21', key: 'triage', name: 'Triage',
      mode: 'conversation', agent_id: null, workflow_id: ids.flow,
    }],
    tests: null,
    workflows: [{
      id: ids.flow, name: 'Support triage', description: 'Send a request to its desk.',
      nodes: [
        step(1, 'triage', 'agent', 400, 100, { name: 'Triage', agent_id: ids.triage }),
        step(2, 'route', 'passthrough', 700, 100),
        // Two routes lead here, so it says how it takes them.
        step(3, 'billing', 'agent', 1000, 100, { name: 'Billing', agent_id: ids.billing, fan_in: 'first' }),
        step(4, 'support', 'agent', 1000, 300, { name: 'Support', agent_id: ids.support }),
        step(5, 'intake', 'trigger', 400, 500, { values: { mode: 'manual' } }),
        step(6, 'stamp', 'set', 700, 500, { values: { values: 'desk=triage', retries: 2, strict: true } }),
        step(7, 'reshape', 'transform', 1000, 500, { values: { transform_type: 'template' } }),
        step(8, 'branch', 'switch', 1300, 500, { values: { field: 'desk', output_port: 'repeat' } }),
        step(9, 'repeat', 'loop', 400, 800, { values: { mode: 'times', count: '3' }, fan_in: 'collect' }),
        step(10, 'join', 'merge', 700, 800, { values: { strategy: 'all' } }),
        step(11, 'pause', 'wait', 1000, 800, { values: { mode: 'fixed', duration: '1', unit: 'seconds' } }),
      ],
      edges: [
        { kind: 'entry', targets: [ids.step(1)] },
        { kind: 'direct', source: ids.step(1), target: ids.step(2) },
        {
          kind: 'conditional', source: ids.step(2),
          router: { kind: 'state_field', field: 'triage' },
          routes: [
            { label: 'billing', target: ids.step(3) },
            { label: 'default', target: ids.step(4) },
            { label: 'invoice', target: ids.step(3) },
            { label: 'spam', target: null },
          ],
        },
        { kind: 'direct', source: ids.step(3), target: null },
        { kind: 'direct', source: ids.step(4), target: ids.step(5) },
        { kind: 'direct', source: ids.step(5), target: ids.step(6) },
        {
          kind: 'conditional', source: ids.step(6), router: { kind: 'boolean_field', field: 'ready' },
          routes: [{ label: 'false', target: null }, { label: 'true', target: ids.step(7) }],
        },
        {
          kind: 'conditional', source: ids.step(7), router: { kind: 'error_presence' },
          routes: [{ label: 'false', target: ids.step(8) }, { label: 'true', target: null }],
        },
        { kind: 'direct', source: ids.step(8), target: ids.step(9) },
        {
          kind: 'conditional', source: ids.step(9), router: { kind: 'maximum_iterations', maximum: 3 },
          routes: [{ label: 'continue', target: ids.step(9) }, { label: 'done', target: ids.step(10) }],
        },
        { kind: 'direct', source: ids.step(10), target: ids.step(11) },
        { kind: 'direct', source: ids.step(11), target: null },
      ],
      channels: ['error', 'iteration', 'ready', 'triage'],
    }],
  });

  it('round-trips every step kind, connection and router through the plane', () => {
    const baseline = routed();
    const view = authoringToProject(baseline);
    expect(projectToAuthoring(view, baseline)).toEqual(baseline);
  });

  it('draws an agent step as its agent and every other step as an action node', () => {
    const view = authoringToProject(routed());
    const nodes = view.workflows.main!.nodes;
    const triage = nodes.find((node) => node.id === ids.triage)!;
    expect(triage.step).toEqual({
      workflow: ids.flow, workflowName: 'Support triage', workflowDescription: 'Send a request to its desk.',
      node: ids.step(1), key: 'triage', name: 'Triage',
    });
    const route = nodes.find((node) => node.id === ids.step(2))!;
    expect(route).toEqual(expect.objectContaining({ kind: 'action', action: 'router', router: { kind: 'state_field', field: 'triage' } }));
    const stamp = nodes.find((node) => node.id === ids.step(6))!;
    expect(stamp).toEqual(expect.objectContaining({
      kind: 'action', action: 'set', config: { values: 'desk=triage', retries: '2', strict: 'true' },
    }));
    for (const kind of ['trigger', 'set', 'transform', 'switch', 'loop', 'merge', 'wait', 'router']) {
      expect(nodes.some((node) => node.kind === 'action' && node.action === kind), kind).toBe(true);
    }
    const edges = view.workflows.main!.edges;
    // Two routes to one desk share a connection, labelled with both.
    expect(edges).toContainEqual({ from: ids.step(2), to: ids.billing, channel: 'billing, invoice' });
    expect(edges).toContainEqual({ from: ids.step(2), to: 'end', channel: 'spam' });
    expect(edges).toContainEqual({ from: ids.entry, to: ids.triage, channel: 'input' });
    expect(edges).toContainEqual({ from: ids.billing, to: 'end', channel: '' });
  });

  it('keeps a value the file held as JSON while its text is unchanged, and drops a cleared field', () => {
    const baseline = routed();
    const view = authoringToProject(baseline);
    const stamp = view.workflows.main!.nodes.find((node) => node.id === ids.step(6))!;
    stamp.config = { ...stamp.config, retries: '3', strict: '' };
    const saved = projectToAuthoring(view, baseline).workflows[0]!.nodes.find((node) => node.id === ids.step(6))!;
    expect(saved.values).toEqual({ values: 'desk=triage', retries: '3' });
  });

  it('starts a workflow nothing runs at START', () => {
    const baseline = routed();
    baseline.entrypoints = [];
    const view = authoringToProject(baseline);
    expect(view.workflows.main!.edges).toContainEqual({ from: 'start', to: ids.triage, channel: '' });
    expect(projectToAuthoring(view, baseline)).toEqual(baseline);
  });

  it('builds a routed workflow from the palette and saves it', () => {
    const baseline = authoring();
    let view = authoringToProject(baseline);
    const triage = baseline.agents[0]!.id;
    const drop = (key: string, name: string, x: number, y: number) => {
      const dropped = mutate.applyDrop(view, wf('main'), key, name, { on: 'canvas' }, { x, y });
      view = dropped.project;
      return dropped.select!;
    };
    const router = drop('router', 'Route', 700, 210);
    const billing = drop('llm', 'Billing', 1000, 100);
    const support = drop('llm', 'Support', 1000, 330);
    for (const [from, to] of [[triage, router], [router, billing], [router, support], [billing, 'end'], [support, 'end']] as const) {
      view = mutate.connect(view, wf('main'), from, to).project;
    }
    // The agent still has the wire to END drawn while an entrypoint ran it
    // alone; now that it leads to the router, that wire is not a way out.
    expect(view.workflows.main!.edges).toContainEqual({ from: triage, to: 'end', channel: 'output' });
    const label = (to: string) => view.workflows.main!.edges.find((edge) => edge.from === router && edge.to === to)!;
    // A connection leaving a router is named after where it goes.
    expect(label(billing).channel).toBe('billing');
    expect(label(support).channel).toBe('support');
    label(support).channel = 'default';
    const routerNode = view.workflows.main!.nodes.find((node) => node.id === router)!;
    // Wiring the triage agent into the router made it read the agent's reply.
    expect(routerNode.router).toEqual({ kind: 'state_field', field: 'triage' });

    let n = 0;
    const saved = projectToAuthoring(view, baseline, () => `00000000-0000-7000-8000-00000000c${String(++n).padStart(3, '0')}`);
    expect(saved.workflows).toHaveLength(1);
    const flow = saved.workflows[0]!;
    expect(saved.entrypoints[0]).toEqual(expect.objectContaining({ agent_id: null, workflow_id: flow.id }));
    expect(flow.name).toBe('Chat');
    expect(flow.channels).toEqual(['triage']);
    const key = (id: string | null) => flow.nodes.find((node) => node.id === id)?.key ?? 'end';
    expect(flow.nodes.map((node) => [node.key, node.kind])).toEqual([
      ['triage', 'agent'], ['route', 'passthrough'], ['billing', 'agent'], ['support', 'agent'],
    ]);
    const described = flow.edges.map((edge) => edge.kind === 'entry'
      ? `start -> ${edge.targets.map(key).join(',')}`
      : edge.kind === 'direct'
        ? `${key(edge.source)} -> ${key(edge.target)}`
        : `${key(edge.source)} by ${edge.router.kind}: ${edge.routes.map((route) => `${route.label}=${key(route.target)}`).join(' ')}`);
    expect(described).toEqual([
      'start -> triage',
      'triage -> route',
      'billing -> end',
      'support -> end',
      'route by state_field: billing=billing default=support',
    ]);

    // Saved and read back, the plane is the same workflow.
    const again = authoringToProject(saved);
    expect(projectToAuthoring(again, saved)).toEqual(saved);
  });

  it('keeps a router whose connections are not labelled yet, reading the agent before it', () => {
    const baseline = routed();
    const flow = baseline.workflows[0]!;
    // The router's routes become plain connections: every one runs.
    flow.edges[2] = { kind: 'direct', source: ids.step(2), target: ids.step(3) };
    flow.edges.splice(3, 0, { kind: 'direct', source: ids.step(2), target: ids.step(4) });
    const view = authoringToProject(baseline);
    const route = view.workflows.main!.nodes.find((node) => node.id === ids.step(2))!;
    expect(route.router).toEqual({ kind: 'state_field', field: 'triage' });
    expect(projectToAuthoring(view, baseline)).toEqual(baseline);
  });

  it('gives a step several connections lead to a way to take them, and keeps the one chosen', () => {
    const baseline = routed();
    const view = authoringToProject(baseline);
    const billing = view.workflows.main!.nodes.find((node) => node.id === ids.billing)!;
    expect(billing.fanIn).toBe('first');
    // Support is reached a second way: from the join at the end.
    view.workflows.main!.edges.push({ from: ids.step(10), to: ids.support, channel: '' });
    const saved = projectToAuthoring(view, baseline);
    const node = (key: string) => saved.workflows[0]!.nodes.find((candidate) => candidate.key === key)!;
    expect(node('support').fan_in).toBe('collect');
    expect(node('billing').fan_in).toBe('first');
    // A step one connection leads to needs none.
    expect(node('reshape').fan_in).toBeNull();
  });

  it('edits a workflow\'s name and description through any of its steps', () => {
    const baseline = routed();
    const view = authoringToProject(baseline);
    for (const node of view.workflows.main!.nodes) {
      if (node.step) node.step = { ...node.step, workflowName: 'Desk triage', workflowDescription: 'Who takes it.' };
    }
    const saved = projectToAuthoring(view, baseline);
    expect(saved.workflows[0]).toEqual(expect.objectContaining({ name: 'Desk triage', description: 'Who takes it.' }));
  });

  it('refuses what it cannot draw or save, saying what', () => {
    const twice = routed();
    twice.workflows[0]!.nodes.push(step(12, 'again', 'agent', 1300, 100, { agent_id: ids.triage }));
    expect(() => authoringToProject(twice)).toThrow(/two workflow steps/);

    const baseline = routed();
    const view = authoringToProject(baseline);
    view.workflows.main!.nodes.push({
      id: 'http-step', label: 'Call', kind: 'action', action: 'http', ports: [], config: {}, position: [1300, 800],
    });
    expect(() => projectToAuthoring(view, baseline)).toThrow(/http steps cannot be built/);
  });

  it('keeps an agent entrypoint as one when its agent is wired into nothing', () => {
    const baseline = authoring();
    const view = authoringToProject(baseline);
    const saved = projectToAuthoring(view, baseline);
    expect(saved.workflows).toEqual([]);
    expect(saved.entrypoints[0]).toEqual(expect.objectContaining({ agent_id: baseline.agents[0]!.id, workflow_id: null }));
  });
});

describe('teams on the canvas', () => {
  const ids = {
    lead: '00000000-0000-7000-8000-000000000d01',
    billing: '00000000-0000-7000-8000-000000000d02',
    support: '00000000-0000-7000-8000-000000000d03',
    team: '00000000-0000-7000-8000-000000000d10',
    member: (n: number) => `00000000-0000-7000-8000-000000000e${String(n).padStart(2, '0')}`,
  };
  const agent = (id: string, name: string, x: number, y: number): AuthoringAgent => ({
    ...authoring().agents[0]!, id, name, description: `${name} desk`, temperature: null, max_output_tokens: null, x, y,
  });
  const desk = (): CanonicalAuthoringProject => ({
    ...authoring(),
    agents: [agent(ids.lead, 'Lead', 500, 200), agent(ids.billing, 'Billing', 850, 100), agent(ids.support, 'Support', 850, 320)],
    entrypoints: [{
      id: '00000000-0000-7000-8000-000000000d20', activation_id: '00000000-0000-7000-8000-000000000d21',
      key: 'desk', name: 'Desk', mode: 'conversation', agent_id: null, workflow_id: null, team_id: ids.team,
    }],
    tests: null,
    teams: [{
      id: ids.team, name: 'Support desk', description: 'Answers billing and support questions.',
      coordinator: ids.member(1), mode: 'hybrid',
      members: [
        { id: ids.member(1), name: 'Lead', agent_id: ids.lead, role: 'coordinator' },
        { id: ids.member(2), name: 'Billing', agent_id: ids.billing, role: 'billing specialist' },
        { id: ids.member(3), name: 'Support', agent_id: ids.support, role: 'support specialist' },
      ],
      relationships: [
        { from: ids.member(1), to: ids.member(2), interaction: 'delegate' },
        { from: ids.member(1), to: ids.member(3), interaction: 'handoff' },
      ],
      x: 250, y: 200,
    }],
  });

  it('round-trips a supervisor team, its members, relationships and entrypoint', () => {
    const baseline = desk();
    const view = authoringToProject(baseline);
    const plane = view.workflows.main!;
    expect(plane.nodes.find((node) => node.id === ids.team)).toEqual(expect.objectContaining({
      kind: 'team', label: 'Support desk', mode: 'hybrid', position: [250, 200],
    }));
    expect(plane.edges).toContainEqual({ from: ids.team, to: ids.lead, channel: 'coordinator' });
    expect(plane.edges).toContainEqual({ from: ids.lead, to: ids.billing, channel: 'delegate' });
    expect(plane.edges).toContainEqual({ from: ids.lead, to: ids.support, channel: 'handoff' });
    expect(plane.edges).toContainEqual({ from: '00000000-0000-7000-8000-000000000d20', to: ids.team, channel: 'input' });
    expect(projectToAuthoring(view, baseline)).toEqual(baseline);
  });

  it('builds a team from the palette: its lead, then each member', () => {
    const baseline = desk();
    const { team_id: _team, ...entry } = baseline.entrypoints[0]!;
    const start = authoringToProject({ ...baseline, teams: [], entrypoints: [{ ...entry, agent_id: ids.lead }] });
    let view = start;
    for (const node of view.workflows.main!.nodes) delete node.teamMember;
    const dropped = mutate.applyDrop(view, wf('main'), 'team', 'Front desk', { on: 'canvas' }, { x: 200, y: 420 });
    view = dropped.project;
    const team = dropped.select!;
    view = mutate.connect(view, wf('main'), team, ids.lead).project;
    view = mutate.connect(view, wf('main'), team, ids.billing).project;
    view = mutate.connect(view, wf('main'), team, ids.support).project;
    // The entrypoint now runs the team.
    const trigger = '00000000-0000-7000-8000-000000000d20';
    view = mutate.connect(view, wf('main'), trigger, team).project;
    expect(view.workflows.main!.edges.filter((edge) => edge.from === trigger)).toEqual([{ from: trigger, to: team, channel: 'input' }]);
    let n = 0;
    const saved = projectToAuthoring(view, baseline, () => `00000000-0000-7000-8000-00000000f${String(++n).padStart(3, '0')}`);
    expect(saved.entrypoints[0]).toEqual(expect.objectContaining({ agent_id: null, team_id: team }));
    expect(saved.workflows).toEqual([]);
    const made = saved.teams![0]!;
    expect(made).toEqual(expect.objectContaining({ id: team, name: 'Front desk', mode: 'delegate' }));
    const name = (member: string) => made.members.find((candidate) => candidate.id === member)?.name;
    expect(name(made.coordinator)).toBe('Lead');
    expect(made.relationships.map((edge) => `${name(edge.from)} ${edge.interaction} ${name(edge.to)}`))
      .toEqual(['Lead delegate Billing', 'Lead delegate Support']);
    // Saved and read back, the plane is the same team.
    expect(projectToAuthoring(authoringToProject(saved), saved)).toEqual(saved);
  });

  it('refuses an agent in two teams', () => {
    const twice = desk();
    twice.teams!.push({ ...twice.teams![0]!, id: '00000000-0000-7000-8000-000000000d11' });
    expect(() => authoringToProject(twice)).toThrow(/two teams/);
  });
});
