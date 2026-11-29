import { describe, expect, it } from 'vitest';
import { backoffDelay, SseParser } from '../src/core/sse';

describe('SseParser', () => {
  it('parses a change event', () => {
    const parser = new SseParser();
    const events = parser.feed('event: change\ndata: {"project_id":"p1","revision":3,"kind":"edited"}\n\n');
    expect(events).toEqual([{ event: 'change', data: '{"project_id":"p1","revision":3,"kind":"edited"}' }]);
  });

  it('handles events split at any byte boundary', () => {
    const stream = 'event: change\r\ndata: {"a":1}\r\n\r\nevent: resync\r\ndata: {}\r\n\r\n';
    for (let size = 1; size <= stream.length; size++) {
      const parser = new SseParser();
      const events = [];
      for (let at = 0; at < stream.length; at += size) {
        events.push(...parser.feed(stream.slice(at, at + size)));
      }
      expect(events, `chunk size ${size}`).toEqual([
        { event: 'change', data: '{"a":1}' },
        { event: 'resync', data: '{}' },
      ]);
    }
  });

  it('joins multiple data lines and defaults the event name', () => {
    const parser = new SseParser();
    expect(parser.feed('data: one\ndata:two\n\n')).toEqual([{ event: 'message', data: 'one\ntwo' }]);
  });

  it('ignores comments, keep-alives and unknown fields', () => {
    const parser = new SseParser();
    expect(parser.feed(': keep-alive\n\n:\n\nfoo: bar\n\n')).toEqual([]);
  });

  it('delivers a named event that has no data', () => {
    const parser = new SseParser();
    expect(parser.feed('event: resync\n\n')).toEqual([{ event: 'resync', data: '' }]);
  });

  it('accepts bare carriage returns as line endings', () => {
    const parser = new SseParser();
    expect(parser.feed('event: change\rdata: x\r\r')).toEqual([{ event: 'change', data: 'x' }]);
  });

  it('keeps the last id and records retry', () => {
    const parser = new SseParser();
    const events = parser.feed('id: 7\nretry: 1500\ndata: a\n\ndata: b\n\n');
    expect(events).toEqual([
      { event: 'message', data: 'a', id: '7' },
      { event: 'message', data: 'b', id: '7' },
    ]);
    expect(parser.retry).toBe(1500);
  });

  it('does not dispatch until the blank line arrives', () => {
    const parser = new SseParser();
    expect(parser.feed('event: change\ndata: x\n')).toEqual([]);
    expect(parser.feed('\n')).toEqual([{ event: 'change', data: 'x' }]);
  });

  it('only strips one leading space from a value', () => {
    const parser = new SseParser();
    expect(parser.feed('data:  two spaces\n\n')).toEqual([{ event: 'message', data: ' two spaces' }]);
  });
});

describe('backoffDelay', () => {
  it('doubles from the base up to the cap', () => {
    expect([1, 2, 3, 4, 5].map((attempt) => backoffDelay(attempt, 500, 30_000))).toEqual([500, 1000, 2000, 4000, 8000]);
    expect(backoffDelay(50, 500, 30_000)).toBe(30_000);
    expect(backoffDelay(0, 500, 30_000)).toBe(500);
  });
});
