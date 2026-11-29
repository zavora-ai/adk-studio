/** The host's runs list, fetched only while it is worth fetching.
 *
 *  The same UI is mounted on hosts that do not have the route. The first 404
 *  settles it: the feature reports itself unsupported and nothing asks again. */

import { useCallback, useEffect, useRef, useState } from 'react';
import { ApiError, canonicalApi } from './api';
import { runsListUnsupported, shouldPoll, type RunSummary } from './runs';

const POLL_MS = 2000;

export interface Runs {
  /** null until the host has answered once. */
  supported: boolean | null;
  runs: RunSummary[];
  /** Fetch now: a run was started, sent a message, or stopped. */
  refresh: () => void;
}

/** `viewOpen` is whether the Processes list is on screen. `signal` is any
 *  value that changes when this window does something to a run. */
export function useRuns(viewOpen: boolean, signal: unknown): Runs {
  const [supported, setSupported] = useState<boolean | null>(null);
  const [runs, setRuns] = useState<RunSummary[]>([]);
  const unsupported = useRef(false);
  const inFlight = useRef(false);

  const refresh = useCallback(() => {
    if (unsupported.current || inFlight.current) return;
    inFlight.current = true;
    canonicalApi.runs()
      .then((listed) => {
        setRuns(Array.isArray(listed) ? listed : []);
        setSupported(true);
      })
      .catch((error: unknown) => {
        if (runsListUnsupported(error instanceof ApiError ? error.status : null)) {
          unsupported.current = true;
          setSupported(false);
          setRuns([]);
        }
        // Anything else is a blip; the next tick asks again.
      })
      .finally(() => { inFlight.current = false; });
  }, []);

  // Once at start, and again whenever this window touches a run.
  useEffect(() => { refresh(); }, [refresh, signal]);

  const polling = supported !== false && shouldPoll(viewOpen, runs);
  useEffect(() => {
    if (!polling) return;
    const timer = window.setInterval(refresh, POLL_MS);
    return () => window.clearInterval(timer);
  }, [polling, refresh]);

  return { supported, runs, refresh };
}
