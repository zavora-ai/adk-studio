/** A conversation with the builder about one project: availability, the
 *  session the server holds, and its events folded into a view. The Builder
 *  tab and the agent sidebar's Build mode share it. */

import { useCallback, useEffect, useState } from 'react';
import {
  EMPTY_VIEW, applyEvent, builderApi,
  type BuilderAvailability, type BuilderEvent, type BuilderView,
} from './builderClient';

export interface BuilderSession {
  /** `undefined` while asking, `null` on a host without a builder. */
  availability: BuilderAvailability | null | undefined;
  sessionId: string | null;
  view: BuilderView;
  working: boolean;
  sending: boolean;
  failure: string | null;
  /** Send a message: a new session, a new turn, or a steer mid-turn.
   *  Resolves true once the server took it. */
  submit: (text: string) => Promise<boolean>;
  stop: () => void;
}

/** `follow`: hold the session's event stream open. A page that shows the
 *  Builder only some of the time follows it only then; every open stream is
 *  one of a browser's six connections to the server. */
export function useBuilderSession(projectId: string | null, follow = true): BuilderSession {
  const [availability, setAvailability] = useState<BuilderAvailability | null | undefined>(undefined);
  const [sessionId, setSessionId] = useState<string | null>(null);
  const [view, setView] = useState<BuilderView>(EMPTY_VIEW);
  const [sending, setSending] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    builderApi.availability()
      .then((value) => { if (live) setAvailability(value); })
      .catch(() => { if (live) setAvailability(null); });
    return () => { live = false; };
  }, []);

  // A different project is a different conversation. If the server already
  // has one for it (started from the editor, or before a reload), join it.
  useEffect(() => {
    let live = true;
    setSessionId(null);
    setView(EMPTY_VIEW);
    setFailure(null);
    if (!projectId) return;
    builderApi.latest(projectId)
      .then((id) => { if (live && id) setSessionId((current) => current ?? id); })
      .catch(() => {});
    return () => { live = false; };
  }, [projectId]);

  useEffect(() => {
    if (!sessionId || !follow || typeof EventSource === 'undefined') return;
    const source = new EventSource(builderApi.eventsUrl(sessionId), { withCredentials: true });
    source.addEventListener('builder', (message) => {
      try {
        const event = JSON.parse((message as MessageEvent<string>).data) as BuilderEvent;
        // A reconnect replays from the start; the reducer ignores what it has.
        setView((current) => applyEvent(current, event));
      } catch {
        // One malformed event is not worth losing the conversation over.
      }
    });
    return () => source.close();
  }, [sessionId, follow]);

  const submit = useCallback(async (text: string) => {
    const message = text.trim();
    if (!message || sending || !projectId) return false;
    setSending(true);
    setFailure(null);
    try {
      if (sessionId && view.state !== 'budget_spent') await builderApi.send(sessionId, message);
      else {
        setView(EMPTY_VIEW);
        setSessionId(await builderApi.start(projectId, message));
      }
      return true;
    } catch (err) {
      setFailure(err instanceof Error ? err.message : String(err));
      return false;
    } finally {
      setSending(false);
    }
  }, [projectId, sending, sessionId, view.state]);

  const stop = useCallback(() => {
    if (sessionId) void builderApi.stop(sessionId);
  }, [sessionId]);

  return { availability, sessionId, view, working: view.state === 'running', sending, failure, submit, stop };
}
