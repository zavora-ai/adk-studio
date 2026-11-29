import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { followEventStream, type StreamSource } from './eventStream';
import type { TargetEvent } from './api';

const CONNECTING = 0;
const OPEN = 1;
const CLOSED = 2;

class FakeSource implements StreamSource {
  readyState = CONNECTING;
  closed = false;
  private readonly listeners = new Map<string, ((event: MessageEvent<string>) => void)[]>();

  constructor(readonly after: number) {}

  addEventListener(type: string, listener: (event: MessageEvent<string>) => void) {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), listener]);
  }

  close() {
    this.closed = true;
    this.readyState = CLOSED;
  }

  emit(type: string, data = '') {
    for (const listener of this.listeners.get(type) ?? []) {
      listener(new MessageEvent(type, { data }));
    }
  }

  opened() {
    this.readyState = OPEN;
    this.emit('open');
  }

  deliver(sequence: number, kind = 'output_chunk') {
    const event: TargetEvent = {
      protocol_version: '1.0', request_id: null, session_id: 'run', sequence, event: kind, payload: null,
    };
    this.emit(kind, JSON.stringify(event));
  }

  /** A dropped connection: CONNECTING while the browser retries, CLOSED once it gives up. */
  drop(state: typeof CONNECTING | typeof CLOSED) {
    this.readyState = state;
    this.emit('error');
  }
}

function follow(ended: () => Promise<boolean> = async () => false, after = 0) {
  const sources: FakeSource[] = [];
  const received: number[] = [];
  const stop = followEventStream({
    open: (cursor) => {
      const source = new FakeSource(cursor);
      sources.push(source);
      return source;
    },
    kinds: ['output_chunk', 'failure'],
    after,
    onEvent: (event) => received.push(event.sequence),
    ended,
    initialDelayMs: 1000,
    maxDelayMs: 4000,
  });
  const latest = () => sources[sources.length - 1]!;
  return { sources, received, stop, latest };
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe('followEventStream', () => {
  it('delivers events and opens the stream after the sequence already held', () => {
    const stream = follow(undefined, 4);
    stream.latest().opened();
    stream.latest().deliver(5);
    stream.latest().deliver(6, 'failure');
    expect(stream.sources[0]!.after).toBe(4);
    expect(stream.received).toEqual([5, 6]);
  });

  it('leaves a stream the browser is reconnecting open', async () => {
    const stream = follow();
    stream.latest().opened();
    stream.latest().drop(CONNECTING);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(stream.sources).toHaveLength(1);
    expect(stream.sources[0]!.closed).toBe(false);
  });

  it('reopens a closed stream after the last event, backing off up to the cap', async () => {
    const stream = follow();
    stream.latest().opened();
    stream.latest().deliver(3);
    stream.latest().drop(CLOSED);

    await vi.advanceTimersByTimeAsync(999);
    expect(stream.sources).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(stream.sources).toHaveLength(2);
    expect(stream.latest().after).toBe(3);

    const delays: number[] = [];
    for (let attempt = 0; attempt < 3; attempt += 1) {
      const count = stream.sources.length;
      stream.latest().drop(CLOSED);
      let waited = 0;
      while (stream.sources.length === count) {
        await vi.advanceTimersByTimeAsync(500);
        waited += 500;
      }
      delays.push(waited);
    }
    expect(delays).toEqual([2000, 4000, 4000]);
  });

  it('starts backing off from the beginning once events flow again', async () => {
    const stream = follow();
    stream.latest().drop(CLOSED);
    await vi.advanceTimersByTimeAsync(1000);
    stream.latest().drop(CLOSED);
    await vi.advanceTimersByTimeAsync(2000);
    expect(stream.sources).toHaveLength(3);

    stream.latest().deliver(1);
    stream.latest().drop(CLOSED);
    await vi.advanceTimersByTimeAsync(1000);
    expect(stream.sources).toHaveLength(4);
    expect(stream.latest().after).toBe(1);
  });

  it('stops for good once the run has ended', async () => {
    const ended = vi.fn(async () => true);
    const stream = follow(ended);
    stream.latest().opened();
    stream.latest().drop(CONNECTING);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(ended).toHaveBeenCalledTimes(1);
    expect(stream.sources).toHaveLength(1);
    expect(stream.sources[0]!.closed).toBe(true);
  });

  it('keeps following when the end-of-run check itself fails', async () => {
    const stream = follow(async () => { throw new TypeError('offline'); });
    stream.latest().drop(CLOSED);
    await vi.advanceTimersByTimeAsync(1000);
    expect(stream.sources).toHaveLength(2);
  });

  it('cancels a pending reconnect when the caller stops following', async () => {
    const stream = follow();
    stream.latest().drop(CLOSED);
    await vi.advanceTimersByTimeAsync(0);
    stream.stop();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(stream.sources).toHaveLength(1);
  });

  it('closes the open stream when the caller stops following', () => {
    const stream = follow();
    stream.latest().opened();
    stream.stop();
    expect(stream.sources[0]!.closed).toBe(true);
  });
});
