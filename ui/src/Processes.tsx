/** The left panel's second face: every run the host is holding.
 *
 *  A row is one run. Clicking it opens that run's project and attaches the
 *  dock to it, so a run started an hour ago in another project is one click
 *  from its console. */

import './runs.css';
import {
  RUN_FILTERS, filterRuns, runActivity, runBucket, runCounts, runState,
  type RunFilter, type RunSummary,
} from './runs';

export type LeftMode = 'palette' | 'processes';

interface ToggleProps {
  mode: LeftMode;
  onMode: (mode: LeftMode) => void;
  /** Runs waiting for the person, shown on the Processes button. */
  waiting: number;
}

/** Palette / Processes, in the panel head. Shown only where the host can list
 *  runs; without it the head keeps its plain title. */
export function LeftModeToggle({ mode, onMode, waiting }: ToggleProps) {
  return (
    <span className="vt words" role="group" aria-label="Left panel">
      <button aria-pressed={mode === 'palette'} onClick={() => onMode('palette')}>Palette</button>
      <button aria-pressed={mode === 'processes'} onClick={() => onMode('processes')}>
        Processes
        {waiting > 0 && <span className="nd warn" aria-label={`${waiting} waiting for you`} />}
      </button>
    </span>
  );
}

interface Props {
  runs: RunSummary[];
  filter: RunFilter;
  onFilter: (filter: RunFilter) => void;
  /** The run the dock is attached to, if any. */
  attachedRunId: string | null;
  busy: boolean;
  onOpen: (run: RunSummary) => void;
  onClearFinished: () => void;
  toggle: React.ReactNode;
}

const startedAt = (iso: string): string => {
  const date = new Date(iso);
  return Number.isNaN(date.getTime())
    ? ''
    : date.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
};

export function Processes({
  runs, filter, onFilter, attachedRunId, busy, onOpen, onClearFinished, toggle,
}: Props) {
  const counts = runCounts(runs);
  const shown = filterRuns(runs, filter);

  return (
    <>
      <div className="phead">
        {toggle}
        <button
          className="gtog proc-clear"
          onClick={onClearFinished}
          disabled={busy || counts.finished === 0}
          title="Remove finished runs from this list. Their sessions are stopped."
        >
          clear finished
        </button>
      </div>

      <div className="pfil" role="group" aria-label="Filter runs">
        {RUN_FILTERS.map(({ key, label }) => (
          <button key={key} className="pf" aria-pressed={filter === key} onClick={() => onFilter(key)}>
            {label}<span className="c">{counts[key]}</span>
          </button>
        ))}
      </div>

      <div className="scroll">
        {shown.map((run) => {
          const state = runState(run);
          const time = startedAt(run.started_at);
          return (
            <button
              key={run.id}
              className={`proc${run.id === attachedRunId ? ' attached' : ''}`}
              onClick={() => onOpen(run)}
              disabled={busy}
              title={`Open ${run.project_name} and show this run in the console`}
            >
              <span className="proc-top">
                <span className="proc-name">
                  <b>{run.project_name}</b>
                  <span className="proc-entry"> · {run.entrypoint_name}</span>
                </span>
                <span className={`proc-state ${state.tone}`}>{state.word}</span>
              </span>
              <span className="proc-line">
                <span>{runActivity(run)}</span>
                {time && <span className="proc-time">{time}</span>}
              </span>
              {runBucket(run) === 'waiting' && (
                <span className="proc-go">Answer in the console ↗</span>
              )}
            </button>
          );
        })}
        {shown.length === 0 && (
          <div className="empty">
            {runs.length === 0
              ? 'Nothing has run yet. Press Run and it appears here.'
              : filter === 'waiting'
                ? 'Nothing is waiting for you.'
                : `No ${filter} runs.`}
          </div>
        )}
      </div>
    </>
  );
}
