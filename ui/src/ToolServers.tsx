/** The Tools section of an agent's inspector.
 *
 *  An agent gets its tools from MCP tool servers. A server belongs to the
 *  project, so two agents can share one; this section shows every server the
 *  project has, which of them this agent may call, and lets a server be added,
 *  edited and tested. Testing starts the real server and lists what it offers,
 *  which is the only way to know what the agent will be able to do.
 *
 *  Drawing forms and cards is a built-in toolset, not a server: it is a
 *  switch here, and is not listed with the servers.
 */

import { useEffect, useRef, useState } from 'react';
import { Icon } from './Icon';
import {
  GENUI_FORMS, INSIGHT, SERVER_PRESETS, WEB_SEARCH, addServer, drawsCharts, setDrawsCharts, credentialSlot, credentialVariable, draws, firstSentence, isBuiltin, isRemote, joinArguments,
  probeServer, probeSummary, remoteUrlProblem, removeServer, searches, serverUsers, setAskServer,
  setAskServerTools, setAttached, setDraws, setHeaders, setSearches, splitArguments, splitCommandLine, updateServer,
  type ProbeAnswer, setAskBeforeTools,
} from './toolServerModel';
import type { Finding, Project, ServerApproval, ToolServer, ToolServerHeader } from './types';

interface Props {
  project: Project;
  agentId: string;
  agentName: string;
  attached: string[];
  /** The agent holds every tool call until a person allows it. */
  ask: boolean;
  /** Without `ask`: the servers whose tools the agent holds. */
  askServers: ServerApproval[];
  findings: Finding[];
  onChange: (project: Project) => void;
}

type Probe = { state: 'running' } | { state: 'done'; answer: ProbeAnswer; tested: string };

/** What a test was run against, so a result is dropped when the server changes. */
function fingerprint(server: ToolServer): string {
  return JSON.stringify([server.command, server.arguments, server.credentials, server.url, server.headers]);
}

/** What the collapsed row shows: where the server is. */
function location(server: ToolServer): string {
  if (isRemote(server)) return server.url?.trim() || 'No address yet';
  return [server.command, joinArguments(server.arguments)].join(' ').trim() || 'No command yet';
}

export function ToolServers({ project, agentId, agentName, attached, ask, askServers, findings, onChange }: Props) {
  const servers = (project.toolServers ?? []).filter((server) => !isBuiltin(server));
  const drawing = draws(project, agentId);
  const charts = drawsCharts(project, agentId);
  const drawingServer = (project.toolServers ?? []).find((server) => server.builtin === (charts ? INSIGHT : GENUI_FORMS));
  const drawingIssues = drawing && drawingServer
    ? findings.filter((finding) => finding.toolServer === drawingServer.id
        || (finding.node === agentId && finding.code.startsWith('agent.draws'))
        || finding.code === 'entrypoint.drawn_form_single_turn')
    : [];
  const searching = searches(project, agentId);
  const searchServer = (project.toolServers ?? []).find((server) => server.builtin === WEB_SEARCH);
  const searchIssues = searching && searchServer
    ? findings.filter((finding) => finding.toolServer === searchServer.id
        || (finding.node === agentId && finding.code === 'agent.web_search_provider_unsupported'))
    : [];
  const [open, setOpen] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [probes, setProbes] = useState<Record<string, Probe>>({});
  const alive = useRef(true);
  useEffect(() => () => { alive.current = false; }, []);

  // The field being left when Test is pressed commits first; the test reads
  // the server as it is after that, not as it was when the button was drawn.
  const latest = useRef(servers);
  latest.current = servers;

  const test = async (serverId: string) => {
    await new Promise((resolve) => setTimeout(resolve, 0));
    const server = latest.current.find((candidate) => candidate.id === serverId);
    if (!server) return;
    const tested = fingerprint(server);
    setProbes((current) => ({ ...current, [server.id]: { state: 'running' } }));
    const answer = await probeServer(server);
    if (alive.current) {
      setProbes((current) => ({ ...current, [server.id]: { state: 'done', answer, tested } }));
    }
  };

  const mine = servers.filter((server) => attached.includes(server.id));

  return (
    <div className="tools">
      <h4 style={{ marginTop: 12 }}>
        Tools
        <span className="emit">
          {mine.length === 0 ? 'none' : `${mine.length} server${mine.length === 1 ? '' : 's'}`}
        </span>
      </h4>
      {servers.length === 0 && (
        <p className="hint">
          {agentName} can only talk. Add a tool server to let it look things up and take actions.
        </p>
      )}

      <label className="ts-ask">
        <input type="checkbox" checked={drawing}
          onChange={(event) => onChange(setDraws(project, agentId, event.target.checked))} />
        <span>
          <b>Draws forms and cards</b>
          <small>
            {drawing
              ? `${agentName} can show a form or a card in the conversation. A person fills it in and sends it; what its button asks for waits for their go-ahead.`
              : `${agentName} answers in words only.`}
          </small>
          {drawingIssues.map((issue, index) => (
            <small key={index} className={issue.severity === 'error' ? 'ts-draw-issue error' : 'ts-draw-issue'}>{issue.message}</small>
          ))}
        </span>
      </label>
      {drawing && (
        <label className="ts-ask ts-ask-nested">
          <input type="checkbox" checked={charts}
            onChange={(event) => onChange(setDrawsCharts(project, agentId, event.target.checked))} />
          <span>
            <b>Charts and metrics too</b>
            <small>
              {charts
                ? `${agentName} can also draw bar, line, area and pie charts, metrics with trends, sparklines, progress and key-value lists (adk-ui's insight catalog).`
                : 'Adds charts, metrics, sparklines and progress to what it can draw.'}
            </small>
          </span>
        </label>
      )}

      <label className="ts-ask">
        <input type="checkbox" checked={searching}
          onChange={(event) => onChange(setSearches(project, agentId, event.target.checked))} />
        <span>
          <b>Searches the web</b>
          <small>
            {searching
              ? `${agentName} uses its model provider's own web search (Anthropic, Gemini or OpenAI) and can cite what it finds. No server or key of its own.`
              : `${agentName} answers from what the model knows and what it is told.`}
          </small>
          {searchIssues.map((issue, index) => (
            <small key={index} className={issue.severity === 'error' ? 'ts-draw-issue error' : 'ts-draw-issue'}>{issue.message}</small>
          ))}
        </span>
      </label>

      {(mine.length > 0 || ask) && (
        <label className="ts-ask">
          <input type="checkbox" checked={ask}
            onChange={(event) => onChange(setAskBeforeTools(project, agentId, event.target.checked))} />
          <span>
            <b>Ask before using tools</b>
            <small>
              {ask
                ? `${agentName} pauses on every tool call and shows it to whoever is running it, who allows or denies it.`
                : askServers.some((approval) => attached.includes(approval.serverId))
                  ? `${agentName} asks only for the servers marked below.`
                  : `${agentName} uses its tools without asking.`}
            </small>
          </span>
        </label>
      )}

      {servers.map((server) => {
        const on = attached.includes(server.id);
        const expanded = open === server.id;
        const probe = probes[server.id];
        const result = probe?.state === 'done' && probe.tested === fingerprint(server) ? probe.answer : null;
        const issues = findings.filter((finding) => finding.toolServer === server.id);
        const others = serverUsers(project, server.id).filter((name) => name !== agentName);
        const remote = isRemote(server);
        const approval = askServers.find((candidate) => candidate.serverId === server.id);
        const ready = remote ? !!server.url?.trim() : !!server.command.trim();
        return (
          <div key={server.id} className={`tool-server${on ? ' on' : ''}${expanded ? ' open' : ''}`}>
            <div className="ts-head">
              <label className="ts-attach" title={on ? `Take ${server.name} away from ${agentName}` : `Give ${server.name} to ${agentName}`}>
                <input type="checkbox" checked={on} aria-label={`${agentName} can use ${server.name}`}
                  onChange={(event) => onChange(setAttached(project, agentId, server.id, event.target.checked))} />
              </label>
              <button className="ts-name" aria-expanded={expanded}
                onClick={() => setOpen(expanded ? null : server.id)}>
                <Icon name="tool" size={12} />
                <span>{server.name || 'Unnamed server'}</span>
                {issues.length > 0 && <b className="ts-flag" title={issues.map((issue) => issue.message).join('\n\n')}>!</b>}
              </button>
              {remote && <span className="ts-kind" title="Reached over HTTP">remote</span>}
              <button className="btn ts-test" disabled={probe?.state === 'running' || !ready}
                onClick={() => void test(server.id)}>
                {probe?.state === 'running' ? 'Testing…' : 'Test'}
              </button>
            </div>

            {!expanded && (
              <div className="ts-cmd mono" title={location(server)}>{location(server)}</div>
            )}

            {on && (
              <label className="ts-ask-server"
                title={ask ? `${agentName} already asks before every tool` : undefined}>
                <input type="checkbox" disabled={ask} checked={ask || !!approval}
                  onChange={(event) => onChange(setAskServer(project, agentId, server.id, event.target.checked))} />
                <span>
                  Ask before using its tools
                  {!ask && approval && approval.tools.length > 0 && (
                    <small title={approval.tools.join(', ')}>
                      {' · '}
                      {approval.tools.length <= 3
                        ? `only ${approval.tools.join(', ')}`
                        : `${approval.tools.length} of its tools`}
                    </small>
                  )}
                </span>
              </label>
            )}

            {probe?.state === 'running' && (
              <p className="hint">
                {remote
                  ? 'Connecting to the server.'
                  : 'Starting the server. The first start can take a while if it has to be downloaded.'}
              </p>
            )}
            {result && (
              <ProbeResult answer={result}
                asking={on && !ask && approval ? approval.tools : null}
                onAsk={(tools, listed) => onChange(setAskServerTools(project, agentId, server.id, tools, listed))} />
            )}

            {expanded && (
              <div className="ts-body">
                {issues.map((issue, index) => (
                  <p key={index} className={`hint ${issue.severity === 'error' ? 'warn' : ''}`}>{issue.message}</p>
                ))}
                <div className="field">
                  <label htmlFor={`ts-name-${server.id}`}>Name</label>
                  <input id={`ts-name-${server.id}`} value={server.name}
                    onChange={(event) => onChange(updateServer(project, server.id, { name: event.target.value }))} />
                </div>
                {remote ? (
                  <>
                    <UrlField server={server}
                      onCommit={(url) => onChange(updateServer(project, server.id, { url }))} />
                    <HeadersField server={server}
                      onChange={(headers) => onChange(setHeaders(project, server.id, headers))} />
                  </>
                ) : (<>
                <div className="field">
                  <label htmlFor={`ts-command-${server.id}`}>Command</label>
                  <input id={`ts-command-${server.id}`} className="mono" value={server.command}
                    placeholder="npx, uvx, or the path to a program" spellCheck={false}
                    onChange={(event) => onChange(updateServer(project, server.id, { command: event.target.value }))}
                    onBlur={() => {
                      // A whole command line pasted here is split: the
                      // program stays, the rest moves to the arguments.
                      const { command, extra } = splitCommandLine(server.command);
                      if (extra.length > 0 || command !== server.command) {
                        onChange(updateServer(project, server.id, {
                          command, arguments: [...extra, ...server.arguments],
                        }));
                      }
                    }} />
                </div>
                <ArgumentsField server={server}
                  onCommit={(args) => onChange(updateServer(project, server.id, { arguments: args }))} />
                <CredentialsField server={server}
                  onChange={(credentials) => onChange(updateServer(project, server.id, { credentials }))} />
                </>)}
                {others.length > 0 && (
                  <p className="hint">Also used by {others.join(', ')}. Changes here apply to them too.</p>
                )}
                <div className="actions">
                  <button className="btn" onClick={() => {
                    setOpen(null);
                    onChange(removeServer(project, server.id));
                  }}>
                    <Icon name="trash" size={12} /> Remove from project
                  </button>
                </div>
              </div>
            )}
          </div>
        );
      })}

      {adding ? (
        <div className="ts-presets" role="menu" aria-label="Add a tool server">
          {SERVER_PRESETS.map((preset) => (
            <button key={preset.key} role="menuitem" className="ts-preset" onClick={() => {
              const added = addServer(project, agentId, preset);
              setAdding(false);
              setOpen(added.serverId);
              onChange(added.project);
            }}>
              <b>{preset.name}</b>
              <span>{preset.about}</span>
              {preset.command && <code>{[preset.command, ...preset.arguments].join(' ')}</code>}
              {preset.url !== undefined && <code>https://…</code>}
            </button>
          ))}
          <button className="btn" onClick={() => setAdding(false)}>Cancel</button>
        </div>
      ) : (
        <button className="btn ts-add" onClick={() => setAdding(true)}>
          <Icon name="plus" size={12} /> Add a tool server
        </button>
      )}
    </div>
  );
}

/** Arguments are edited as one line and saved when the line is left, so a
 *  half-typed quote is never written to the project file. */
function ArgumentsField({ server, onCommit }: { server: ToolServer; onCommit: (args: string[]) => void }) {
  const saved = joinArguments(server.arguments);
  const [text, setText] = useState(saved);
  const [editing, setEditing] = useState(false);
  useEffect(() => { if (!editing) setText(saved); }, [saved, editing]);
  return (
    <div className="field">
      <label htmlFor={`ts-args-${server.id}`}>Arguments</label>
      <input id={`ts-args-${server.id}`} className="mono" value={text} spellCheck={false}
        placeholder="-y @scope/server-name"
        onFocus={() => setEditing(true)}
        onChange={(event) => setText(event.target.value)}
        onBlur={() => {
          setEditing(false);
          const next = splitArguments(text);
          if (joinArguments(next) !== saved) onCommit(next);
        }}
        onKeyDown={(event) => { if (event.key === 'Enter') event.currentTarget.blur(); }} />
      <p className="hint">Separated by spaces. Put quotes around one that contains a space.</p>
    </div>
  );
}

/** A remote server's address, saved when the field is left. */
function UrlField({ server, onCommit }: { server: ToolServer; onCommit: (url: string) => void }) {
  const saved = server.url ?? '';
  const [text, setText] = useState(saved);
  const [editing, setEditing] = useState(false);
  useEffect(() => { if (!editing) setText(saved); }, [saved, editing]);
  const problem = text.trim() ? remoteUrlProblem(text) : null;
  return (
    <div className="field">
      <label htmlFor={`ts-url-${server.id}`}>Address</label>
      <input id={`ts-url-${server.id}`} className="mono" value={text} spellCheck={false}
        placeholder="https://mcp.example.com/mcp" inputMode="url"
        onFocus={() => setEditing(true)}
        onChange={(event) => setText(event.target.value)}
        onBlur={() => {
          setEditing(false);
          if (text.trim() !== saved) onCommit(text.trim());
        }}
        onKeyDown={(event) => { if (event.key === 'Enter') event.currentTarget.blur(); }} />
      <p className={`hint${problem ? ' warn' : ''}`}>
        {problem ?? 'The server\'s MCP endpoint. Studio connects to it over streamable HTTP when a run needs its tools.'}
      </p>
    </div>
  );
}

/** Headers for a remote server. A header's value is a credential, so no
 *  token is ever typed into the project: only the credential's name and a
 *  fixed prefix such as `Bearer `. */
function HeadersField({ server, onChange }: { server: ToolServer; onChange: (headers: ToolServerHeader[]) => void }) {
  const headers = server.headers ?? [];
  const [name, setName] = useState('Authorization');
  const [credential, setCredential] = useState('');
  const [prefix, setPrefix] = useState('Bearer ');
  const slot = credentialSlot(credential);
  const validName = /^[A-Za-z0-9!#$%&'*+.^_`|~-]+$/.test(name.trim());
  const add = () => {
    if (!slot || !validName) return;
    onChange([...headers.filter((header) => header.name.toLowerCase() !== name.trim().toLowerCase()),
      { name: name.trim(), credential: slot, prefix }]);
    setCredential('');
  };
  return (
    <div className="field">
      <label>Headers</label>
      {headers.map((header) => (
        <div className="row" key={header.name}>
          <span className="mono ts-header">
            {header.name}: {header.prefix}
            <span className="ts-header-value"><Icon name="lock" size={11} /> {credentialVariable(header.credential)}</span>
          </span>
          <button className="btn" aria-label={`Remove the ${header.name} header`}
            onClick={() => onChange(headers.filter((existing) => existing.name !== header.name))}>
            Remove
          </button>
        </div>
      ))}
      <div className="ts-header-add">
        <label>
          <span>Header</span>
          <input className="mono" value={name} spellCheck={false}
            onChange={(event) => setName(event.target.value)} />
        </label>
        <label>
          <span>Before the value</span>
          <input className="mono" value={prefix} spellCheck={false} placeholder="Bearer "
            onChange={(event) => setPrefix(event.target.value)} />
        </label>
      </div>
      <div className="ts-cred-add">
        <input aria-label="Credential that holds the value" className="mono" value={credential}
          spellCheck={false} placeholder="Credential, e.g. CRM_TOKEN"
          onChange={(event) => setCredential(event.target.value)}
          onKeyDown={(event) => { if (event.key === 'Enter') { event.preventDefault(); add(); } }} />
        <button className="btn" disabled={!slot || !validName} onClick={add}>Add</button>
      </div>
      <p className="hint">
        The value is a credential: only its name is saved in the project. It comes from the
        environment Studio runs in when a run starts.
      </p>
    </div>
  );
}

function CredentialsField({ server, onChange }: { server: ToolServer; onChange: (credentials: string[]) => void }) {
  const [draft, setDraft] = useState('');
  const slot = credentialSlot(draft);
  const add = () => {
    if (slot && !server.credentials.includes(slot)) onChange([...server.credentials, slot]);
    setDraft('');
  };
  return (
    <div className="field">
      <label htmlFor={`ts-cred-${server.id}`}>Credentials</label>
      {server.credentials.map((credential) => (
        <div className="row" key={credential}>
          <span className="mono"><Icon name="lock" size={11} /> {credentialVariable(credential)}</span>
          <button className="btn" aria-label={`Remove ${credentialVariable(credential)}`}
            onClick={() => onChange(server.credentials.filter((existing) => existing !== credential))}>
            Remove
          </button>
        </div>
      ))}
      <div className="ts-cred-add">
        <input id={`ts-cred-${server.id}`} className="mono" value={draft} spellCheck={false}
          placeholder="Variable the server reads, e.g. GITHUB_TOKEN"
          onChange={(event) => setDraft(event.target.value)}
          onKeyDown={(event) => { if (event.key === 'Enter') { event.preventDefault(); add(); } }} />
        <button className="btn" disabled={!slot} onClick={add}>Add</button>
      </div>
      <p className="hint">
        Only the name is saved in the project. The value comes from the environment Studio runs in
        and is passed to the server when a run starts.
      </p>
    </div>
  );
}

function ProbeResult({ answer, asking, onAsk }: {
  answer: ProbeAnswer;
  /** The tools the agent asks before (empty: all of them), or null when it
   *  does not ask before this server. */
  asking: string[] | null;
  onAsk: (tools: string[], listed: string[]) => void;
}) {
  if (!answer.ok) {
    return (
      <div className="ts-result bad" role="status">
        <b><Icon name="close" size={11} /> Could not be tested</b>
        <p>{answer.error}</p>
      </div>
    );
  }
  return (
    <div className="ts-result" role="status">
      <b><Icon name="check" size={11} /> {probeSummary(answer)}</b>
      {answer.missing_credentials.map((slot) => (
        <p key={slot} className="hint warn">
          {credentialVariable(slot)} has no value where Studio is running, so the server was started
          without it. Set it and restart Studio before a live run.
        </p>
      ))}
      {answer.tools.length > 0 && (
        <ul>
          {answer.tools.map((tool) => {
            const listed = answer.tools.map((candidate) => candidate.name);
            const asked = asking !== null && (asking.length === 0 || asking.includes(tool.name));
            return (
              <li key={tool.name} title={tool.description}>
                {asking !== null && (
                  <input type="checkbox" checked={asked} aria-label={`Ask before ${tool.name}`}
                    onChange={(event) => {
                      const current = asking.length === 0 ? listed : asking;
                      onAsk(event.target.checked
                        ? [...current, tool.name]
                        : current.filter((name) => name !== tool.name), listed);
                    }} />
                )}
                <code>{tool.name}</code>
                <span>{firstSentence(tool.description)}</span>
              </li>
            );
          })}
        </ul>
      )}
      {asking !== null && answer.tools.length > 0 && (
        <p className="hint">Ticked tools wait for a person to allow them. The rest run without asking.</p>
      )}
    </div>
  );
}
