/** Run console backed by the canonical generated-target event protocol. */

import { useEffect, useMemo, useRef, useState } from 'react';
import type { CaseRun, Estimate, Project } from './types';
import type { LocalRunRecord } from './api';
import type { ExecutionCategory, ExecutionLevel, ExecutionModel } from './execution';
import { ApprovalCard } from './ApprovalCard';
import { DrawnCard } from './drawn/DrawnCard';
import { Markdown } from './Markdown';
import { canonicalApi } from './api';

interface Props {
  project: Project;
  workflow: string | null;
  estimate: Estimate | null;
  run: CaseRun | null;
  liveRun: LocalRunRecord | null;
  execution: ExecutionModel;
  runtimeState: Record<string, unknown> | null;
  busy: boolean;
  onSend: (text: string) => Promise<void>;
  onCancel: () => Promise<void>;
  onStop: () => Promise<void>;
  onDemo: () => Promise<void>;
  onNew: () => Promise<void>;
  onClear: () => void;
  onRespondInterrupt: (interruptId: string, response: string) => Promise<void>;
  /** Allow or deny a tool call the agent is holding. */
  onDecideTool: (callId: string, allow: boolean, reason: string) => Promise<void>;
  onResume: () => Promise<void>;
  onInspectState: () => Promise<void>;
}

type ConsoleTab = 'chat' | 'events' | 'debug';

const terminal = (status: LocalRunRecord['status'] | undefined) => status === 'stopped' || status === 'failed';

/** Why an ended run takes no more messages, in a sentence. */
export function endedNote(run: Pick<LocalRunRecord, 'status' | 'stop_reason'>): string {
  if (run.stop_reason === 'host_stopped') {
    return 'This conversation ended when Studio stopped. Its transcript is kept; start a new run to carry on.';
  }
  if (run.stop_reason === 'token_budget_exceeded') {
    return 'This run reached its token ceiling. Start a new run to carry on.';
  }
  if (run.status === 'failed') return 'This run failed. Start a new run to try again.';
  return 'This run has ended. Start a new run to carry on.';
}

const formatDetail = (value: unknown): string => {
  if (value === undefined) return '';
  if (typeof value === 'string') return value;
  try { return JSON.stringify(value, null, 2); } catch { return String(value); }
};

export function Console({
  project, workflow, estimate, run, liveRun, execution, runtimeState, busy,
  onSend, onCancel, onStop, onDemo, onNew, onClear, onRespondInterrupt, onDecideTool, onResume, onInspectState,
}: Props) {
  const [input, setInput] = useState('');
  const [interruptInput, setInterruptInput] = useState('');
  const [tab, setTab] = useState<ConsoleTab>('chat');
  const [eventCategory, setEventCategory] = useState<ExecutionCategory | 'all'>('all');
  const [debugLevel, setDebugLevel] = useState<ExecutionLevel>('debug');
  const [debugCategory, setDebugCategory] = useState<ExecutionCategory | 'all'>('all');
  const [search, setSearch] = useState('');
  // The conversation follows its newest entry, unless the reader has scrolled
  // up to look at something: then it stays where they put it.
  const transcriptRef = useRef<HTMLDivElement | null>(null);
  const pinned = useRef(true);
  const composerRef = useRef<HTMLTextAreaElement | null>(null);
  const last = execution.transcript[execution.transcript.length - 1];
  // A card that changes from waiting to decided is news too.
  const newest = `${execution.transcript.length}:${last?.id ?? ''}:${last?.text.length ?? 0}:${last?.approval?.state ?? ''}`;
  useEffect(() => {
    const el = transcriptRef.current;
    if (el && pinned.current) el.scrollTop = el.scrollHeight;
  }, [newest, tab]);
  const key = workflow ?? project.team.members[0]?.workflow ?? 'main';
  const wf = project.workflows[key];
  const agents = (wf?.nodes ?? []).filter((node) => node.kind === 'agent');
  const agentLabel = (nodeId: string | undefined) =>
    agents.find((node) => node.id === nodeId)?.label ?? (agents.length === 1 ? agents[0]!.label : 'The agent');
  const failure = [...execution.entries].reverse().find((entry) => entry.level === 'error');
  const filteredEvents = useMemo(() => execution.entries.filter((entry) =>
    eventCategory === 'all' || entry.category === eventCategory,
  ), [eventCategory, execution.entries]);
  const filteredDebug = useMemo(() => {
    const priorities: Record<ExecutionLevel, number> = { error: 0, warning: 1, info: 2, debug: 3 };
    const query = search.trim().toLowerCase();
    return execution.entries.filter((entry) =>
      priorities[entry.level] <= priorities[debugLevel]
      && (debugCategory === 'all' || entry.category === debugCategory)
      && (!query || `${entry.summary} ${formatDetail(entry.detail)}`.toLowerCase().includes(query)),
    );
  }, [debugCategory, debugLevel, execution.entries, search]);

  const submit = async () => {
    const text = input.trim();
    if (!text || busy || !liveRun) return;
    setInput('');
    // Back to one line once the message has gone.
    if (composerRef.current) composerRef.current.style.height = '';
    await onSend(text);
  };
  const respond = async () => {
    const text = interruptInput.trim();
    const interrupt = execution.pendingInterrupt;
    if (!text || !interrupt || busy) return;
    setInterruptInput('');
    await onRespondInterrupt(interrupt.id, text);
  };

  return (
    <div className={liveRun ? 'console-host live' : 'console-host'}>
      {liveRun ? (
        <div className="live-console">
          <div className="live-head">
            {/* A conversation run that finished a turn is waiting for the next
                message, not over: "completed" would read as the end. */}
            <span className={`run-state ${execution.status}`}>
              {terminal(liveRun.status) ? 'ended'
                : execution.status === 'completed' ? 'your turn' : execution.status}
            </span>
            <span className="mono" title={liveRun.snapshot_checksum}>snapshot {liveRun.snapshot_checksum.slice(0, 12)}</span>
            <span className="mono" title={liveRun.build_id}>build {liveRun.build_id.slice(0, 12)}</span>
            <span className="grow" />
            <button onClick={onClear} disabled={busy || execution.entries.length === 0}>Clear</button>
            <button onClick={() => void onNew()} disabled={busy}>New</button>
            <button onClick={() => void onCancel()} disabled={busy || liveRun.status !== 'running'}>Cancel turn</button>
            <button onClick={() => void onStop()} disabled={busy || liveRun.status === 'stopped'}>Stop session</button>
          </div>

          <div className="console-tabs" role="tablist" aria-label="Console views">
            {(['chat', 'events', 'debug'] as const).map((value) => (
              <button key={value} role="tab" aria-selected={tab === value} onClick={() => setTab(value)}>
                {value === 'chat' ? 'Chat' : value === 'events' ? `Events (${execution.entries.length})` : `Debug (${execution.entries.filter((entry) => entry.level === 'error' || entry.level === 'warning').length})`}
              </button>
            ))}
          </div>

          {failure && <div className="run-error" role="alert"><b>Run failed</b><span>{failure.summary}</span></div>}

          {tab === 'chat' && <>
            <div
              className="transcript"
              aria-live="polite"
              ref={transcriptRef}
              onScroll={(event) => {
                const el = event.currentTarget;
                pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 48;
              }}
            >
              {execution.transcript.map((item) => item.role === 'approval' && item.approval ? (
                <ApprovalCard key={item.id} approval={item.approval}
                  agent={agentLabel(item.nodeId)} onDecide={onDecideTool} />
              ) : item.role === 'drawn' && item.drawn ? (
                <div className="drawn-turn" key={item.id}>
                  <DrawnCard
                    envelope={item.drawn}
                    agent={agentLabel(item.nodeId)}
                    superseded={item.superseded ?? false}
                    {...(liveRun && !terminal(liveRun.status)
                      ? { onSend: async (payload) => { await canonicalApi.sendForm(liveRun.id, payload); } }
                      : {})}
                  />
                </div>
              ) : (
                <div className={`turn ${item.role}`} key={item.id}>
                  <b>{item.label}</b>
                  <div>
                    {item.role === 'thinking'
                      ? <details><summary>Show reasoning trace</summary><pre>{item.text}</pre></details>
                      : item.role === 'agent' ? <Markdown text={item.text} /> : <span>{item.text}</span>}
                    {item.payload && (item.role === 'tool' || item.role === 'interrupt') && (
                      <details><summary>Details</summary><pre>{formatDetail(item.payload)}</pre></details>
                    )}
                  </div>
                </div>
              ))}
              {execution.transcript.length === 0 && <div className="empty">Target is ready. Send the first message.</div>}
            </div>

            {execution.pendingInterrupt ? (
              <div className="interrupt-composer">
                <label htmlFor="interrupt-response">{execution.pendingInterrupt.message}</label>
                <div className="composer-row">
                  <textarea id="interrupt-response" value={interruptInput}
                    placeholder="Enter your decision or response…"
                    onChange={(event) => setInterruptInput(event.target.value)}
                    onKeyDown={(event) => { if (event.key === 'Enter' && !event.shiftKey) { event.preventDefault(); void respond(); } }}
                    disabled={busy} />
                  <button className="deploy" onClick={() => void respond()} disabled={busy || !interruptInput.trim()}>Respond</button>
                  <button onClick={() => void onResume()} disabled={busy}>Resume latest</button>
                </div>
              </div>
            ) : terminal(liveRun.status) ? (
              // An ended run is history: say why it took no more messages and
              // offer the way on, rather than a box that will not type.
              <div className="composer ended" role="status">
                <span>{endedNote(liveRun)}</span>
                <button className="deploy" onClick={() => void onNew()} disabled={busy}>New run</button>
              </div>
            ) : (
              <div className="composer">
                <textarea value={input} placeholder="Message the running agent…" autoFocus rows={1} ref={composerRef}
                  onChange={(event) => {
                    setInput(event.target.value);
                    // One line until the message needs more, up to the CSS max-height.
                    event.target.style.height = 'auto';
                    event.target.style.height = `${event.target.scrollHeight + 2}px`;
                  }}
                  onKeyDown={(event) => { if (event.key === 'Enter' && !event.shiftKey) { event.preventDefault(); void submit(); } }}
                  disabled={busy || terminal(liveRun.status)} />
                <button className="deploy" onClick={() => void submit()} disabled={busy || terminal(liveRun.status) || !input.trim()}>Send</button>
              </div>
            )}
          </>}

          {tab === 'events' && <div className="event-console">
            <div className="console-filters">
              <label>Show <select value={eventCategory} onChange={(event) => setEventCategory(event.target.value as ExecutionCategory | 'all')}>
                <option value="all">All events</option><option value="agent">Agents</option><option value="model">Model</option>
                <option value="tool">Tools</option><option value="state">State</option><option value="session">Session</option><option value="error">Errors</option>
              </select></label>
            </div>
            <div className="event-list">
              {filteredEvents.map((entry) => <details className={`event-row ${entry.level}`} key={entry.id}>
                <summary><span className="mono">#{Math.floor(entry.sequence)}</span><span>{entry.category}</span><b>{entry.summary}</b></summary>
                {entry.detail !== undefined && <pre>{formatDetail(entry.detail)}</pre>}
              </details>)}
              {filteredEvents.length === 0 && <div className="empty">No matching events yet.</div>}
            </div>
          </div>}

          {tab === 'debug' && <div className="event-console">
            <div className="console-filters debug-filters">
              <label>Level <select value={debugLevel} onChange={(event) => setDebugLevel(event.target.value as ExecutionLevel)}>
                <option value="debug">Debug</option><option value="info">Info</option><option value="warning">Warning</option><option value="error">Error</option>
              </select></label>
              <label>Category <select value={debugCategory} onChange={(event) => setDebugCategory(event.target.value as ExecutionCategory | 'all')}>
                <option value="all">All</option><option value="agent">Agent</option><option value="model">Model</option><option value="tool">Tool</option><option value="state">State</option><option value="session">Session</option><option value="error">Error</option>
              </select></label>
              <input type="search" aria-label="Search debug entries" placeholder="Search traces…" value={search} onChange={(event) => setSearch(event.target.value)} />
              <button onClick={() => void navigator.clipboard.writeText(filteredDebug.map((entry) => `#${entry.sequence} ${entry.level.toUpperCase()} [${entry.category}] ${entry.summary}`).join('\n'))} disabled={!filteredDebug.length}>Copy</button>
            </div>
            <div className="event-list debug-list">
              {filteredDebug.map((entry) => <details className={`event-row ${entry.level}`} key={`debug:${entry.id}`}>
                <summary><span className={`level ${entry.level}`}>{entry.level}</span><span className="mono">#{Math.floor(entry.sequence)}</span><b>{entry.summary}</b></summary>
                {entry.detail !== undefined && <pre>{formatDetail(entry.detail)}</pre>}
              </details>)}
              {filteredDebug.length === 0 && <div className="empty">No entries match these filters.</div>}
            </div>
            <div className="state-actions">
              <button onClick={() => void onInspectState()} disabled={busy}>Inspect current state</button>
              {runtimeState && <pre>{formatDetail(runtimeState)}</pre>}
            </div>
          </div>}
        </div>
      ) : (
        <div className="section">
          <p className="hint">Run uses configured provider bindings. Deterministic demo builds the same native target with ScriptedLlm, so it needs no provider key and incurs no cost.</p>
          <button className="btn" disabled={busy} onClick={() => void onDemo()}>Run deterministic demo</button>
        </div>
      )}

      {/* What the run was authored to send is reference for before a run; under
          a live conversation it only takes room from the reply. */}
      {!liveRun && <details className="authored-config">
        <summary>Authored request configuration</summary>
        {agents.length === 0 && <div className="empty">No agents in this workflow yet.</div>}
        {agents.map((node) => {
          if (node.kind !== 'agent') return null;
          const bound = estimate?.agents.find((agent) => agent.node === node.id);
          return <div className="section" key={node.id}>
            <h4>{node.label}<span className="emit">{node.model}</span></h4>
            <div className="row"><span>System</span></div>
            <pre className="frontmatter">{node.instruction || '(none)'}</pre>
            <div className="row"><span>Tools offered</span><b className="mono">{(node.toolServers ?? []).map((id) => project.toolServers?.find((server) => server.id === id)?.name ?? '').filter(Boolean).join(', ') || 'none'}</b></div>
            {bound && <>
              <div className="row"><span>Input, derived</span><b className="mono">{bound.input} tok</b></div>
              <div className="row"><span>Output ceiling</span><b className="mono">≤ {bound.output} tok</b></div>
              <div className="row"><span>Cost</span><b className="mono">{bound.cost === null ? '— no published rate' : `≤ $${bound.cost.toFixed(4)}`}</b></div>
            </>}
          </div>;
        })}
        {project.cases.length > 0 && <div className="section"><h4>Scripted turns<span className="emit">ScriptedLlm</span></h4>
          {project.cases.map((testCase) => {
            const outcome = run?.outcomes.find((candidate) => candidate.id === testCase.id);
            return <div className={`case${outcome ? (outcome.passed ? ' pass' : ' fail') : ''}`} key={testCase.id}>
              <div className="id">{outcome ? (outcome.passed ? '✓ ' : '✕ ') : '○ '}{testCase.id}</div>
              <div className="doc-kv"><span className="k">in</span><span className="v">{testCase.input}</span></div>
              <div className="doc-kv"><span className="k">replies</span><span className="v">{testCase.scripted_response}</span></div>
            </div>;
          })}
        </div>}
      </details>}
    </div>
  );
}
