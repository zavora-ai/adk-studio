/** Tool servers: the MCP servers a project's agents can call.
 *
 *  Everything here is a pure function over the project, so the inspector only
 *  renders and the rules (a key is set once, removing a server detaches it,
 *  a pasted command line is split) are tested without a browser.
 */

import type { Project, ServerApproval, ToolServer, ToolServerHeader } from './types';

/** A server's arguments as one editable line. An argument containing a space
 *  or a quote is quoted so that splitting the line gives it back. */
export function joinArguments(args: readonly string[]): string {
  return args
    .map((arg) => (arg === '' || /[\s"']/.test(arg) ? `"${arg.replace(/(["\\])/g, '\\$1')}"` : arg))
    .join(' ');
}

/** Split a line the way a shell would: spaces separate, quotes group. */
export function splitArguments(line: string): string[] {
  const out: string[] = [];
  let current = '';
  let quote: '"' | "'" | null = null;
  let open = false;
  for (let i = 0; i < line.length; i += 1) {
    const ch = line[i]!;
    if (quote) {
      if (ch === '\\' && quote === '"' && i + 1 < line.length) { current += line[i + 1]; i += 1; }
      else if (ch === quote) quote = null;
      else current += ch;
    } else if (ch === '"' || ch === "'") { quote = ch; open = true; }
    else if (/\s/.test(ch)) {
      if (open || current) out.push(current);
      current = ''; open = false;
    } else current += ch;
  }
  if (open || current) out.push(current);
  return out;
}

/** A whole command line typed into the command box: the first word is the
 *  program and the rest are arguments. A path is left alone, since it may
 *  contain spaces. */
export function splitCommandLine(command: string): { command: string; extra: string[] } {
  const trimmed = command.trim();
  const words = splitArguments(trimmed);
  const first = words[0] ?? '';
  if (words.length < 2 || /[\\/]/.test(first)) return { command: trimmed, extra: [] };
  return { command: first, extra: words.slice(1) };
}

/** A key the server's binding can be known by: lowercase letters, digits and
 *  underscores, starting with a letter, unique in the project. */
export function serverKey(name: string, taken: readonly string[]): string {
  let base = name.toLowerCase().replace(/[^a-z0-9]+/g, '_').replace(/^_+|_+$/g, '');
  if (!/^[a-z]/.test(base)) base = base ? `tools_${base}` : 'tools';
  base = base.slice(0, 48);
  if (!taken.includes(base)) return base;
  for (let n = 2; ; n += 1) {
    const candidate = `${base}_${n}`;
    if (!taken.includes(candidate)) return candidate;
  }
}

/** The environment variable a server reads a credential slot from. */
export function credentialVariable(slot: string): string {
  return slot.toUpperCase().replace(/-/g, '_');
}

/** A credential slot name from whatever was typed: `GITHUB_TOKEN` and
 *  `github token` both name the slot `github_token`. Empty when nothing
 *  usable was typed. */
export function credentialSlot(typed: string): string {
  const slot = typed.trim().toLowerCase().replace(/[^a-z0-9]+/g, '_').replace(/^_+|_+$/g, '');
  return /^[a-z]/.test(slot) ? slot.slice(0, 64) : '';
}

/** A starting point for a server someone is likely to want. */
export interface ServerPreset {
  key: string;
  name: string;
  about: string;
  command: string;
  arguments: string[];
  credentials: string[];
  /** Set for a remote server: the address to start from (often empty). */
  url?: string;
}

export const SERVER_PRESETS: ServerPreset[] = [
  {
    key: 'files', name: 'Files', about: 'Read and write files in a folder you choose',
    command: 'npx', arguments: ['-y', '@modelcontextprotocol/server-filesystem', '.'], credentials: [],
  },
  {
    key: 'fetch', name: 'Fetch', about: 'Fetch a web page and read it as text',
    command: 'uvx', arguments: ['mcp-server-fetch'], credentials: [],
  },
  {
    key: 'memory', name: 'Memory', about: 'Keep notes between turns as a small knowledge graph',
    command: 'npx', arguments: ['-y', '@modelcontextprotocol/server-memory'], credentials: [],
  },
  {
    key: 'github', name: 'GitHub', about: 'Issues, pull requests and files. Needs a token',
    command: 'npx', arguments: ['-y', '@modelcontextprotocol/server-github'],
    credentials: ['github_personal_access_token'],
  },
  {
    key: 'custom', name: 'Custom server', about: 'Any command that speaks MCP over stdio',
    command: '', arguments: [], credentials: [],
  },
  {
    key: 'remote', name: 'Remote server', about: 'A server at an https address, reached over HTTP',
    command: '', arguments: [], credentials: [], url: '',
  },
];

/** Whether a server is reached over HTTP rather than started here. */
export function isRemote(server: Pick<ToolServer, 'url'>): boolean {
  return server.url !== undefined;
}

/** What is wrong with a remote server's address, in a sentence, or null.
 *  The same rules as the project check, so the editor says it first. */
export function remoteUrlProblem(url: string): string | null {
  const trimmed = url.trim();
  if (!trimmed) return 'Enter the server\'s address, such as https://mcp.example.com/mcp.';
  const match = /^([a-z][a-z0-9+.-]*):\/\/([^/?#]*)/i.exec(trimmed);
  if (!match || !['http', 'https'].includes(match[1]!.toLowerCase()) || !match[2]) {
    return 'A remote MCP server is reached at an http or https address.';
  }
  const authority = match[2];
  if (authority.includes('@') || /[?&](token|secret|password|api[-_]?key|apikey)=/i.test(trimmed)) {
    return 'The address holds a secret, and the project file is shared. Add a header whose value comes from a credential instead.';
  }
  const host = authority.startsWith('[') ? authority.slice(1, authority.indexOf(']')) : authority.split(':')[0]!;
  const loopback = host === 'localhost' || host.startsWith('127.') || host === '::1';
  if (match[1]!.toLowerCase() === 'http' && !loopback) {
    return 'Over plain http, credentials and every tool call travel unencrypted. Use https.';
  }
  return null;
}

function agentNodes(project: Project) {
  return Object.values(project.workflows).flatMap((workflow) => workflow.nodes)
    .filter((node) => node.kind === 'agent');
}

/** Add a server to the project and give it to one agent. */
export function addServer(
  project: Project, agentId: string, preset: ServerPreset,
  id: () => string = () => crypto.randomUUID(),
): { project: Project; serverId: string } {
  const next = structuredClone(project);
  const servers = next.toolServers ?? [];
  const names = servers.map((server) => server.name);
  let name = preset.key === 'custom' ? 'Tool server' : preset.name;
  for (let n = 2; names.includes(name); n += 1) name = `${preset.key === 'custom' ? 'Tool server' : preset.name} ${n}`;
  const server: ToolServer = {
    id: id(),
    key: serverKey(preset.key === 'custom' ? 'tools' : preset.key, servers.map((existing) => existing.key)),
    name,
    command: preset.command,
    arguments: [...preset.arguments],
    credentials: [...preset.credentials],
    ...(preset.url !== undefined ? { url: preset.url, headers: [] } : {}),
  };
  next.toolServers = [...servers, server];
  return { project: setAttached(next, agentId, server.id, true), serverId: server.id };
}

/** Give a server to an agent, or take it away. */
export function setAttached(project: Project, agentId: string, serverId: string, attached: boolean): Project {
  const next = structuredClone(project);
  for (const node of agentNodes(next)) {
    if (node.kind !== 'agent' || node.id !== agentId) continue;
    const current = (node.toolServers ?? []).filter((id) => id !== serverId);
    node.toolServers = attached ? [...current, serverId] : current;
    // A server taken away is not asked about either.
    if (!attached && node.askServers) {
      node.askServers = node.askServers.filter((approval) => approval.serverId !== serverId);
    }
  }
  return next;
}

/** The agent's approval for one server, if it asks before using it. */
export function serverApproval(
  node: { askServers?: ServerApproval[] }, serverId: string,
): ServerApproval | undefined {
  return (node.askServers ?? []).find((approval) => approval.serverId === serverId);
}

/** Ask before every tool of one server, or stop asking. */
export function setAskServer(project: Project, agentId: string, serverId: string, ask: boolean): Project {
  const next = structuredClone(project);
  for (const node of agentNodes(next)) {
    if (node.kind !== 'agent' || node.id !== agentId) continue;
    const others = (node.askServers ?? []).filter((approval) => approval.serverId !== serverId);
    node.askServers = ask ? [...others, { serverId, tools: [] }] : others;
  }
  return next;
}

/** Ask before only some of a server's tools. `listed` is every tool the
 *  server offers; asking for all of them is stored as "every tool", so a tool
 *  the server adds later is asked about too. */
export function setAskServerTools(
  project: Project, agentId: string, serverId: string, tools: string[], listed: string[],
): Project {
  const chosen = [...new Set(tools.filter((tool) => tool.trim() !== ''))];
  const all = listed.length > 0 && listed.every((tool) => chosen.includes(tool));
  if (chosen.length === 0) return setAskServer(project, agentId, serverId, false);
  const next = structuredClone(project);
  for (const node of agentNodes(next)) {
    if (node.kind !== 'agent' || node.id !== agentId) continue;
    const others = (node.askServers ?? []).filter((approval) => approval.serverId !== serverId);
    node.askServers = [...others, { serverId, tools: all ? [] : chosen.sort() }];
  }
  return next;
}

/** A remote server's header list with one header added, changed or removed. */
export function setHeaders(project: Project, serverId: string, headers: ToolServerHeader[]): Project {
  return updateServer(project, serverId, { headers: headers.map((header) => ({ ...header })) });
}

/** Whether an agent holds its tool calls for a person. */
export function setAskBeforeTools(project: Project, agentId: string, ask: boolean): Project {
  const next = structuredClone(project);
  for (const node of agentNodes(next)) {
    if (node.kind === 'agent' && node.id === agentId) node.askBeforeTools = ask;
  }
  return next;
}

export function updateServer(project: Project, serverId: string, patch: Partial<Omit<ToolServer, 'id' | 'key'>>): Project {
  const next = structuredClone(project);
  next.toolServers = (next.toolServers ?? []).map((server) =>
    server.id === serverId ? { ...server, ...patch } : server);
  return next;
}

/** Remove a server from the project and from every agent that had it. */
export function removeServer(project: Project, serverId: string): Project {
  const next = structuredClone(project);
  next.toolServers = (next.toolServers ?? []).filter((server) => server.id !== serverId);
  for (const node of agentNodes(next)) {
    if (node.kind === 'agent' && node.toolServers) {
      node.toolServers = node.toolServers.filter((id) => id !== serverId);
    }
    if (node.kind === 'agent' && node.askServers) {
      node.askServers = node.askServers.filter((approval) => approval.serverId !== serverId);
    }
  }
  return next;
}

/** Names of the agents that have a server, for "also used by". */
export function serverUsers(project: Project, serverId: string): string[] {
  return agentNodes(project)
    .filter((node) => node.kind === 'agent' && (node.toolServers ?? []).includes(serverId))
    .map((node) => node.label);
}

/** The drawing toolset (adk-surface's genui `forms` catalog): an agent with
 *  it can show a form or a card in the conversation, which a person fills in
 *  and sends back. Built in, so it has no command or address. */
export const GENUI_FORMS = 'adk_surface_genui_forms';

export function isBuiltin(server: Pick<ToolServer, 'builtin'>): boolean {
  return server.builtin !== undefined;
}

/** adk-ui's insight catalog on the same render tools: forms and cards, plus
 *  charts, sparklines, metrics, key-value lists, progress and badges. An
 *  agent has one drawing toolset, this or GENUI_FORMS. */
export const INSIGHT = 'adk_ui_insight';

/** The model provider's own web search (Anthropic, Gemini, OpenAI): built in,
 *  so it has no command, address or credential of its own. */
export const WEB_SEARCH = 'adk_web_search';

/** Providers whose models have a built-in web search. */
export const WEB_SEARCH_PROVIDERS = ['anthropic', 'gemini', 'openai'];

const BUILTIN_NAMES: Record<string, { key: string; name: string }> = {
  [GENUI_FORMS]: { key: 'draw', name: 'Draws forms and cards' },
  [WEB_SEARCH]: { key: 'web_search', name: 'Web search' },
  [INSIGHT]: { key: 'charts', name: 'Draws charts and metrics' },
};

function hasBuiltin(project: Project, agentId: string, adapter: string): boolean {
  const node = agentNodes(project).find((candidate) => candidate.id === agentId);
  const attached = node?.kind === 'agent' ? node.toolServers ?? [] : [];
  return (project.toolServers ?? []).some((server) => server.builtin === adapter && attached.includes(server.id));
}

/** Whether an agent draws: forms and cards, or charts and metrics too. */
export function draws(project: Project, agentId: string): boolean {
  return hasBuiltin(project, agentId, GENUI_FORMS) || hasBuiltin(project, agentId, INSIGHT);
}

/** Whether an agent draws charts and metrics. */
export function drawsCharts(project: Project, agentId: string): boolean {
  return hasBuiltin(project, agentId, INSIGHT);
}

/** Whether an agent searches the web. */
export function searches(project: Project, agentId: string): boolean {
  return hasBuiltin(project, agentId, WEB_SEARCH);
}

/** Give an agent a built-in toolset, or take it away. The project keeps one
 *  of each, shared by every agent that uses it, and drops it when the last of
 *  them stops. */
export function setBuiltin(
  project: Project, agentId: string, adapter: string, on: boolean,
  id: () => string = () => crypto.randomUUID(),
): Project {
  const servers = project.toolServers ?? [];
  const existing = servers.find((server) => server.builtin === adapter);
  if (on) {
    if (existing) return setAttached(project, agentId, existing.id, true);
    const next = structuredClone(project);
    const names = BUILTIN_NAMES[adapter] ?? { key: 'builtin', name: adapter };
    const server: ToolServer = {
      id: id(),
      key: serverKey(names.key, servers.map((other) => other.key)),
      name: names.name,
      command: '', arguments: [], credentials: [],
      builtin: adapter,
    };
    next.toolServers = [...servers, server];
    return setAttached(next, agentId, server.id, true);
  }
  if (!existing) return project;
  const next = setAttached(project, agentId, existing.id, false);
  return serverUsers(next, existing.id).length === 0 ? removeServer(next, existing.id) : next;
}

/** Let an agent draw forms and cards, or stop it drawing anything. */
export function setDraws(project: Project, agentId: string, on: boolean, id?: () => string): Project {
  if (!on) return setBuiltin(setBuiltin(project, agentId, INSIGHT, false), agentId, GENUI_FORMS, false);
  return draws(project, agentId) ? project : setBuiltin(project, agentId, GENUI_FORMS, true, id);
}

/** Let a drawing agent draw charts and metrics too, or only forms and cards.
 *  The two are one set of tools each, so the agent keeps one of them. */
export function setDrawsCharts(project: Project, agentId: string, on: boolean, id?: () => string): Project {
  if (on) return setBuiltin(setBuiltin(project, agentId, GENUI_FORMS, false), agentId, INSIGHT, true, id);
  return setBuiltin(setBuiltin(project, agentId, INSIGHT, false), agentId, GENUI_FORMS, true, id);
}

/** Let an agent search the web, or stop it. */
export function setSearches(project: Project, agentId: string, on: boolean, id?: () => string): Project {
  return setBuiltin(project, agentId, WEB_SEARCH, on, id);
}

export interface ProbedTool { name: string; description: string }

/** What the host answered when asked to start a server and list its tools. */
export type ProbeAnswer =
  | { ok: true; server: string | null; tools: ProbedTool[]; missing_credentials: string[]; elapsed_ms: number }
  | { ok: false; code: string; error: string };

/** Start the server on the host, list its tools, stop it. A host without the
 *  route (the Enterprise platform) answers that testing is not available. */
export async function probeServer(
  server: Pick<ToolServer, 'command' | 'arguments' | 'credentials' | 'url' | 'headers'>,
  fetcher: typeof fetch = fetch,
): Promise<ProbeAnswer> {
  try {
    const response = await fetcher('/api/v1/studio/toolsets/probe', {
      method: 'POST',
      credentials: 'include',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(isRemote(server)
        ? { url: server.url, headers: server.headers ?? [] }
        : { command: server.command, arguments: server.arguments, credentials: server.credentials }),
    });
    if (response.status === 404) {
      return { ok: false, code: 'probe_unavailable', error: 'This Studio host cannot start tool servers to test them.' };
    }
    if (!response.ok) {
      return { ok: false, code: 'probe_failed', error: `The test could not run (${response.status}).` };
    }
    return (await response.json()) as ProbeAnswer;
  } catch {
    return { ok: false, code: 'probe_unreachable', error: 'Studio could not be reached to run the test.' };
  }
}

/** The first sentence of a tool's description: enough to tell tools apart. */
export function firstSentence(description: string): string {
  const line = description.trim().split('\n')[0] ?? '';
  const end = line.indexOf('. ');
  return end === -1 ? line : line.slice(0, end + 1);
}

/** One line for the result of a test. */
export function probeSummary(answer: ProbeAnswer): string {
  if (!answer.ok) return answer.error;
  const from = answer.server ? ` from ${answer.server}` : '';
  if (answer.tools.length === 0) return `The server started${from} but offers no tools.`;
  return `${answer.tools.length} tool${answer.tools.length === 1 ? '' : 's'}${from}`;
}
