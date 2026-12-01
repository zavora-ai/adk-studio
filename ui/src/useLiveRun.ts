/** One run as a window follows it: its record, its events and what the person
 *  sent it. The canvas Console and the agent sidebar both hold a run this way,
 *  so they read it, follow it and talk to it identically. */

import { useCallback, useEffect, useState, type Dispatch, type SetStateAction } from 'react';
import { ApiError, api, canonicalApi, type LocalRunRecord, type PipelineBuildRecord, type TargetEvent } from './api';
import { followEventStream } from './eventStream';
import type { RunInput } from './execution';

/** Every event a run streams. */
export const RUN_EVENT_KINDS = [
  'runtime_event', 'trace', 'output_chunk', 'thinking', 'tool_call', 'tool_result', 'state_change',
  'interrupt', 'response', 'resumed', 'completed', 'cancelled', 'failure', 'steer', 'tool_approval',
];

const ended = (status: LocalRunRecord['status'] | undefined) => status === 'stopped' || status === 'failed';

/** Events after which a run's record has changed: a turn ended or paused. */
const TURN_ENDS = new Set(['completed', 'failure', 'cancelled', 'interrupt']);

/** The newest sequence among `events`: where a stream resumes and after
 *  which a message the person sends now is ordered. */
export function lastSequence(events: readonly TargetEvent[]): number {
  return events.reduce((maximum, event) => Math.max(maximum, event.sequence), 0);
}

/** Add one streamed event unless it is already there: a reconnect replays. */
export function addEvent(current: TargetEvent[], event: TargetEvent): TargetEvent[] {
  return current.some((candidate) => candidate.session_id === event.session_id && candidate.sequence === event.sequence)
    ? current
    : [...current, event];
}

/** Build a project's target for one entrypoint and start a run of it.
 *  `onBuild` hears every poll of the build, for a progress line. */
export async function buildAndStart(
  projectId: string,
  options: {
    mode?: 'live' | 'deterministic';
    entrypointId?: string | null;
    onBuild?: (build: PipelineBuildRecord) => void;
    /** The snapshot exists and the build is asked for. */
    onRequested?: () => void;
    /** The build is done and the run is being started. */
    onStarting?: (build: PipelineBuildRecord) => void;
  } = {},
): Promise<LocalRunRecord> {
  const result = await canonicalApi.buildProject(projectId, options.onRequested);
  const chosen = result.builds.find((build) => build.entrypoint_id === options.entrypointId) ?? result.builds[0];
  if (!chosen) throw new Error('Build did not produce an entrypoint target.');
  options.onBuild?.(chosen);
  const ready = chosen.status === 'succeeded'
    ? chosen
    : await canonicalApi.waitForBuild(chosen.id, undefined, options.onBuild);
  options.onStarting?.(ready);
  return canonicalApi.startRun(projectId, ready.entrypoint_id, options.mode ?? 'live', ready.id);
}

export interface LiveRun {
  liveRun: LocalRunRecord | null;
  setLiveRun: Dispatch<SetStateAction<LocalRunRecord | null>>;
  liveEvents: TargetEvent[];
  setLiveEvents: Dispatch<SetStateAction<TargetEvent[]>>;
  liveInputs: RunInput[];
  setLiveInputs: Dispatch<SetStateAction<RunInput[]>>;
  /** Hold a run that has just started: nothing from an earlier one carries over. */
  begin: (record: LocalRunRecord) => void;
  /** Open an existing run: its record, what the person sent it, and, for one
   *  that has ended, its events read once. A live one is followed as usual. */
  attach: (runId: string) => Promise<LocalRunRecord>;
  /** Send a message to the held run, or to `to`, a run just started with
   *  `begin` whose state has not settled yet. Resolves when the turn is taken. */
  send: (text: string, to?: LocalRunRecord) => Promise<LocalRunRecord | null>;
  decide: (callId: string, allow: boolean, reason?: string) => Promise<void>;
  /** Tell a turn that is running something to take into account. */
  steer: (text: string) => Promise<void>;
  /** Let go of the run. */
  clear: () => void;
}

export function useLiveRun(): LiveRun {
  const [liveRun, setLiveRun] = useState<LocalRunRecord | null>(null);
  const [liveEvents, setLiveEvents] = useState<TargetEvent[]>([]);
  const [liveInputs, setLiveInputs] = useState<RunInput[]>([]);

  // Follow a run that can still say something. A dropped connection is
  // followed by a reconnect; only a stopped or failed run, or letting go of
  // it, ends the stream.
  useEffect(() => {
    if (!liveRun || ended(liveRun.status)) return;
    const runId = liveRun.id;
    return followEventStream({
      open: (after) => new EventSource(canonicalApi.runEventsUrl(runId, after), { withCredentials: true }),
      kinds: RUN_EVENT_KINDS,
      after: lastSequence(liveEvents),
      onEvent: (event: TargetEvent) => {
        setLiveEvents((current) => addEvent(current, event));
        // A message is sent without waiting for its turn, so the record
        // (status, tokens spent) is read again when a turn ends.
        if (TURN_ENDS.has(event.event)) {
          canonicalApi.run(runId)
            .then((record) => setLiveRun((current) => (current?.id === record.id ? record : current)))
            .catch(() => {});
        }
      },
      ended: async () => {
        try {
          const record = await canonicalApi.run(runId);
          if (!ended(record.status)) return false;
          setLiveRun((current) => (current?.id === record.id ? record : current));
          return true;
        } catch (err) {
          // A run the server no longer has will never send anything again.
          return err instanceof ApiError && err.status === 404;
        }
      },
    });
    // Reconnect only when the run or its status changes. The follower owns the
    // cursor; following `liveEvents` here would reconnect for every token.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [liveRun?.id, liveRun?.status]);

  const begin = useCallback((record: LocalRunRecord) => {
    setLiveEvents([]);
    setLiveInputs([]);
    setLiveRun(record);
  }, []);

  const attach = useCallback(async (runId: string) => {
    const record = await canonicalApi.run(runId);
    setLiveEvents([]);
    setLiveInputs([]);
    setLiveRun(record);
    // The person's side of the conversation is not in the event log; the host
    // keeps it, so a run opened later reads back whole.
    canonicalApi.runInputs(record.id).then((inputs) => {
      setLiveInputs(inputs.map((input) => ({
        id: input.id,
        runId: record.id,
        text: input.text,
        afterSequence: input.after_sequence,
        sentAt: Date.parse(input.sent_at) || 0,
      })));
    }).catch(() => { /* an older host keeps no inputs */ });
    if (ended(record.status)) {
      // Nothing follows a run that has ended, so its events are read once.
      followEventStream({
        open: (after) => new EventSource(canonicalApi.runEventsUrl(record.id, after), { withCredentials: true }),
        kinds: RUN_EVENT_KINDS,
        after: 0,
        onEvent: (event: TargetEvent) => setLiveEvents((current) => addEvent(current, event)),
        ended: async () => true,
      });
    }
    return record;
  }, []);

  const send = useCallback(async (text: string, to?: LocalRunRecord) => {
    const target = to ?? liveRun;
    if (!target) return null;
    // A run started a moment ago has nothing before this message.
    const afterSequence = to && to.id !== liveRun?.id ? 0 : lastSequence(liveEvents);
    setLiveInputs((current) => [...current, {
      id: crypto.randomUUID(), runId: target.id, text, afterSequence, sentAt: Date.now(),
    }]);
    setLiveRun({ ...target, status: 'running' });
    const record = await canonicalApi.sendInput(target.id, text);
    setLiveRun((current) => (current?.id === record.id ? record : current));
    return record;
  }, [liveRun, liveEvents]);

  const decide = useCallback(async (callId: string, allow: boolean, reason?: string) => {
    if (!liveRun) return;
    await canonicalApi.decideToolCall(liveRun.id, callId, allow, reason);
  }, [liveRun]);

  const steer = useCallback(async (text: string) => {
    if (!liveRun) return;
    setLiveInputs((current) => [...current, {
      id: crypto.randomUUID(), runId: liveRun.id, text, afterSequence: lastSequence(liveEvents), sentAt: Date.now(), steered: true,
    }]);
    await canonicalApi.steerRun(liveRun.id, text);
  }, [liveRun, liveEvents]);

  const clear = useCallback(() => {
    setLiveRun(null);
    setLiveEvents([]);
    setLiveInputs([]);
  }, []);

  return { liveRun, setLiveRun, liveEvents, setLiveEvents, liveInputs, setLiveInputs, begin, attach, send, decide, steer, clear };
}

/** Load a project so its build uses the revision on disk now. */
export const refreshProject = (projectId: string) => api.getProject(projectId);
