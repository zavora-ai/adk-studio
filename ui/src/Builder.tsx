/** The Builder tab: ask an agent to change the project, and watch it work.
 *
 *  Left, the conversation: what you asked, each thing the builder did, and
 *  what it said. Right, its plan and what it has spent. What it writes lands on
 *  the canvas as a change to review, exactly like an edit made on disk, so
 *  nothing here needs an "apply" button: Keep and Revert are in the banner.
 *
 *  A message sent while the builder is working steers the turn in progress
 *  instead of waiting for it to finish.
 */

import { HandoffCard } from './HandoffCard';
import { Markdown } from './Markdown';
import { useEffect, useRef, useState } from 'react';
import { Icon } from './Icon';
import { formatUsage } from './builderClient';
import { useBuilderSession } from './useBuilderSession';

interface Props {
  projectId: string;
  /** Tell the dock whether the builder is working, for the tab's dot. */
  onWorking: (working: boolean) => void;
  /** A request to send as soon as the panel is ready, such as the brief from
   *  the New project screen. A new `nonce` is a new request. */
  kickoff?: { nonce: number; message: string } | null;
}

const SUGGESTIONS = [
  'Add an agent that handles refund requests',
  'Give every agent a clearer instruction',
  'Fix the findings',
];

export function Builder({ projectId, onWorking, kickoff = null }: Props) {
  const { availability, sessionId, view, working, sending, failure, submit: send, stop } = useBuilderSession(projectId);
  const [draft, setDraft] = useState('');
  const transcript = useRef<HTMLDivElement | null>(null);

  useEffect(() => { onWorking(working); }, [working, onWorking]);

  // Keep the newest line in view while the builder is talking.
  useEffect(() => {
    const el = transcript.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [view.turns]);

  const submit = async (text: string) => {
    if (await send(text)) setDraft('');
  };

  // Send a queued request once, when the builder is known to be usable.
  const sentKickoff = useRef<number | null>(null);
  useEffect(() => {
    if (!kickoff || !availability?.available || sentKickoff.current === kickoff.nonce) return;
    sentKickoff.current = kickoff.nonce;
    void submit(kickoff.message);
    // `submit` is recreated every render; the nonce is what makes this run once.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [kickoff, availability]);

  if (availability === undefined) return <div className="empty">Checking the builder…</div>;
  if (availability === null) {
    return <div className="empty">The builder is not available on this host.</div>;
  }
  if (!availability.available) {
    return (
      <div className="builder-setup">
        <b>The builder needs a model to work with</b>
        <p className="hint">{availability.reason}</p>
        <p className="hint">Everything else in Studio works without one: design, checks, and scripted test runs.</p>
      </div>
    );
  }

  const started = view.turns.length > 0;
  return (
    <div className="builder">
      <div className="builder-talk">
        <div className="builder-transcript" ref={transcript} aria-live="polite">
          {!started && (
            <div className="builder-intro">
              <b>Tell the builder what you want changed</b>
              <p className="hint">
                It edits the same project file the canvas does, shows its work as it goes, and stops
                inside a budget of {formatUsage(0, availability.token_budget).replace('0 of ', '')}.
                You keep or revert what it did.
                {availability.endpoint && <> It runs on {availability.model} at {availability.endpoint}.</>}
              </p>
              <div className="builder-suggestions">
                {SUGGESTIONS.map((suggestion) => (
                  <button key={suggestion} className="chip" onClick={() => void submit(suggestion)} disabled={sending}>
                    {suggestion}
                  </button>
                ))}
              </div>
            </div>
          )}
          {view.turns.map((turn, index) => {
            if (turn.kind === 'user') {
              return (
                <div key={index} className="turn user">
                  <b>{turn.steered ? 'You · steer' : 'You'}</b>
                  <span>{turn.text}</span>
                </div>
              );
            }
            if (turn.kind === 'builder') {
              return <div key={index} className="turn agent"><b>Builder</b><Markdown text={turn.text} /></div>;
            }
            if (turn.kind === 'handoff') {
              return <HandoffCard key={index} task={turn.task} files={turn.files} />;
            }
            if (turn.kind === 'tool') {
              return (
                <div key={index} className={`turn tool builder-tool${turn.ok === false ? ' failed' : ''}`}>
                  <b>{turn.result === null ? 'doing' : turn.ok ? 'done' : 'refused'}</b>
                  <span>
                    {turn.summary}
                    {turn.result !== null && <em> · {turn.result}</em>}
                  </span>
                </div>
              );
            }
            return (
              <div key={index} className={`turn builder-note${turn.failed ? ' error' : ''}`}>
                <span>{turn.text}</span>
              </div>
            );
          })}
          {working && <div className="builder-working" aria-hidden="true"><i /><i /><i /></div>}
        </div>
        {failure && <div className="builder-failure" role="alert">{failure}</div>}
        <form
          className="composer builder-composer"
          onSubmit={(event) => { event.preventDefault(); void submit(draft); }}
        >
          <input
            type="text"
            value={draft}
            onChange={(event) => setDraft(event.target.value)}
            aria-label={working ? 'Steer the builder while it works' : 'Ask the builder'}
            placeholder={working ? 'Steer the builder while it works…' : 'Ask the builder to change this project…'}
          />
          <button type="submit" className="btn primary" disabled={sending || draft.trim() === ''}>
            {working ? 'Steer' : 'Send'}
          </button>
          {working && sessionId && (
            <button type="button" className="btn deny" onClick={stop}>
              <Icon name="stop" size={11} /> Stop
            </button>
          )}
        </form>
      </div>

      <aside className="drawn builder-plan" aria-label="Builder plan">
        <div className="drawn-head">
          Plan
          <span>{availability.model}</span>
        </div>
        <div className="drawn-body">
          {view.plan.length === 0 && (
            <p className="hint" style={{ margin: 0 }}>The builder writes its plan here before it changes anything.</p>
          )}
          {view.plan.map((step, index) => (
            <div key={index} className={`row plan-step ${step.status}`}>
              <span>{step.title}</span>
              <span className="plan-status">{step.status === 'active' ? 'now' : step.status}</span>
            </div>
          ))}
          <div className="metrics">
            {view.state && (
              <span className={`metric${view.state === 'idle' ? ' g' : view.state === 'failed' || view.state === 'budget_spent' ? ' r' : ''}`}>
                {view.state === 'running' ? 'working' : view.state === 'idle' ? 'finished' : view.state.replace('_', ' ')}
              </span>
            )}
            {(view.tokens > 0 || view.budget > 0) && (
              <span className="metric">{formatUsage(view.tokens, view.budget)}</span>
            )}
          </div>
          {view.budget > 0 && (
            <div className="gtrack" style={{ margin: '8px 0 0' }} role="img" aria-label={`Budget used: ${formatUsage(view.tokens, view.budget)}`}>
              <div className="gfill" style={{ width: `${Math.min(100, (view.tokens / view.budget) * 100)}%` }} />
            </div>
          )}
        </div>
      </aside>
    </div>
  );
}
