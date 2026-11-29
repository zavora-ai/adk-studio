/** Following a run's or a Preview's live event stream.
 *
 *  An `EventSource` that loses its connection reports an error and then
 *  reconnects by itself. Closing it on the first error froze the console for
 *  the rest of the run after a single network blip. A stream is now given up
 *  only when the run has ended or the caller stops following it. */

import type { TargetEvent } from './api';

/** The part of `EventSource` this module uses, so tests can supply a fake. */
export interface StreamSource {
  readonly readyState: number;
  addEventListener(type: string, listener: (event: MessageEvent<string>) => void): void;
  close(): void;
}

/** `EventSource.CLOSED`. Spelled out because jsdom has no `EventSource`. */
const CLOSED = 2;

export interface FollowOptions {
  /** Opens a stream that replays every event after sequence `after`. */
  open: (after: number) => StreamSource;
  /** The server-sent event names to listen for. */
  kinds: readonly string[];
  /** The highest sequence the caller already holds. */
  after: number;
  onEvent: (event: TargetEvent) => void;
  /** Asked when the stream drops: true once the run has ended and nothing more
   *  will arrive. A check that throws counts as "not ended". */
  ended: () => Promise<boolean>;
  /** Delay before reopening a closed stream, doubled after every attempt that
   *  delivers nothing, up to `maxDelayMs`. */
  initialDelayMs?: number;
  maxDelayMs?: number;
}

/** Follows a stream until the run ends; returns the function that stops it. */
export function followEventStream({
  open,
  kinds,
  after,
  onEvent,
  ended,
  initialDelayMs = 1000,
  maxDelayMs = 30_000,
}: FollowOptions): () => void {
  let cursor = after;
  let source: StreamSource | null = null;
  let timer: number | null = null;
  let attempts = 0;
  let checking = false;
  let stopped = false;

  const stop = () => {
    stopped = true;
    if (timer !== null) window.clearTimeout(timer);
    timer = null;
    source?.close();
    source = null;
  };

  const dropped = async (current: StreamSource) => {
    if (stopped || checking || current !== source) return;
    checking = true;
    let finished = false;
    try {
      finished = await ended();
    } catch {
      finished = false;
    } finally {
      checking = false;
    }
    if (stopped || current !== source) return;
    if (finished) {
      stop();
      return;
    }
    // Still CONNECTING: the browser is already retrying, and the server replays
    // whatever was missed. Only a stream the browser gave up on is reopened here.
    if (current.readyState !== CLOSED) return;
    current.close();
    const delay = Math.min(maxDelayMs, initialDelayMs * 2 ** attempts);
    attempts += 1;
    timer = window.setTimeout(connect, delay);
  };

  const connect = () => {
    timer = null;
    if (stopped) return;
    const current = open(cursor);
    source = current;
    current.addEventListener('open', () => { attempts = 0; });
    for (const kind of kinds) {
      current.addEventListener(kind, (message) => {
        const event = JSON.parse(message.data) as TargetEvent;
        cursor = Math.max(cursor, event.sequence);
        attempts = 0;
        onEvent(event);
      });
    }
    current.addEventListener('error', () => void dropped(current));
  };

  connect();
  return stop;
}
