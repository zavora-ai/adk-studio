import { describe, expect, it, vi } from 'vitest';
import {
  GENUI_FORMS, SERVER_PRESETS, addServer, credentialSlot, credentialVariable, draws, firstSentence, joinArguments,
  isRemote, probeServer, probeSummary, remoteUrlProblem, removeServer, serverApproval, serverKey,
  serverUsers, setAskServer, setAskServerTools, setAttached, setHeaders, splitArguments,
  setDraws, splitCommandLine, updateServer, WEB_SEARCH, searches, setSearches,
} from './toolServerModel';
import type { Project } from './types';
import { planeContents } from './boxes';

function project(): Project {
  const agent = (id: string, label: string) => ({
    id, label, kind: 'agent' as const, agentKind: 'llm' as const, model: 'm', instruction: 'i',
    tools: [], ports: [], position: [0, 0] as [number, number],
  });
  return {
    id: 'p', version: '3.0', name: 'P', description: '', runtime: 'managed', provider: 'anthropic',
    team: {
      label: 'P', coordinator: null, members: [], edges: [], swarms: [],
      execution: 'sequential', max_depth: 2, shared_guardrails: false,
    },
    workflows: {
      main: {
        label: 'w', description: '', channels: [], edges: [],
        nodes: [agent('a1', 'Triage'), agent('a2', 'Refunds')],
      },
    },
    services: { artifact: 'none', rag: null, memory: 'none', telemetry: null },
    cases: [],
  };
}

const preset = (key: string) => SERVER_PRESETS.find((candidate) => candidate.key === key)!;
const toolsOf = (p: Project, id: string) => {
  const node = p.workflows.main!.nodes.find((candidate) => candidate.id === id)!;
  return node.kind === 'agent' ? node.toolServers ?? [] : [];
};

describe('arguments as one line', () => {
  it('splits on spaces and keeps quoted text together', () => {
    expect(splitArguments('-y @scope/server  .')).toEqual(['-y', '@scope/server', '.']);
    expect(splitArguments(`--root "/Users/me/My Files" --name 'two words'`))
      .toEqual(['--root', '/Users/me/My Files', '--name', 'two words']);
    expect(splitArguments('--empty ""')).toEqual(['--empty', '']);
    expect(splitArguments('   ')).toEqual([]);
  });

  it('joins so that splitting gives the same arguments back', () => {
    for (const args of [
      ['-y', '@scope/server', '.'],
      ['--root', '/Users/me/My Files'],
      ['--say', 'a "quoted" word'],
      ['--empty', ''],
      ['C:\\tools\\server.exe'],
    ]) {
      expect(splitArguments(joinArguments(args))).toEqual(args);
    }
  });

  it('moves the rest of a pasted command line into the arguments', () => {
    expect(splitCommandLine('npx -y @acme/server')).toEqual({ command: 'npx', extra: ['-y', '@acme/server'] });
    expect(splitCommandLine('  uvx  ')).toEqual({ command: 'uvx', extra: [] });
    // A path may contain spaces, so it is never split.
    expect(splitCommandLine('/Applications/My Tools/server --flag'))
      .toEqual({ command: '/Applications/My Tools/server --flag', extra: [] });
  });
});

describe('keys and credential names', () => {
  it('makes a valid key that is unique in the project', () => {
    expect(serverKey('GitHub', [])).toBe('github');
    expect(serverKey('GitHub', ['github'])).toBe('github_2');
    expect(serverKey('GitHub', ['github', 'github_2'])).toBe('github_3');
    expect(serverKey('2nd server!', [])).toBe('tools_2nd_server');
    expect(serverKey('   ', [])).toBe('tools');
    expect(serverKey('x'.repeat(80), [])).toHaveLength(48);
  });

  it('names a slot from the variable a server reads, and back', () => {
    expect(credentialSlot('GITHUB_TOKEN')).toBe('github_token');
    expect(credentialSlot(' github token ')).toBe('github_token');
    expect(credentialSlot('123')).toBe('');
    expect(credentialSlot('')).toBe('');
    expect(credentialVariable('github_token')).toBe('GITHUB_TOKEN');
    expect(credentialVariable('orders-key')).toBe('ORDERS_KEY');
  });
});

describe('editing the project', () => {
  it('adds a server to the project and gives it to the agent that asked', () => {
    const { project: next, serverId } = addServer(project(), 'a1', preset('github'), () => 's1');
    expect(serverId).toBe('s1');
    expect(next.toolServers).toEqual([{
      id: 's1', key: 'github', name: 'GitHub', command: 'npx',
      arguments: ['-y', '@modelcontextprotocol/server-github'],
      credentials: ['github_personal_access_token'],
    }]);
    expect(toolsOf(next, 'a1')).toEqual(['s1']);
    expect(toolsOf(next, 'a2')).toEqual([]);
  });

  it('keeps names and keys apart when the same kind is added twice', () => {
    const first = addServer(project(), 'a1', preset('files'), () => 's1').project;
    const second = addServer(first, 'a1', preset('files'), () => 's2').project;
    expect(second.toolServers!.map((server) => [server.name, server.key]))
      .toEqual([['Files', 'files'], ['Files 2', 'files_2']]);
    const custom = addServer(second, 'a2', preset('custom'), () => 's3').project;
    expect(custom.toolServers![2]).toMatchObject({ name: 'Tool server', key: 'tools', command: '' });
  });

  it('shares one server between agents and says who else uses it', () => {
    let next = addServer(project(), 'a1', preset('fetch'), () => 's1').project;
    next = setAttached(next, 'a2', 's1', true);
    next = setAttached(next, 'a2', 's1', true);
    expect(toolsOf(next, 'a2')).toEqual(['s1']);
    expect(serverUsers(next, 's1')).toEqual(['Triage', 'Refunds']);
    next = setAttached(next, 'a1', 's1', false);
    expect(serverUsers(next, 's1')).toEqual(['Refunds']);
    expect(next.toolServers).toHaveLength(1);
  });

  it('renames without changing the key, and removes from every agent', () => {
    let next = addServer(project(), 'a1', preset('fetch'), () => 's1').project;
    next = setAttached(next, 'a2', 's1', true);
    next = updateServer(next, 's1', { name: 'Web', arguments: ['mcp-server-fetch', '--ignore-robots-txt'] });
    expect(next.toolServers![0]).toMatchObject({ name: 'Web', key: 'fetch' });
    next = removeServer(next, 's1');
    expect(next.toolServers).toEqual([]);
    expect(toolsOf(next, 'a1')).toEqual([]);
    expect(toolsOf(next, 'a2')).toEqual([]);
  });

  it('never changes the project it was given', () => {
    const before = project();
    const snapshot = JSON.stringify(before);
    addServer(before, 'a1', preset('files'), () => 's1');
    expect(JSON.stringify(before)).toBe(snapshot);
  });
});

describe('testing a server', () => {
  const server = { command: 'npx', arguments: ['-y', 'x'], credentials: ['token'] };
  const respond = (status: number, body: unknown) =>
    vi.fn(async () => new Response(JSON.stringify(body), { status })) as unknown as typeof fetch;

  it('asks the host with what a run would start', async () => {
    const fetcher = respond(200, { ok: true, server: 'x 1.0', tools: [], missing_credentials: [], elapsed_ms: 5 });
    const answer = await probeServer(server, fetcher);
    expect(answer.ok).toBe(true);
    const [url, init] = (fetcher as unknown as ReturnType<typeof vi.fn>).mock.calls[0]!;
    expect(url).toBe('/api/v1/studio/toolsets/probe');
    expect(JSON.parse((init as RequestInit).body as string)).toEqual(server);
  });

  it('turns every way of not getting an answer into a sentence', async () => {
    expect(await probeServer(server, respond(404, {}))).toMatchObject({ ok: false, code: 'probe_unavailable' });
    expect(await probeServer(server, respond(500, {}))).toMatchObject({ ok: false, code: 'probe_failed' });
    const down = vi.fn(async () => { throw new Error('offline'); }) as unknown as typeof fetch;
    expect(await probeServer(server, down)).toMatchObject({ ok: false, code: 'probe_unreachable' });
  });

  it('summarises what came back', () => {
    const tools = [{ name: 'a', description: '' }, { name: 'b', description: '' }];
    expect(probeSummary({ ok: true, server: 'files 1.2', tools, missing_credentials: [], elapsed_ms: 1 }))
      .toBe('2 tools from files 1.2');
    expect(probeSummary({ ok: true, server: null, tools: tools.slice(0, 1), missing_credentials: [], elapsed_ms: 1 }))
      .toBe('1 tool');
    expect(probeSummary({ ok: true, server: null, tools: [], missing_credentials: [], elapsed_ms: 1 }))
      .toBe('The server started but offers no tools.');
    expect(probeSummary({ ok: false, code: 'x', error: '`npx` could not be started.' }))
      .toBe('`npx` could not be started.');
    expect(firstSentence('Read a file. Returns its text.\nMore.')).toBe('Read a file.');
    expect(firstSentence('No full stop')).toBe('No full stop');
  });
});

describe('remote servers', () => {
  it('adds a remote server with an address and no command', () => {
    const { project: next, serverId } = addServer(project(), 'a1', preset('remote'), () => 'r1');
    const server = next.toolServers!.find((candidate) => candidate.id === serverId)!;
    expect(isRemote(server)).toBe(true);
    expect(server).toMatchObject({ key: 'remote', command: '', url: '', headers: [] });
    expect(isRemote({})).toBe(false);
  });

  it('says what is wrong with an address before the check does', () => {
    expect(remoteUrlProblem('')).toContain('Enter the server');
    expect(remoteUrlProblem('mcp.example.com')).toContain('http or https');
    expect(remoteUrlProblem('ftp://mcp.example.com')).toContain('http or https');
    expect(remoteUrlProblem('https://me:pw@mcp.example.com')).toContain('holds a secret');
    expect(remoteUrlProblem('https://mcp.example.com/v1?api_key=abc')).toContain('holds a secret');
    expect(remoteUrlProblem('http://mcp.example.com/v1')).toContain('unencrypted');
    expect(remoteUrlProblem('http://127.0.0.1:8798/mcp')).toBeNull();
    expect(remoteUrlProblem('http://localhost:9/mcp')).toBeNull();
    expect(remoteUrlProblem('https://mcp.example.com/mcp')).toBeNull();
  });

  it('asks the host to connect instead of to start a program', async () => {
    const answer = { ok: true, server: null, tools: [], missing_credentials: [], elapsed_ms: 1 };
    const fetcher = vi.fn(async () => new Response(JSON.stringify(answer))) as unknown as typeof fetch;
    const headers = [{ name: 'Authorization', credential: 'crm_token', prefix: 'Bearer ' }];
    await probeServer({ command: '', arguments: [], credentials: [], url: 'https://mcp.example.com/v1', headers }, fetcher);
    const [, init] = (fetcher as unknown as ReturnType<typeof vi.fn>).mock.calls[0]!;
    expect(JSON.parse((init as RequestInit).body as string)).toEqual({ url: 'https://mcp.example.com/v1', headers });
  });

  it('keeps one header per name', () => {
    const { project: added, serverId } = addServer(project(), 'a1', preset('remote'), () => 'r1');
    const next = setHeaders(added, serverId, [{ name: 'Authorization', credential: 'crm_token', prefix: 'Bearer ' }]);
    expect(next.toolServers![0]!.headers).toEqual([{ name: 'Authorization', credential: 'crm_token', prefix: 'Bearer ' }]);
  });
});

describe('asking before one server', () => {
  const askOf = (p: Project, id: string) => {
    const node = p.workflows.main!.nodes.find((candidate) => candidate.id === id)!;
    return node.kind === 'agent' ? node.askServers ?? [] : [];
  };

  it('asks before every tool of a server, and stops asking', () => {
    const { project: added, serverId } = addServer(project(), 'a1', preset('files'), () => 's1');
    const asking = setAskServer(added, 'a1', serverId, true);
    expect(askOf(asking, 'a1')).toEqual([{ serverId: 's1', tools: [] }]);
    expect(serverApproval({ askServers: askOf(asking, 'a1') }, 's1')).toEqual({ serverId: 's1', tools: [] });
    expect(askOf(asking, 'a2')).toEqual([]);
    expect(askOf(setAskServer(asking, 'a1', serverId, false), 'a1')).toEqual([]);
  });

  it('narrows to named tools, and all of them is stored as every tool', () => {
    const { project: added, serverId } = addServer(project(), 'a1', preset('files'), () => 's1');
    const listed = ['read_file', 'write_file', 'list_directory'];
    const some = setAskServerTools(added, 'a1', serverId, ['write_file'], listed);
    expect(askOf(some, 'a1')).toEqual([{ serverId: 's1', tools: ['write_file'] }]);
    const all = setAskServerTools(some, 'a1', serverId, listed, listed);
    expect(askOf(all, 'a1')).toEqual([{ serverId: 's1', tools: [] }]);
    const none = setAskServerTools(all, 'a1', serverId, [], listed);
    expect(askOf(none, 'a1')).toEqual([]);
  });

  it('forgets the approval when the server is taken away or removed', () => {
    const { project: added, serverId } = addServer(project(), 'a1', preset('files'), () => 's1');
    const asking = setAskServer(added, 'a1', serverId, true);
    expect(askOf(setAttached(asking, 'a1', serverId, false), 'a1')).toEqual([]);
    expect(askOf(removeServer(asking, serverId), 'a1')).toEqual([]);
  });
});

describe('agents that draw forms and cards', () => {
  const ids = () => { let n = 0; return () => `draw-${++n}`; };

  it('adds one built-in toolset and gives it to the agent', () => {
    const next = setDraws(project(), 'a1', true, ids());
    expect(next.toolServers).toEqual([{
      id: 'draw-1', key: 'draw', name: 'Draws forms and cards', command: '', arguments: [], credentials: [], builtin: GENUI_FORMS,
    }]);
    expect(draws(next, 'a1')).toBe(true);
    expect(draws(next, 'a2')).toBe(false);
  });

  it('shares the toolset between agents, and drops it when the last one stops', () => {
    let next = setDraws(project(), 'a1', true, ids());
    next = setDraws(next, 'a2', true, ids());
    expect(next.toolServers).toHaveLength(1);
    expect(serverUsers(next, 'draw-1')).toEqual(['Triage', 'Refunds']);
    next = setDraws(next, 'a1', false);
    expect(next.toolServers).toHaveLength(1);
    expect(draws(next, 'a1')).toBe(false);
    next = setDraws(next, 'a2', false);
    expect(next.toolServers).toEqual([]);
  });

  it('leaves a project with nothing to stop alone', () => {
    const before = project();
    expect(setDraws(before, 'a1', false)).toBe(before);
  });
});

describe('agents that search the web', () => {
  it('adds one shared web search toolset, separate from drawing', () => {
    let next = setSearches(project(), 'a1', true, () => 'search-1');
    next = setDraws(next, 'a1', true, () => 'draw-1');
    expect(next.toolServers?.find((server) => server.builtin === WEB_SEARCH)).toEqual({
      id: 'search-1', key: 'web_search', name: 'Web search', command: '', arguments: [], credentials: [], builtin: WEB_SEARCH,
    });
    expect(searches(next, 'a1')).toBe(true);
    expect(searches(next, 'a2')).toBe(false);
    next = setSearches(next, 'a1', false);
    expect(searches(next, 'a1')).toBe(false);
    expect(draws(next, 'a1')).toBe(true);
    expect(next.toolServers?.map((server) => server.builtin)).toEqual([GENUI_FORMS]);
  });
});

describe('the canvas node of an agent that draws', () => {
  it('says it draws, and does not name the drawing toolset as a server', () => {
    let next = setDraws(project(), 'a1', true, () => 'draw-1');
    next = addServer(next, 'a1', SERVER_PRESETS.find((preset) => preset.key === 'custom')!, () => 's1').project;
    const boxes = planeContents({ plane: 'workflow', workflow: 'main' }, next).boxes;
    const triage = boxes.find((box) => box.id === 'a1')!;
    expect(triage.draws).toBe(true);
    expect(triage.tools).toEqual(['Tool server']);
    expect(boxes.find((box) => box.id === 'a2')!.draws).toBe(false);
  });
});

describe('agents that draw charts', () => {
  it('swaps forms for the charts toolset and back, never both', async () => {
    const { INSIGHT, drawsCharts, setDrawsCharts } = await import('./toolServerModel');
    let next = setDraws(project(), 'a1', true, () => 'draw-1');
    next = setDrawsCharts(next, 'a1', true, () => 'charts-1');
    expect(drawsCharts(next, 'a1')).toBe(true);
    expect(draws(next, 'a1')).toBe(true);
    expect(next.toolServers?.map((server) => server.builtin)).toEqual([INSIGHT]);
    next = setDrawsCharts(next, 'a1', false, () => 'draw-2');
    expect(drawsCharts(next, 'a1')).toBe(false);
    expect(next.toolServers?.map((server) => server.builtin)).toEqual([GENUI_FORMS]);
    next = setDraws(next, 'a1', false);
    expect(next.toolServers).toEqual([]);
  });
});
