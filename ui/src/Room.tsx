/** The agent sidebar: one room for everything a project's agents do.
 *
 *  Talk to the agents you built, Build with the Builder, Watch what ran while
 *  you were away. It is the same page in the browser (`?view=room`) and in the
 *  editor's secondary side bar, over the same server, history and runs as the
 *  canvas Console, `adk-studio run` and `studio_talk`. */

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { canonicalApi, type LocalRunRecord } from './api';
import { ApprovalCard } from './ApprovalCard';
import { Schedules } from './Schedules';
import { DrawnCard } from './drawn/DrawnCard';
import { Markdown } from './Markdown';
import { HandoffCard } from './HandoffCard';
import type { FormSendPayload } from './drawn/drawnModel';
import { formatUsage } from './builderClient';
import { deriveExecution, type TranscriptItem } from './execution';
import { Icon, type IconName } from './Icon';
import {
  BUILDER_TARGET, agentKindOf, heldAgentName, kindColor, parseComposer, readRoomQuery, readSeen, stripStatus, stripSteps,
  suggestionsFor, targetsOf, teachMessage, testMessage, tokenLine, watchSummary, writeSeen,
  type Exchange, type RoomMode, type Suggestion, type Target,
} from './roomModel';
import { runActivity, runBucket, runState, type RunSummary } from './runs';
import { summaryLine, testsApi, type TestReport } from './testsModel';
import type { Project } from './types';
import { useBuilderSession } from './useBuilderSession';
import { buildAndStart, refreshProject, useLiveRun } from './useLiveRun';
import { useRuns } from './useRuns';
import { followWorkspace, workspaceApi, type DiskChange, type WorkspaceInfo } from './workspace';
import './room.css';

const QUERY = readRoomQuery(typeof window === 'undefined' ? '' : window.location.search);

/** Tell the editor hosting this page something: how many things wait for the
 *  person (the view's badge), or that the canvas should open. */
function tellHost(message: Record<string, unknown>): void {
  if (!QUERY.embed || typeof window === 'undefined' || window.parent === window) return;
  window.parent.postMessage({ type: 'adk-studio.room', ...message }, '*');
}

const ended = (status: LocalRunRecord['status'] | undefined) => status === 'stopped' || status === 'failed';

const storage = (): Storage | undefined => {
  try {
    return typeof localStorage === 'undefined' ? undefined : localStorage;
  } catch {
    return undefined;
  }
};

/** A change to the project file made outside this room, shown in Talk where it happened. */
interface ProjectChange {
  id: string;
  /** Shown after the transcript item with this order. */
  after: number;
  revision: number | null;
  who: string;
}

const BUILD_SUGGESTIONS = [
  'Add an agent that handles refund requests',
  'Give every agent a clearer instruction',
  'Fix the findings',
];

function whoChanged(change: DiskChange): string {
  if (change.source === 'builder') return 'The Builder';
  if (change.source === 'disk' || !change.source) return 'An edit outside Studio';
  return change.source;
}

function Avatar({ color, icon, label }: { color: string; icon: IconName; label?: string }) {
  return (
    <span className="room-av" style={{ background: color }} aria-hidden={label ? undefined : true} aria-label={label}>
      <Icon name={icon} size={13} />
    </span>
  );
}

export function Room() {
  const [info, setInfo] = useState<WorkspaceInfo | null>(null);
  const [projectId, setProjectId] = useState<string | null>(QUERY.project);
  const [project, setProject] = useState<Project | null>(null);
  const [mode, setMode] = useState<RoomMode>(QUERY.mode ?? 'talk');
  const [notice, setNotice] = useState<string | null>(null);
  const [preparing, setPreparing] = useState<string | null>(null);
  const [changes, setChanges] = useState<ProjectChange[]>([]);
  const [report, setReport] = useState<TestReport | null>(null);
  const [testing, setTesting] = useState(false);
  const [target, setTarget] = useState<Target | null>(null);
  const [draft, setDraft] = useState('');
  const [seenAt, setSeenAt] = useState<number | null>(null);
  const [sending, setSending] = useState(false);
  const live = useLiveRun();
  const builder = useBuilderSession(projectId, mode === 'build');
  const { runs, refresh: refreshRuns } = useRuns(true, `${live.liveRun?.id}:${live.liveRun?.status}`);
  const feed = useRef<HTMLDivElement | null>(null);
  const composer = useRef<HTMLTextAreaElement | null>(null);
  const attachedFor = useRef<string | null>(null);

  // The theme the editor asked for; without one the page follows the system.
  useEffect(() => {
    if (QUERY.theme) document.documentElement.setAttribute('data-theme', QUERY.theme);
  }, []);

  const loadInfo = useCallback(() => {
    workspaceApi.info().then((value) => {
      setInfo(value);
      setProjectId((current) => current ?? value?.projects[0]?.id ?? null);
    }).catch(() => setInfo(null));
  }, []);
  useEffect(loadInfo, [loadInfo]);

  const loadProject = useCallback((id: string) => {
    refreshProject(id).then(setProject).catch((err: unknown) => {
      setNotice(err instanceof Error ? err.message : String(err));
    });
  }, []);

  // A different project is a different room.
  useEffect(() => {
    setProject(null);
    setChanges([]);
    setReport(null);
    setTarget(null);
    setNotice(null);
    live.clear();
    attachedFor.current = null;
    if (!projectId) return;
    loadProject(projectId);
    setSeenAt(readSeen(storage(), projectId));
    testsApi.latest(projectId).then(setReport).catch(() => setReport(null));
    // `live.clear` is stable; the room changes only with the project.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [projectId, loadProject]);

  const workflow = project?.team.members[0]?.workflow ?? 'main';
  const execution = useMemo(
    () => deriveExecution(project, workflow, live.liveEvents, live.liveInputs),
    [project, workflow, live.liveEvents, live.liveInputs],
  );
  const lastOrder = execution.transcript[execution.transcript.length - 1]?.order ?? 0;

  // Changes to the project's file made elsewhere: the canvas, the Builder, a
  // coding agent, git. The room shows them where they happened.
  const lastOrderRef = useRef(lastOrder);
  lastOrderRef.current = lastOrder;
  useEffect(() => followWorkspace({
    onChange: (change) => {
      loadInfo();
      if (!projectId || change.project_id !== projectId) return;
      loadProject(projectId);
      if (change.kind !== 'edited') return;
      setChanges((current) => [...current, {
        id: crypto.randomUUID(), after: lastOrderRef.current, revision: change.revision, who: whoChanged(change),
      }]);
    },
    onResync: () => {
      loadInfo();
      if (projectId) loadProject(projectId);
    },
  }), [projectId, loadInfo, loadProject]);

  const projectRuns = useMemo(
    () => runs.filter((run) => run.project_id === projectId),
    [runs, projectId],
  );
  const waiting = projectRuns.filter((run) => runBucket(run) === 'waiting').length;
  useEffect(() => { tellHost({ waiting }); }, [waiting]);

  // Pick up the conversation already going on in this project, once.
  useEffect(() => {
    if (!projectId || attachedFor.current === projectId || live.liveRun) return;
    const going = projectRuns.find((run) => !ended(run.status));
    if (!going) return;
    attachedFor.current = projectId;
    live.attach(going.id).catch(() => {});
    // `live.attach` is stable.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [projectId, projectRuns, live.liveRun]);

  // Watch remembers when it was looked at: the next "while you were away"
  // counts from when this visit began.
  useEffect(() => {
    if (mode !== 'watch' || !projectId) return;
    const enteredAt = Date.now();
    return () => {
      writeSeen(storage(), projectId, enteredAt);
      setSeenAt(enteredAt);
    };
  }, [mode, projectId]);

  // Keep the newest line in view unless the person has scrolled back.
  const pinned = useRef(true);
  useEffect(() => {
    const el = feed.current;
    if (el && pinned.current) el.scrollTop = el.scrollHeight;
  }, [execution.transcript.length, builder.view.turns, changes.length, mode, preparing]);

  const targets = useMemo(() => targetsOf(project, workflow), [project, workflow]);
  const talkTargets = targets.filter((candidate) => !candidate.builder);
  const currentTarget: Target = mode === 'build'
    ? BUILDER_TARGET
    : target && !target.builder
      ? target
      : talkTargets.find((candidate) => candidate.key === live.liveRun?.entrypoint_id) ?? talkTargets[0] ?? BUILDER_TARGET;
  const suggestions = suggestionsFor(draft, targets);

  const talk = async (text: string, to: Target) => {
    if (!projectId) return;
    const current = live.liveRun;
    const reusable = current && !ended(current.status) && current.project_id === projectId && current.entrypoint_id === to.key;
    // A turn in progress takes the message as steering, as the canvas does,
    // rather than queuing a new turn behind it.
    if (reusable && execution.status === 'running') {
      await live.steer(text);
      return;
    }
    let runTo: LocalRunRecord | undefined;
    if (!reusable) {
      setPreparing('Building the agent. The first build can take a minute.');
      await refreshProject(projectId);
      runTo = await buildAndStart(projectId, {
        entrypointId: to.key,
        onStarting: () => setPreparing('Starting the agent…'),
      });
      live.begin(runTo);
      setPreparing(null);
      refreshRuns();
    }
    await live.send(text, runTo);
    refreshRuns();
  };

  const runCommand = async (name: 'new' | 'test' | 'stop') => {
    if (name === 'new') {
      live.clear();
      attachedFor.current = projectId;
      setMode('talk');
      setNotice('Your next message starts a new conversation.');
      return;
    }
    if (name === 'stop') {
      if (live.liveRun && !ended(live.liveRun.status)) live.setLiveRun(await canonicalApi.stopRun(live.liveRun.id));
      refreshRuns();
      return;
    }
    if (!projectId) return;
    setTesting(true);
    setMode('watch');
    try {
      setReport(await testsApi.run(projectId));
    } finally {
      setTesting(false);
    }
  };

  /** A suggested first message, sent as if typed to the current target. */
  const sendStarter = async (text: string) => {
    if (sending || currentTarget.builder) return;
    setSending(true);
    setNotice(null);
    try {
      setMode('talk');
      await talk(text, currentTarget);
    } catch (err) {
      setPreparing(null);
      setNotice(err instanceof Error ? err.message : String(err));
    } finally {
      setSending(false);
    }
  };

  const submit = async () => {
    const composed = parseComposer(draft, targets);
    if (!composed || sending) return;
    setSending(true);
    setNotice(null);
    const typed = draft;
    setDraft('');
    try {
      if (composed.kind === 'command') {
        await runCommand(composed.name);
        return;
      }
      const to = composed.target ?? currentTarget;
      if (to.builder) {
        setMode('build');
        if (!(await builder.submit(composed.text))) setDraft(typed);
        return;
      }
      if (composed.target) setTarget(composed.target);
      setMode('talk');
      await talk(composed.text, to);
    } catch (err) {
      setPreparing(null);
      setNotice(err instanceof Error ? err.message : String(err));
    } finally {
      setSending(false);
    }
  };

  const accept = (suggestion: Suggestion) => {
    if (suggestion.kind === 'target') {
      setDraft('');
      if (suggestion.target.builder) setMode('build');
      else {
        setTarget(suggestion.target);
        if (mode === 'build') setMode('talk');
      }
    } else {
      setDraft(suggestion.insert);
    }
    composer.current?.focus();
  };

  const openRun = async (run: RunSummary) => {
    setMode('talk');
    attachedFor.current = projectId;
    try {
      await live.attach(run.id);
    } catch (err) {
      setNotice(err instanceof Error ? err.message : String(err));
    }
  };

  /** Continue an ended conversation: a new run, told what was said, which
   *  then replaces this one on screen. */
  const continueRun = async (id: string) => {
    setNotice(null);
    setPreparing('Starting the agent with the earlier conversation…');
    try {
      const continued = await canonicalApi.continueRun(id);
      await live.attach(continued.run_id);
    } catch (err) {
      setNotice(err instanceof Error ? err.message : String(err));
    } finally {
      setPreparing(null);
    }
    refreshRuns();
  };

  const openCanvas = () => {
    if (!projectId) return;
    if (QUERY.embed) tellHost({ action: 'openCanvas', project: projectId });
    else window.open(`/?project=${encodeURIComponent(projectId)}`, '_blank', 'noopener');
  };

  const agentName = (nodeId: string | undefined) =>
    project?.workflows[workflow]?.nodes.find((node) => node.id === nodeId)?.label ?? 'Agent';

  const projects = info?.projects ?? [];
  const steps = stripSteps(project, workflow, execution);
  const meter = mode === 'build'
    ? (builder.view.budget > 0 ? formatUsage(builder.view.tokens, builder.view.budget) : null)
    : tokenLine(live.liveRun?.tokens_used ?? 0, live.liveRun?.max_tokens);
  const meterFraction = mode === 'build'
    ? (builder.view.budget > 0 ? builder.view.tokens / builder.view.budget : 0)
    : (live.liveRun?.max_tokens ? (live.liveRun.tokens_used ?? 0) / live.liveRun.max_tokens : 0);

  return (
    <div className={`room${QUERY.embed ? ' embedded' : ''}`}>
      <header className="room-head">
        <div className="room-title">
          <label className="room-project">
            <span className="sr-only">Project</span>
            <select value={projectId ?? ''} onChange={(event) => setProjectId(event.target.value || null)} aria-label="Project">
              {projects.length === 0 && <option value="">No projects yet</option>}
              {projects.map((candidate) => <option key={candidate.id} value={candidate.id}>{candidate.name}</option>)}
            </select>
          </label>
          <div className="room-modes" role="group" aria-label="Mode">
            <button type="button" aria-pressed={mode === 'talk'} onClick={() => setMode('talk')}>Talk</button>
            <button type="button" aria-pressed={mode === 'build'} onClick={() => setMode('build')}>
              Build{builder.working && <span className="room-dot" aria-label="working" />}
            </button>
            <button type="button" aria-pressed={mode === 'watch'} onClick={() => setMode('watch')}
              aria-label={waiting > 0 ? `Watch, ${waiting} waiting` : 'Watch'}>
              Watch{waiting > 0 && <span className="room-badge" aria-hidden="true">{waiting}</span>}
            </button>
          </div>
        </div>
        {mode === 'talk' && steps.length > 0 && (
          <div className="room-strip" role="img"
            aria-label={`Run steps: ${steps.map((step) => `${step.label} ${step.state === 'idle' ? '' : step.state}`.trim()).join(', ')}`}>
            {steps.map((step, index) => (
              <span key={step.id} className="room-strip-item">
                {index > 0 && <span className={`room-wire${step.state === 'idle' ? '' : ' done'}`} />}
                <span className={`room-step ${step.state}`}>{step.label}</span>
              </span>
            ))}
            {live.liveRun && <span className="room-strip-meta">{ended(live.liveRun.status) ? 'ended' : stripStatus(steps, execution.status)}</span>}
          </div>
        )}
      </header>

      <div className="room-feed" ref={feed} aria-live="polite"
        onScroll={(event) => {
          const el = event.currentTarget;
          pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 48;
        }}>
        {notice && (
          <div className="room-notice" role="alert">
            <span>{notice}</span>
            <button type="button" aria-label="Dismiss" onClick={() => setNotice(null)}><Icon name="close" size={11} /></button>
          </div>
        )}
        {!projectId && info !== null && (
          <div className="room-empty">
            <b>No project here yet</b>
            <p>Create one with ADK Studio: New Project, or <code>adk-studio new</code>, and it shows up here.</p>
          </div>
        )}
        {projectId && mode === 'talk' && (
          <TalkFeed
            project={project}
            workflow={workflow}
            transcript={execution.transcript}
            pendingInterruptId={execution.pendingInterrupt?.id ?? null}
            changes={changes}
            target={currentTarget}
            onStarter={(text) => void sendStarter(text)}
            hasRun={live.liveRun !== null}
            runEnded={ended(live.liveRun?.status)}
            preparing={preparing}
            agentName={agentName}
            runId={live.liveRun?.id ?? null}
            onTeach={async (exchange, correction) => {
              const handed = await builder.submit(teachMessage(exchange, correction));
              if (handed) setMode('build');
              return handed;
            }}
            onMakeTest={async (exchange) => {
              const handed = await builder.submit(testMessage(exchange));
              if (handed) setMode('build');
              return handed;
            }}
            onSendForm={live.liveRun && !ended(live.liveRun.status)
              ? async (payload) => {
                await canonicalApi.sendForm(live.liveRun!.id, payload);
                refreshRuns();
              }
              : undefined}
            onDecide={async (callId, allow, reason) => {
              try {
                await live.decide(callId, allow, reason);
                refreshRuns();
              } catch (err) {
                setNotice(err instanceof Error ? err.message : String(err));
              }
            }}
            onAnswer={async (interruptId, text) => {
              if (!live.liveRun) return;
              try {
                await canonicalApi.answerRunInterrupt(live.liveRun.id, interruptId, { text });
                live.setLiveRun(await canonicalApi.resumeRun(live.liveRun.id));
              } catch (err) {
                setNotice(err instanceof Error ? err.message : String(err));
              }
            }}
            onKeep={(id) => setChanges((current) => current.filter((change) => change.id !== id))}
            onReview={openCanvas}
            onNew={() => void runCommand('new')}
            onContinue={live.liveRun ? () => void continueRun(live.liveRun!.id) : undefined}
          />
        )}
        {projectId && mode === 'build' && (
          <BuildFeed builder={builder} onSuggest={(text) => void builder.submit(text)} />
        )}
        {projectId && mode === 'watch' && (
          <WatchFeed
            project={project}
            workflow={workflow}
            runs={projectRuns}
            seenAt={seenAt}
            report={report}
            testing={testing}
            onDecide={async (run, callId, allow, reason) => {
              try {
                await canonicalApi.decideToolCall(run.id, callId, allow, reason);
              } catch (err) {
                setNotice(err instanceof Error ? err.message : String(err));
              }
              refreshRuns();
            }}
            onOpen={(run) => void openRun(run)}
            onOpenRunId={(id) => void openRun({ id } as RunSummary)}
            onRunTests={() => void runCommand('test')}
            onAskBuilder={(text) => { setMode('build'); setDraft(text); composer.current?.focus(); }}
          />
        )}
      </div>

      <form className="room-compose" onSubmit={(event) => { event.preventDefault(); void submit(); }}>
        {suggestions.length > 0 && (
          <div className="room-suggest" role="list" aria-label="Suggestions">
            {suggestions.map((suggestion) => (
              <button type="button" role="listitem" key={suggestion.label} onClick={() => accept(suggestion)}>
                <b>{suggestion.label}</b><span>{suggestion.hint}</span>
              </button>
            ))}
          </div>
        )}
        <textarea
          ref={composer}
          value={draft}
          rows={2}
          aria-label={mode === 'build' ? 'Message the Builder' : `Message ${currentTarget.label}`}
          placeholder={mode === 'build'
            ? (builder.working ? 'Steer the Builder while it works…' : 'Tell the Builder what to change…')
            : `Message ${currentTarget.label}…`}
          onChange={(event) => setDraft(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === 'Tab' && suggestions[0] && !event.shiftKey) {
              event.preventDefault();
              accept(suggestions[0]);
            } else if (event.key === 'Enter' && !event.shiftKey) {
              event.preventDefault();
              void submit();
            }
          }}
        />
        <div className="room-compose-foot">
          <label className="room-to">
            <span>To</span>
            <select
              value={currentTarget.key}
              aria-label="Send to"
              onChange={(event) => {
                const chosen = targets.find((candidate) => candidate.key === event.target.value);
                if (!chosen) return;
                if (chosen.builder) setMode('build');
                else {
                  setTarget(chosen);
                  if (mode === 'build') setMode('talk');
                }
              }}
            >
              {targets.map((candidate) => <option key={candidate.key} value={candidate.key}>{candidate.label}</option>)}
            </select>
          </label>
          <span className="room-keys">@ who · / commands</span>
          <span className="grow" />
          {meter && (
            <span className="room-meter" title="Tokens spent">
              <span className="room-meter-bar" aria-hidden="true"><i style={{ width: `${Math.min(100, meterFraction * 100)}%` }} /></span>
              {meter}
            </span>
          )}
          {mode === 'build' && builder.working
            ? <button type="button" className="btn deny" onClick={builder.stop}><Icon name="stop" size={11} /> Stop</button>
            : null}
          <button type="submit" className="btn primary" disabled={sending || draft.trim() === ''}>
            {mode === 'build' && builder.working ? 'Steer' : 'Send'}
          </button>
        </div>
      </form>
    </div>
  );
}

/* ---- Talk ---- */

interface TalkProps {
  project: Project | null;
  workflow: string;
  transcript: TranscriptItem[];
  pendingInterruptId: string | null;
  changes: ProjectChange[];
  target: Target;
  hasRun: boolean;
  runEnded: boolean;
  preparing: string | null;
  agentName: (nodeId: string | undefined) => string;
  onDecide: (callId: string, allow: boolean, reason: string) => Promise<void>;
  onAnswer: (interruptId: string, text: string) => Promise<void>;
  /** Send a form an agent drew; absent when there is no run to send it to. */
  onSendForm?: ((payload: FormSendPayload) => Promise<void>) | undefined;
  /** The run on screen, which teaching replays; absent before the first message. */
  runId?: string | null | undefined;
  /** Hand a wrong reply and what it should have been to the Builder. */
  onTeach?: ((exchange: Exchange, correction: string) => Promise<boolean>) | undefined;
  /** Ask the Builder to keep an exchange as a test. */
  onMakeTest?: ((exchange: Exchange) => Promise<boolean>) | undefined;
  onKeep: (id: string) => void;
  onReview: () => void;
  onNew: () => void;
  /** Pick the ended conversation up again in a new run that remembers it. */
  onContinue?: (() => void) | undefined;
  /** Send one of the entrypoint's suggested first messages. */
  onStarter?: ((text: string) => void) | undefined;
}

function TalkFeed(props: TalkProps) {
  const { project, transcript, changes, target, hasRun, runEnded, preparing } = props;
  const items: { order: number; key: string; node: JSX.Element }[] = [];
  let firstYou = true;
  let asked = '';
  for (const item of transcript) {
    items.push({ order: item.order, key: item.id, node: <TalkItem key={item.id} {...props} item={item} asked={asked} first={item.role === 'user' && firstYou} /> });
    if (item.role === 'user') {
      firstYou = false;
      asked = item.text;
    }
  }
  for (const change of changes) {
    items.push({
      order: change.after + 0.5,
      key: change.id,
      node: (
        <div key={change.id} className="room-event">
          <Icon name="diff" size={13} />
          <span>{change.who} changed the project{change.revision ? ` · revision ${change.revision}` : ''}</span>
          <span className="grow" />
          <button type="button" className="btn" onClick={props.onReview}>Review</button>
          <button type="button" className="btn" onClick={() => props.onKeep(change.id)}>Keep</button>
        </div>
      ),
    });
  }
  items.sort((left, right) => left.order - right.order);
  return (
    <>
      {!hasRun && !preparing && (
        <div className="room-empty">
          <b>Talk to {project?.name ?? 'your agents'}</b>
          <p>
            Your message goes to <b>{target.label}</b>. The first one builds the agent, which can take a minute.
            Each agent answers as itself; tool calls, and anything that needs you, show here as they happen.
          </p>
          {target.starters.length > 0 && props.onStarter && (
            <div className="room-starters" role="group" aria-label="Try saying">
              <span>Try saying</span>
              {target.starters.map((starter) => (
                <button key={starter} type="button" className="room-starter" onClick={() => props.onStarter?.(starter)}>{starter}</button>
              ))}
            </div>
          )}
        </div>
      )}
      {items.map((entry) => entry.node)}
      {preparing && (
        <div className="room-preparing" role="status"><span className="room-dots" aria-hidden="true"><i /><i /><i /></span>{preparing}</div>
      )}
      {runEnded && (
        <div className="room-event">
          <span>This conversation has ended.</span>
          <span className="grow" />
          {props.onContinue && (
            <button type="button" className="btn primary" onClick={props.onContinue}
              title="A new run of the agent, told everything said here">Continue it</button>
          )}
          <button type="button" className="btn" onClick={props.onNew}>New conversation</button>
        </div>
      )}
    </>
  );
}

function TalkItem({ item, first, asked, project, workflow, target, pendingInterruptId, agentName, onDecide, onAnswer, onSendForm, runEnded, runId, onTeach, onMakeTest }:
  TalkProps & { item: TranscriptItem; first: boolean; asked: string }) {
  const [answer, setAnswer] = useState('');
  const [teaching, setTeaching] = useState(false);
  const [correction, setCorrection] = useState('');
  const [handing, setHanding] = useState(false);
  const exchange: Exchange | null = runId && asked && item.text.trim()
    ? { runId, agent: item.label, asked, answered: item.text }
    : null;
  switch (item.role) {
    case 'user':
      return (
        <div className="room-you">
          {first && <span className="room-to-line">to {target.builder ? 'Builder' : target.label}</span>}
          {item.text}
        </div>
      );
    case 'agent': {
      const kind = agentKindOf(project, workflow, item.nodeId);
      return (
        <div className="room-msg">
          <Avatar color={kindColor(kind)} icon={kind === 'llm_conditional' || kind === 'conditional' ? 'router' : 'agent'} />
          <div className="room-msg-body">
            <div className="room-who">{item.label}{kind && <small>{kind.replace('_', ' ')}</small>}</div>
            <Markdown className="room-text" text={item.text} />
            {exchange && onTeach && onMakeTest && (
              <div className={`room-hover-bar${teaching ? ' open' : ''}`}>
                <button type="button" aria-pressed={teaching} onClick={() => setTeaching((open) => !open)}>Not right?</button>
                <button type="button" disabled={handing} onClick={async () => {
                  setHanding(true);
                  await onMakeTest(exchange);
                  setHanding(false);
                }}>Make this a test</button>
              </div>
            )}
            {exchange && onTeach && teaching && (
              <form className="room-teach" onSubmit={async (event) => {
                event.preventDefault();
                if (!correction.trim()) return;
                setHanding(true);
                if (await onTeach(exchange, correction)) {
                  setTeaching(false);
                  setCorrection('');
                }
                setHanding(false);
              }}>
                <label htmlFor={`teach-${item.id}`}>What should {item.label} have done?</label>
                <textarea id={`teach-${item.id}`} rows={2} value={correction} autoFocus
                  placeholder="Say a person approves refunds first; never say it is done."
                  onChange={(event) => setCorrection(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === 'Escape') setTeaching(false);
                    if (event.key === 'Enter' && !event.shiftKey) {
                      event.preventDefault();
                      event.currentTarget.form?.requestSubmit();
                    }
                  }} />
                <p className="room-hint">The Builder changes {item.label}, replays this conversation on the change, and keeps it as a test when the new answer is right. You review the change before it stays.</p>
                <div className="room-teach-actions">
                  <button type="button" className="btn" onClick={() => setTeaching(false)}>Cancel</button>
                  <button type="submit" className="btn primary" disabled={handing || !correction.trim()}>Teach {item.label}</button>
                </div>
              </form>
            )}
          </div>
        </div>
      );
    }
    case 'thinking':
      return (
        <details className="room-think">
          <summary>{item.label}</summary>
          <p>{item.text}</p>
        </details>
      );
    case 'tool':
      return (
        <div className="room-step-line">
          <span aria-hidden="true">{item.label === 'Tool call' ? '→' : '←'}</span>
          <span>{item.text}</span>
          <small>{agentName(item.nodeId)}</small>
        </div>
      );
    case 'approval':
      return item.approval
        ? <div className="room-indent"><ApprovalCard approval={item.approval} agent={agentName(item.nodeId)} onDecide={onDecide} /></div>
        : null;
    case 'drawn':
      return item.drawn
        ? (
          <div className="room-indent">
            <DrawnCard
              envelope={item.drawn}
              agent={agentName(item.nodeId)}
              superseded={item.superseded ?? false}
              {...(onSendForm && !runEnded ? { onSend: onSendForm } : {})}
            />
          </div>
        )
        : null;
    case 'interrupt': {
      const open = item.interruptId === pendingInterruptId;
      return (
        <div className={`room-card${open ? ' held' : ''}`}>
          <div className="room-card-head">{item.label}</div>
          <div className="room-card-body">
            <p>{item.text}</p>
            {open && item.interruptId && (
              <form className="room-card-actions" onSubmit={(event) => {
                event.preventDefault();
                if (answer.trim()) void onAnswer(item.interruptId!, answer.trim()).then(() => setAnswer(''));
              }}>
                <input value={answer} onChange={(event) => setAnswer(event.target.value)} aria-label="Your answer" placeholder="Your answer" />
                <button type="submit" className="btn primary" disabled={!answer.trim()}>Answer</button>
              </form>
            )}
          </div>
        </div>
      );
    }
    case 'error':
      return <div className="room-error" role="alert"><b>{item.label}</b> {item.text}</div>;
  }
}

/* ---- Build ---- */

function BuildFeed({ builder, onSuggest }: { builder: ReturnType<typeof useBuilderSession>; onSuggest: (text: string) => void }) {
  const { availability, view, working, failure } = builder;
  if (availability === undefined) return <div className="room-empty"><p>Checking the Builder…</p></div>;
  if (availability === null) return <div className="room-empty"><p>The Builder is not available on this host.</p></div>;
  if (!availability.available) {
    return (
      <div className="room-empty">
        <b>The Builder needs a model to work with</b>
        <p>{availability.reason}</p>
        <p>Everything else works without one: talking to scripted agents, checks and tests.</p>
      </div>
    );
  }
  return (
    <>
      {view.turns.length === 0 && (
        <div className="room-empty">
          <b>Tell the Builder what to change</b>
          <p>It edits the same project file as the canvas, shows each step, and stops inside its token budget. Its changes are yours to keep or revert.</p>
          <div className="room-chips">
            {BUILD_SUGGESTIONS.map((suggestion) => (
              <button key={suggestion} type="button" className="chip" onClick={() => onSuggest(suggestion)}>{suggestion}</button>
            ))}
          </div>
        </div>
      )}
      {view.plan.length > 0 && (
        <div className="room-msg">
          <Avatar color={kindColor('builder')} icon="spark" />
          <div className="room-msg-body">
            <div className="room-who">Builder<small>plan</small></div>
            <ul className="room-checks">
              {view.plan.map((step, index) => (
                <li key={index} className={step.status}>
                  <span className="room-check" aria-hidden="true">{step.status === 'done' ? <Icon name="check" size={9} /> : null}</span>
                  <span>{step.title}</span>
                  <span className="sr-only">{step.status}</span>
                </li>
              ))}
            </ul>
          </div>
        </div>
      )}
      {view.turns.map((turn, index) => {
        if (turn.kind === 'user') {
          return <div key={index} className="room-you">{index === 0 && <span className="room-to-line">to Builder{turn.steered ? ' · while it worked' : ''}</span>}{turn.text}</div>;
        }
        if (turn.kind === 'builder') {
          return (
            <div key={index} className="room-msg">
              <Avatar color={kindColor('builder')} icon="spark" />
              <div className="room-msg-body"><div className="room-who">Builder</div><Markdown className="room-text" text={turn.text} /></div>
            </div>
          );
        }
        if (turn.kind === 'handoff') {
          return (
            <div key={index} className="room-indent">
              <HandoffCard task={turn.task} files={turn.files}
                onSend={QUERY.embed ? () => tellHost({ action: 'handoff', task: turn.task }) : undefined} />
            </div>
          );
        }
        if (turn.kind === 'tool') {
          return (
            <div key={index} className={`room-step-line${turn.ok === false ? ' refused' : ''}`}>
              <span aria-hidden="true">{turn.result === null ? '…' : turn.ok ? '✓' : '×'}</span>
              <span>{turn.summary}{turn.result !== null && <em> · {turn.result}</em>}</span>
            </div>
          );
        }
        return <div key={index} className={turn.failed ? 'room-error' : 'room-note'}>{turn.text}</div>;
      })}
      {working && <div className="room-preparing" role="status"><span className="room-dots" aria-hidden="true"><i /><i /><i /></span>Working</div>}
      {failure && <div className="room-error" role="alert">{failure}</div>}
    </>
  );
}

/* ---- Watch ---- */

interface WatchProps {
  project: Project | null;
  workflow: string;
  runs: RunSummary[];
  seenAt: number | null;
  report: TestReport | null;
  testing: boolean;
  onDecide: (run: RunSummary, callId: string, allow: boolean, reason: string) => Promise<void>;
  onOpen: (run: RunSummary) => void;
  onRunTests: () => void;
  onAskBuilder: (text: string) => void;
  /** Open a run by its id (a scheduled run). */
  onOpenRunId?: (id: string) => void;
}

function WatchFeed({ project, workflow, runs, seenAt, report, testing, onDecide, onOpen, onRunTests, onAskBuilder, onOpenRunId }: WatchProps) {
  // Frozen for this visit, so the summary does not tick while it is read.
  const [now] = useState(() => Date.now());
  const summary = watchSummary(runs, seenAt, report, now);
  const held = runs.filter((run) => runBucket(run) === 'waiting');
  const failing = (report?.suites ?? []).flatMap((suite) => suite.cases
    .filter((testCase) => testCase.outcome === 'failed')
    .map((testCase) => ({ suite: suite.name, ...testCase })));
  return (
    <>
      <div className="room-card">
        <div className="room-card-head">{summary.title}</div>
        <div className="room-card-body">
          <ul className="room-list">{summary.lines.map((line) => <li key={line}>{line}</li>)}</ul>
        </div>
      </div>

      {held.flatMap((run) => (run.held_tool_calls ?? []).map((call) => (
        <ApprovalCard
          key={`${run.id}:${call.call_id}`}
          approval={{ callId: call.call_id, name: call.name, arguments: call.arguments, state: 'waiting' }}
          agent={heldAgentName(call.node, project, workflow, run.entrypoint_name)}
          onDecide={(callId, allow, reason) => onDecide(run, callId, allow, reason)}
        />
      )))}
      {held.filter((run) => run.pending_interrupt).map((run) => (
        <div key={`${run.id}:interrupt`} className="room-card held">
          <div className="room-card-head">{run.entrypoint_name} is waiting for your answer</div>
          <div className="room-card-body room-card-actions">
            <span className="grow">{runActivity(run)}</span>
            <button type="button" className="btn primary" onClick={() => onOpen(run)}>Answer in Talk</button>
          </div>
        </div>
      ))}

      {(testing || failing.length > 0) && (
        <div className={`room-card${failing.length > 0 ? ' failing' : ''}`}>
          <div className="room-card-head">
            {testing ? 'Running the tests…' : `${failing.length === 1 ? '1 test is' : `${failing.length} tests are`} failing`}
          </div>
          {!testing && (
            <div className="room-card-body">
              <ul className="room-list">
                {failing.map((testCase) => (
                  <li key={testCase.id}><b>{testCase.name}</b>{testCase.regressed ? ' (regression)' : ''}: {testCase.reasons[0] ?? 'failed'}</li>
                ))}
              </ul>
              <div className="room-card-actions">
                <button type="button" className="btn" onClick={onRunTests}>Run the tests again</button>
                <button type="button" className="btn primary" onClick={() => onAskBuilder(
                  `The test "${failing[0]!.name}" fails: ${failing[0]!.reasons[0] ?? 'it does not pass'}. Fix the project so it passes.`,
                )}>Ask the Builder</button>
              </div>
            </div>
          )}
        </div>
      )}
      {!testing && report && failing.length === 0 && (
        <div className="room-event"><Icon name="check" size={12} /><span>Tests: {summaryLine(report.totals)}{report.from_history ? ' · last session' : ''}</span>
          <span className="grow" /><button type="button" className="btn" onClick={onRunTests}>Run again</button></div>
      )}

      {QUERY.project !== null || project ? (
        <Schedules
          projectId={project?.id ?? QUERY.project ?? ''}
          entrypoints={targetsOf(project, workflow).filter((target) => !target.builder).map((target) => target.label)}
          {...(onOpenRunId ? { onOpenRun: onOpenRunId } : {})}
        />
      ) : null}

      {runs.length > 0 && <div className="room-section">Conversations</div>}
      {runs.map((run) => {
        const state = runState(run);
        return (
          <button key={run.id} type="button" className="room-proc" onClick={() => onOpen(run)}>
            <span className="room-proc-top"><b>{run.entrypoint_name}</b><span className={`room-proc-state ${state.tone}`}>{state.word}</span></span>
            <span className="room-proc-line">{runActivity(run)} · {new Date(run.started_at).toLocaleString([], { dateStyle: 'short', timeStyle: 'short' })}</span>
          </button>
        );
      })}
    </>
  );
}
