import { describe, expect, it } from 'vitest';
import { isLegacyStudioLine, LineSplitter, parseReadyLine, stripAnsi, versionAtLeast } from '../src/core/readyLine';

const READY =
  '{"ready":true,"url":"http://localhost:54321/","port":54321,"root":"/abs/workspace","version":"3.0.0","projects":2}';

describe('parseReadyLine', () => {
  it('reads the documented ready line', () => {
    expect(parseReadyLine(READY)).toEqual({
      url: 'http://localhost:54321/',
      port: 54321,
      root: '/abs/workspace',
      version: '3.0.0',
      projects: 2,
    });
  });

  it('tolerates surrounding whitespace and a carriage return', () => {
    expect(parseReadyLine(`  ${READY}\r`)?.port).toBe(54321);
  });

  it('takes the port from the URL when the field is missing', () => {
    expect(parseReadyLine('{"ready":true,"url":"http://127.0.0.1:8788"}')).toMatchObject({
      url: 'http://127.0.0.1:8788/',
      port: 8788,
      version: '',
      projects: 0,
    });
  });

  it.each([
    ['a log line', '2026-11-19T18:21:27Z INFO adk_studio: starting'],
    ['JSON that is not the ready line', '{"level":"info","message":"listening"}'],
    ['ready false', '{"ready":false,"url":"http://localhost:1/"}'],
    ['a missing url', '{"ready":true,"port":4000}'],
    ['a non-http url', '{"ready":true,"url":"file:///etc/passwd"}'],
    ['broken JSON', '{"ready":true,"url":'],
    ['a JSON array', '[true]'],
    ['an empty line', ''],
  ])('ignores %s', (_name, line) => {
    expect(parseReadyLine(line)).toBeUndefined();
  });
});

describe('LineSplitter', () => {
  it('joins chunks into lines and keeps the unterminated tail', () => {
    const splitter = new LineSplitter();
    expect(splitter.push('{"ready":tr')).toEqual([]);
    expect(splitter.push('ue}\r\nsecond\nthi')).toEqual(['{"ready":true}', 'second']);
    expect(splitter.push('rd')).toEqual([]);
    expect(splitter.flush()).toBe('third');
    expect(splitter.flush()).toBeUndefined();
  });

  it('finds the ready line when it is split across chunks', () => {
    const splitter = new LineSplitter();
    const lines = [...splitter.push(`starting\n${READY.slice(0, 20)}`), ...splitter.push(`${READY.slice(20)}\n`)];
    expect(lines.map(parseReadyLine).filter(Boolean)).toHaveLength(1);
  });
});

describe('helpers', () => {
  it('strips colour codes', () => {
    expect(stripAnsi('\u001b[2m2026\u001b[0m \u001b[32m INFO\u001b[0m ok')).toBe('2026  INFO ok');
  });

  it('compares major versions and lets unknown versions pass', () => {
    expect(versionAtLeast('3.0.0', 3)).toBe(true);
    expect(versionAtLeast('v3.1.2', 3)).toBe(true);
    expect(versionAtLeast('1.0.1', 3)).toBe(false);
    expect(versionAtLeast('', 3)).toBe(true);
  });
});

describe('isLegacyStudioLine', () => {
  it('knows ADK Studio 1 by its first words', () => {
    // What adk-studio 1.0.1 prints, colour codes removed, whatever arguments it was given.
    expect(isLegacyStudioLine('2026-11-29T07:40:17.562655Z  INFO adk_studio: 🚀 ADK Studio starting on http://127.0.0.1:3000')).toBe(true);
    expect(isLegacyStudioLine('2026-11-29T07:40:17.562996Z  INFO adk_studio: 📁 Projects directory: /Users/me/Library/Application Support/adk-studio/projects')).toBe(true);
  });

  it('leaves ADK Studio 3 alone', () => {
    expect(isLegacyStudioLine('{"ready":true,"url":"http://localhost:51172/","port":51172,"root":"/w","version":"3.0.0","projects":1}')).toBe(false);
    expect(isLegacyStudioLine('Studio 3.0.0 is ready at http://localhost:51172/ with 1 project(s).')).toBe(false);
    expect(isLegacyStudioLine('Starting Support Desk. The first run builds the project, which can take a minute.')).toBe(false);
  });
});
