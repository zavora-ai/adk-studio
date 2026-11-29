/** What the Inspect tab shows about the run that is live for this project:
 *  how much of its token budget it has used, and a way to tell the running
 *  turn something without starting it again. */

import { useState } from 'react';
import './runs.css';
import { budgetView, steerNote, type SteerStatus } from './runs';

/** A message this window sent to the running turn, and how far it got. */
export interface SentSteer {
  text: string;
  status: SteerStatus;
}

interface Props {
  tokensUsed: number;
  maxTokens: number | null;
  /** A turn is in flight, so there is something to steer. */
  turnRunning: boolean;
  /** The most recent steering message, if one was sent. */
  lastSteer: SentSteer | null;
  locale?: string | undefined;
  /** Resolves when the host has answered; rejects with the reason it refused. */
  onSteer: (text: string) => Promise<void>;
}

export function RunPanel({ tokensUsed, maxTokens, turnRunning, lastSteer, locale, onSteer }: Props) {
  const [text, setText] = useState('');
  const [sending, setSending] = useState(false);
  const [refusal, setRefusal] = useState<string | null>(null);
  const budget = budgetView(tokensUsed, maxTokens, locale);
  const note = lastSteer ? steerNote(lastSteer.status) : null;

  const send = async () => {
    const message = text.trim();
    if (!message || sending || !turnRunning) return;
    setSending(true);
    setRefusal(null);
    try {
      await onSteer(message);
      setText('');
    } catch (error) {
      // The text stays in the box: a refused message is still theirs to send.
      setRefusal(error instanceof Error ? error.message : String(error));
    } finally {
      setSending(false);
    }
  };

  return (
    <>
      <div className="section run-budget">
        <h4>Budget <span className="emit">this run</span></h4>
        <div className="row">
          <span>Tokens used</span>
          <b className={`mono budget-${budget.tone}`}>{budget.label}</b>
        </div>
        {budget.fraction !== null && (
          <div
            className={`gtrack budget-track ${budget.tone}`}
            role="progressbar"
            aria-label="Token budget used"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(budget.fraction * 100)}
          >
            <div className="gfill" style={{ width: `${budget.fraction * 100}%` }} />
          </div>
        )}
        <p className={`hint${budget.tone === 'spent' ? ' warn' : ''}`}>{budget.note}</p>
      </div>

      <div className="section run-steer">
        <h4>Steer <span className="emit">the running turn</span></h4>
        <div className="field">
          <textarea
            aria-label="Message for the running turn"
            value={text}
            placeholder={turnRunning ? 'Tell the running turn what to take into account…' : 'No turn is running.'}
            onChange={(event) => setText(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) {
                event.preventDefault();
                void send();
              }
            }}
            disabled={!turnRunning || sending}
          />
        </div>
        <div className="actions">
          <button
            className="btn primary"
            onClick={() => void send()}
            disabled={!turnRunning || sending || !text.trim()}
          >
            Send to the running turn
          </button>
        </div>
        <p className="hint">Arrives between model calls. The run is not restarted.</p>
        {refusal && <p className="hint warn" role="alert">{refusal}</p>}
        {!refusal && lastSteer && note && (
          <p className={`hint${note.warn ? ' warn' : ''}`} aria-live="polite">
            “{lastSteer.text}” — {note.text}
          </p>
        )}
      </div>
    </>
  );
}
