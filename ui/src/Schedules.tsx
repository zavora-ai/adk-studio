/** The project's schedules in the agent sidebar's Watch tab: what each asks,
 *  when it runs next, how the last run went; and a short form to add one. */

import { useCallback, useEffect, useRef, useState } from 'react';
import {
  PRESETS, WEEKDAYS, cronFor, localTimeZone, schedulesApi, whenLocal,
  type Preset, type Schedule,
} from './schedulesModel';

interface Props {
  projectId: string;
  /** The project's entrypoints, by name. */
  entrypoints: string[];
  /** Open a run a schedule started. */
  onOpenRun?: (runId: string) => void;
}

const OUTCOME_WORDS = { completed: 'Answered', waiting: 'Waiting for you', failed: 'Failed' } as const;

/** A reply's start without its markdown marks, for a one-line preview. */
function plainText(text: string): string {
  return text.replace(/\*\*|__|`/g, '').replace(/^#+\s*/gm, '').replace(/\s+/g, ' ').trim();
}

export function Schedules({ projectId, entrypoints, onOpenRun }: Props) {
  const [schedules, setSchedules] = useState<Schedule[] | null>(null);
  const [loadProblem, setLoadProblem] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  // Only the newest answer counts: a slow one must not overwrite a newer one.
  const latest = useRef(0);

  const refresh = useCallback(() => {
    const asked = ++latest.current;
    schedulesApi.list()
      .then((all) => {
        if (asked !== latest.current) return;
        setLoadProblem(null);
        setSchedules(all.filter((schedule) => schedule.project_id === projectId));
      })
      .catch((err: unknown) => {
        if (asked !== latest.current) return;
        // Never the empty state: adding one then would look safe when it is not.
        setLoadProblem(err instanceof Error ? err.message : String(err));
      });
  }, [projectId]);
  useEffect(() => {
    refresh();
    // A scheduled run can finish while the tab is open.
    const timer = window.setInterval(refresh, 20_000);
    return () => window.clearInterval(timer);
  }, [refresh]);

  const act = async (id: string, work: () => Promise<unknown>) => {
    if (busy) return;
    setBusy(id);
    setProblem(null);
    try {
      await work();
    } catch (err) {
      setProblem(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(null);
    }
    refresh();
  };

  return (
    <>
      <div className="room-section room-section-row">
        <span>Schedules</span>
        {!adding && entrypoints.length > 0 && !loadProblem && (
          <button type="button" className="link" onClick={() => setAdding(true)}>Add a schedule</button>
        )}
      </div>
      {loadProblem && <p className="room-error" role="alert">The schedules could not be read: {loadProblem}</p>}
      {!loadProblem && schedules !== null && schedules.length === 0 && !adding && (
        <p className="room-hint">
          Have an agent work on its own: a morning brief, a weekly check. It runs while Studio is open, and anything
          that needs your approval waits here.
        </p>
      )}
      {adding && (
        <ScheduleForm projectId={projectId} entrypoints={entrypoints}
          onDone={() => { setAdding(false); refresh(); }} onCancel={() => setAdding(false)} />
      )}
      {problem && <p className="room-error" role="alert">{problem}</p>}
      {(schedules ?? []).map((schedule) => (
        <div key={schedule.id} className={`room-card schedule${schedule.enabled ? '' : ' paused'}`}>
          <div className="room-card-head">
            <span>{schedule.when}</span>
            {!schedule.enabled && <span className="room-proc-state">Paused</span>}
          </div>
          <div className="room-card-body">
            <p className="schedule-message">{schedule.message}</p>
            <p className="schedule-meta">
              {schedule.enabled && schedule.next_run ? `Next ${whenLocal(schedule.next_run)}` : 'Not running'}
              {schedule.last_run && (
                <>
                  {' · '}Last {whenLocal(schedule.last_run.at)}:{' '}
                  <span className={`schedule-outcome ${schedule.last_run.outcome}`}>{OUTCOME_WORDS[schedule.last_run.outcome]}</span>
                </>
              )}
            </p>
            {schedule.last_run?.note && <p className="schedule-note">{plainText(schedule.last_run.note)}</p>}
            <div className="room-card-actions">
              {schedule.last_run?.run_id && onOpenRun && (
                <button type="button" className="btn" onClick={() => onOpenRun(schedule.last_run!.run_id!)}>Open the run</button>
              )}
              <button type="button" className="btn" disabled={busy !== null}
                onClick={() => void act(schedule.id, () => schedulesApi.runNow(schedule.id))}>
                {busy === schedule.id ? 'Working…' : 'Run now'}
              </button>
              <button type="button" className="btn" disabled={busy !== null}
                onClick={() => void act(schedule.id, () => schedulesApi.setEnabled(schedule.id, !schedule.enabled))}>
                {schedule.enabled ? 'Pause' : 'Resume'}
              </button>
              <button type="button" className="btn" disabled={busy !== null}
                onClick={() => void act(schedule.id, () => schedulesApi.remove(schedule.id))}>Remove</button>
            </div>
          </div>
        </div>
      ))}
    </>
  );
}

function ScheduleForm({ projectId, entrypoints, onDone, onCancel }: {
  projectId: string; entrypoints: string[]; onDone: () => void; onCancel: () => void;
}) {
  const [entrypoint, setEntrypoint] = useState(entrypoints[0] ?? '');
  const [message, setMessage] = useState('');
  const [preset, setPreset] = useState<Preset>('weekdays');
  const [time, setTime] = useState('09:00');
  const [weekday, setWeekday] = useState(1);
  const [custom, setCustom] = useState('0 9 * * 1-5');
  const [timezone, setTimezone] = useState(localTimeZone);
  const [problem, setProblem] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const cron = cronFor(preset, time, weekday, custom);

  const save = async () => {
    if (!cron || !message.trim()) return;
    setSaving(true);
    setProblem(null);
    try {
      await schedulesApi.create({ project_id: projectId, entrypoint, message: message.trim(), cron, timezone: timezone.trim() });
      onDone();
    } catch (err) {
      setProblem(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <form className="room-card schedule-form" onSubmit={(event) => { event.preventDefault(); void save(); }}>
      <label>
        <span>Ask</span>
        <textarea rows={2} value={message} autoFocus placeholder="Write this morning's competitor brief."
          onChange={(event) => setMessage(event.target.value)} />
      </label>
      {entrypoints.length > 1 && (
        <label>
          <span>Talk to</span>
          <select value={entrypoint} onChange={(event) => setEntrypoint(event.target.value)}>
            {entrypoints.map((name) => <option key={name} value={name}>{name}</option>)}
          </select>
        </label>
      )}
      <div className="schedule-when">
        <select aria-label="How often" value={preset} onChange={(event) => setPreset(event.target.value as Preset)}>
          {PRESETS.map((option) => <option key={option.value} value={option.value}>{option.label}</option>)}
        </select>
        {preset === 'weekly' && (
          <select aria-label="Day" value={weekday} onChange={(event) => setWeekday(Number(event.target.value))}>
            {WEEKDAYS.map((day, index) => <option key={day} value={index}>{day}</option>)}
          </select>
        )}
        {(preset === 'weekdays' || preset === 'daily' || preset === 'weekly') && (
          <input aria-label="Time" type="time" value={time} onChange={(event) => setTime(event.target.value)} />
        )}
        {preset === 'custom' && (
          <input aria-label="Cron pattern" className="mono" value={custom} onChange={(event) => setCustom(event.target.value)} />
        )}
      </div>
      <label>
        <span>Time zone</span>
        <input value={timezone} onChange={(event) => setTimezone(event.target.value)} placeholder="Africa/Nairobi" />
      </label>
      <p className="room-hint">It runs while Studio is open over this folder. Anything that needs your approval waits in Watch.</p>
      {problem && <p className="room-error" role="alert">{problem}</p>}
      <div className="room-card-actions">
        <button type="button" className="btn" onClick={onCancel}>Cancel</button>
        <button type="submit" className="btn primary" disabled={saving || !cron || !message.trim() || !timezone.trim()}>Schedule it</button>
      </div>
    </form>
  );
}
