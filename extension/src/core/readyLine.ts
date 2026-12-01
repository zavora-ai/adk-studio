/** The single JSON line `adk-studio serve --json` prints once it is listening. */
export interface ReadyInfo {
  url: string;
  port: number;
  root: string;
  version: string;
  projects: number;
}

/**
 * Parses one stdout line. Returns undefined for anything that is not the
 * ready line, so log output before it is simply skipped.
 */
export function parseReadyLine(line: string): ReadyInfo | undefined {
  const text = line.trim();
  if (!text.startsWith('{') || !text.endsWith('}')) {
    return undefined;
  }
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return undefined;
  }
  if (typeof value !== 'object' || value === null) {
    return undefined;
  }
  const record = value as Record<string, unknown>;
  if (record.ready !== true || typeof record.url !== 'string') {
    return undefined;
  }
  let parsed: URL;
  try {
    parsed = new URL(record.url);
  } catch {
    return undefined;
  }
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
    return undefined;
  }
  const portFromUrl = parsed.port !== '' ? Number(parsed.port) : parsed.protocol === 'https:' ? 443 : 80;
  const port =
    typeof record.port === 'number' && Number.isInteger(record.port) && record.port > 0 && record.port < 65536
      ? record.port
      : portFromUrl;
  return {
    url: parsed.toString(),
    port,
    root: typeof record.root === 'string' ? record.root : '',
    version: typeof record.version === 'string' ? record.version : '',
    projects: typeof record.projects === 'number' ? record.projects : 0,
  };
}

/**
 * Whether a server log line comes from ADK Studio 1.x. That version ignores
 * `serve --json` and every other argument and starts its own server on port
 * 3000, so the extension stops it at its first words instead of waiting for a
 * ready line that will never come.
 */
export function isLegacyStudioLine(line: string): boolean {
  return /ADK Studio starting on http/i.test(line) || /Projects directory: .*adk-studio[\\/]projects/i.test(line);
}

/** Turns arbitrary stream chunks into complete lines. */
export class LineSplitter {
  private pending = '';

  push(chunk: string): string[] {
    this.pending += chunk;
    const lines: string[] = [];
    let newline = this.pending.indexOf('\n');
    while (newline !== -1) {
      lines.push(this.pending.slice(0, newline).replace(/\r$/, ''));
      this.pending = this.pending.slice(newline + 1);
      newline = this.pending.indexOf('\n');
    }
    return lines;
  }

  /** The unterminated tail, if any; call when the stream ends. */
  flush(): string | undefined {
    const rest = this.pending.replace(/\r$/, '');
    this.pending = '';
    return rest === '' ? undefined : rest;
  }
}

const ANSI = /\u001b\[[0-9;?]*[ -/]*[@-~]/g;

/** Removes terminal colour codes from a log line. */
export function stripAnsi(text: string): string {
  return text.replace(ANSI, '');
}

/** True when `version` (e.g. "3.0.1") is at least `major`. Unknown versions pass. */
export function versionAtLeast(version: string, major: number): boolean {
  const match = /^\s*v?(\d+)\./.exec(version);
  if (match === null || match[1] === undefined) {
    return true;
  }
  return Number(match[1]) >= major;
}
