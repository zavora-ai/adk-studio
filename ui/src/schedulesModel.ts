/** Schedules: a project's agent asked a fixed message at set times, run by
 *  the Studio server while it runs. The presets a person picks from, and the
 *  calls that keep `.studio/schedules.json`. */

export type ScheduleOutcome = 'completed' | 'waiting' | 'failed';

export interface Schedule {
  id: string;
  project_id: string;
  entrypoint: string;
  message: string;
  cron: string;
  timezone: string;
  enabled: boolean;
  created_at: string;
  last_run?: { at: string; run_id?: string; outcome: ScheduleOutcome; note: string; tokens: number };
  /** In words, from the server: "Weekdays at 09:00 (Africa/Nairobi)". */
  when: string;
  next_run?: string;
}

export type Preset = 'weekdays' | 'daily' | 'weekly' | 'hourly' | 'custom';

export const PRESETS: { value: Preset; label: string }[] = [
  { value: 'weekdays', label: 'Every weekday at' },
  { value: 'daily', label: 'Every day at' },
  { value: 'weekly', label: 'Every week on' },
  { value: 'hourly', label: 'Every hour' },
  { value: 'custom', label: 'Custom (cron)' },
];

export const WEEKDAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];

/** The cron pattern for a preset, a time ("09:00") and, weekly, a day (0 is Sunday). */
export function cronFor(preset: Preset, time: string, weekday: number, custom: string): string | null {
  if (preset === 'custom') return custom.trim().split(/\s+/).length === 5 ? custom.trim() : null;
  if (preset === 'hourly') return '0 * * * *';
  const match = /^(\d{1,2}):(\d{2})$/.exec(time.trim());
  if (!match) return null;
  const hour = Number(match[1]);
  const minute = Number(match[2]);
  if (hour > 23 || minute > 59) return null;
  const days = preset === 'weekdays' ? '1-5' : preset === 'weekly' ? String(weekday) : '*';
  return `${minute} ${hour} * * ${days}`;
}

/** The viewer's own time zone, the default for a new schedule. */
export function localTimeZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
  } catch {
    return 'UTC';
  }
}

/** "Mon 23 Nov, 09:00" in the viewer's time. */
export function whenLocal(iso: string | undefined): string {
  if (!iso) return '';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '';
  return date.toLocaleString(undefined, { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
}

const BASE = '/api/v1/studio/schedules';

async function send<T>(path: string, method: string, body?: unknown): Promise<T> {
  const response = await fetch(BASE + path, {
    method,
    credentials: 'include',
    headers: { 'content-type': 'application/json' },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
  const text = await response.text();
  if (!response.ok) {
    let reason = `request failed (${response.status})`;
    try {
      const parsed = JSON.parse(text) as { error?: unknown };
      if (typeof parsed.error === 'string') reason = parsed.error;
    } catch { /* keep the status */ }
    throw new Error(reason);
  }
  return (text ? JSON.parse(text) : null) as T;
}

export const schedulesApi = {
  list: () => send<Schedule[]>('', 'GET'),
  create: (request: { project_id: string; entrypoint: string; message: string; cron: string; timezone: string }) =>
    send<Schedule>('', 'POST', request),
  setEnabled: (id: string, enabled: boolean) => send<Schedule>(`/${id}`, 'PUT', { enabled }),
  remove: (id: string) => send<null>(`/${id}`, 'DELETE'),
  runNow: (id: string) => send<null>(`/${id}/run`, 'POST'),
};
