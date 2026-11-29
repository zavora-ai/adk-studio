/** A dispatched Server-Sent Event. */
export interface SseEvent {
  event: string;
  data: string;
  id?: string;
}

/**
 * Incremental Server-Sent Events parser following the WHATWG event stream
 * rules: lines end with LF, CRLF or CR; a blank line dispatches; lines that
 * start with a colon are comments; `data` lines join with a newline.
 */
export class SseParser {
  private buffer = '';
  private event = '';
  private data: string[] = [];
  private id: string | undefined;
  private sawCarriageReturn = false;
  /** Last `retry:` value the server sent, in milliseconds. */
  retry: number | undefined;

  feed(chunk: string): SseEvent[] {
    const events: SseEvent[] = [];
    let text = chunk;
    if (this.sawCarriageReturn && text.startsWith('\n')) {
      text = text.slice(1);
    }
    this.sawCarriageReturn = false;
    this.buffer += text;

    let start = 0;
    for (let index = 0; index < this.buffer.length; index++) {
      const char = this.buffer[index];
      if (char !== '\n' && char !== '\r') {
        continue;
      }
      const line = this.buffer.slice(start, index);
      if (char === '\r') {
        if (index + 1 < this.buffer.length) {
          if (this.buffer[index + 1] === '\n') {
            index++;
          }
        } else {
          this.sawCarriageReturn = true;
        }
      }
      start = index + 1;
      const dispatched = this.line(line);
      if (dispatched !== undefined) {
        events.push(dispatched);
      }
    }
    this.buffer = this.buffer.slice(start);
    return events;
  }

  private line(line: string): SseEvent | undefined {
    if (line === '') {
      return this.dispatch();
    }
    if (line.startsWith(':')) {
      return undefined;
    }
    const colon = line.indexOf(':');
    const field = colon === -1 ? line : line.slice(0, colon);
    let value = colon === -1 ? '' : line.slice(colon + 1);
    if (value.startsWith(' ')) {
      value = value.slice(1);
    }
    switch (field) {
      case 'event':
        this.event = value;
        break;
      case 'data':
        this.data.push(value);
        break;
      case 'id':
        if (!value.includes('\u0000')) {
          this.id = value;
        }
        break;
      case 'retry':
        if (/^\d+$/.test(value)) {
          this.retry = Number(value);
        }
        break;
      default:
        break;
    }
    return undefined;
  }

  private dispatch(): SseEvent | undefined {
    const hadData = this.data.length > 0;
    const event: SseEvent = {
      event: this.event === '' ? 'message' : this.event,
      data: this.data.join('\n'),
    };
    if (this.id !== undefined) {
      event.id = this.id;
    }
    const named = this.event !== '';
    this.event = '';
    this.data = [];
    // The standard drops events without data; Studio's `resync` carries none
    // on some builds, so a named event is delivered even when it is empty.
    return hadData || named ? event : undefined;
  }
}

/** Delay before reconnect attempt `attempt` (1-based): doubles from `baseMs` up to `maxMs`. */
export function backoffDelay(attempt: number, baseMs = 500, maxMs = 30_000): number {
  const exponent = Math.max(0, Math.min(attempt - 1, 20));
  return Math.min(maxMs, baseMs * 2 ** exponent);
}
