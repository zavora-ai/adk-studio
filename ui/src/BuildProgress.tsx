/** What "Preparing target…" was hiding.
 *
 *  Run polls the build every 1.5s for up to fifteen minutes and showed none of
 *  it — a pill that read "Preparing target…" and then, in production, a bare
 *  "Permission denied". Every field here is already on the wire; it was simply
 *  discarded between polls.
 */

import { useEffect, useState } from 'react';
import type { ExternalVerification, PipelineBuildRecord } from './api';

interface Props {
  build: PipelineBuildRecord | null;
  /** The snapshot exists and the build is asked for. A local build answers
   *  only once it has compiled and checked the target, so until it answers,
   *  that is the step in progress. */
  requested?: boolean;
  /** Set once the build is done and the run itself is starting. */
  starting: boolean;
  /** The reason it stopped, if it did. */
  error: string | null;
  startedAt: number;
  onClose: () => void;
}

/** The five checks the builder runs against the target's protocol. */
const SMOKE: { key: keyof NonNullable<PipelineBuildRecord['evidence']>['protocol_smoke']; label: string }[] = [
  { key: 'handshake', label: 'Handshake' },
  { key: 'entrypoint_discovery', label: 'Entrypoints' },
  { key: 'scripted_turn', label: 'Scripted turn' },
  { key: 'cancellation', label: 'Cancellation' },
  { key: 'shutdown', label: 'Shutdown' },
];

const WHERE: Record<string, string> = {
  local: 'this server',
  enterprise: 'the Enterprise builder',
  external: 'your own CI',
};

/** The first step has no build status behind it: before the build record
 *  exists, Run is snapshotting the project and asking for a build. Measured at
 *  ~7.5s on a warm cache, which is the longest the dialog is ever blank — so it
 *  gets a step of its own rather than sitting on "Queued" saying nothing. */
const STEPS: { status: string | null; label: string }[] = [
  { status: null, label: 'Snapshotting the project' },
  { status: 'queued', label: 'Queued' },
  { status: 'building', label: 'Compiling and checking' },
  { status: 'succeeded', label: 'Verified' },
  { status: 'starting', label: 'Starting the agents' },
];

/** Which step is under way: the build's own status once there is a record,
 *  the compile while a local build is asked for and has not answered, and
 *  the start once the build is done. */
export function currentStep(status: string | null, requested: boolean, starting: boolean): number {
  // A verified build is followed at once by starting the run.
  if (starting || status === 'succeeded') return STEPS.findIndex((step) => step.status === 'starting');
  if (status === null) return requested ? STEPS.findIndex((step) => step.status === 'building') : 0;
  return STEPS.findIndex((step) => step.status === status);
}

/** External CI signs with a key it chose itself, so the most its evidence can
 *  be is self-attested. Say so plainly rather than let it read as verified. */
function externalEvidence(verification: ExternalVerification): string {
  return verification.status === 'self_attested'
    ? `Self-attested by your own CI (key ${verification.signing_key_id}). Enterprise did not build or verify it, so it cannot be previewed, released or deployed.`
    : `The evidence from your own CI failed these checks: ${verification.reasons.join(', ')}.`;
}

export function BuildProgress({ build, requested = false, starting, error, startedAt, onClose }: Props) {
  const status: string | null = build?.status ?? null;
  const failed = status === 'failed' || status === 'unverified' || !!error;
  // A cached build arrives already succeeded, so every earlier step is done.
  const reached = currentStep(status, requested, starting);
  // The clock moves on its own: the build may say nothing for a while.
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (failed) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [failed]);
  const elapsed = Math.max(0, Math.round((now - startedAt) / 1000));
  const where = build ? WHERE[build.effective_pipeline?.build_executor] ?? 'the builder' : null;

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        className="modal"
        role="dialog"
        aria-modal="true"
        aria-label="Preparing the run target"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="modal-head">
          <h3>{failed ? 'Run blocked' : starting ? 'Starting the run' : 'Preparing the target'}</h3>
          <span className="elapsed">{elapsed}s</span>
        </div>
        <div className="modal-body">

        {!build && !failed && (
          <p className="hint">
            {requested
              ? 'Compiling the agents, then checking that they start, answer and stop cleanly.'
              : 'Locking the project revision and requesting a build.'}
          </p>
        )}
        {where && (
          <p className="hint">
            Building on <b>{where}</b>.
            {build?.effective_pipeline?.run_location === 'local' && ' It will run here once verified.'}
          </p>
        )}

        {build?.external_verification && (
          <p className="hint warn">{externalEvidence(build.external_verification)}</p>
        )}

        <ol className="bsteps">
          {STEPS.map((step, i) => {
            const done = reached > i;
            const current = reached === i && !failed;
            return (
              <li key={step.status ?? 'snapshot'} className={done ? 'done' : current ? 'now' : ''}
                aria-current={current ? 'step' : undefined}>
                <span className="dot">{done ? '✓' : current ? '•' : ''}</span>
                {step.label}
              </li>
            );
          })}
        </ol>

        {/* Only meaningful once the builder has run them. */}
        {build?.evidence && (
          <div className="smoke">
            <span className="shead">Protocol checks</span>
            {SMOKE.map((c) => {
              const ok = build.evidence!.protocol_smoke[c.key];
              return (
                <span key={c.key} className={`scheck ${ok ? 'ok' : 'no'}`}>
                  {ok ? '✓' : '×'} {c.label}
                </span>
              );
            })}
            <span className={`scheck ${build.evidence.tests_passed ? 'ok' : 'no'}`}>
              {build.evidence.tests_passed ? '✓' : '×'} Tests
            </span>
          </div>
        )}

        {error && <p className="blocked">{error}</p>}
        </div>
        <div className="modal-actions">
          <button className="btn" onClick={onClose}>{failed ? 'Close' : 'Hide'}</button>
        </div>
      </div>
    </div>
  );
}
