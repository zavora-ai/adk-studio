import { describe, expect, it } from 'vitest';
import { locatePath, offsetToPosition, readProjectId, splitDottedPath } from '../src/core/jsonPath';

const ID = '070eba49-809b-935c-ae5a-7f63b439481d';
const DOC = `{
  "schema_version": 3,
  "project_id": "p-1",
  "name": "Support",
  "agents": {
    "${ID}": {
      "spec": {
        "instruction": "",
        "tools": ["search", { "name": "lookup" }]
      }
    }
  },
  "settings": { "a.b": { "c": true } },
  "entrypoints": []
}`;

function slice(text: string, path: string): string {
  const { range } = locatePath(text, path);
  const lines = text.split('\n');
  expect(range.start.line).toBe(range.end.line);
  return (lines[range.start.line] ?? '').slice(range.start.character, range.end.character);
}

describe('locatePath', () => {
  it('finds a scalar by its dotted path and marks the value', () => {
    const located = locatePath(DOC, `agents.${ID}.spec.instruction`);
    expect(located.match).toBe('exact');
    expect(located.range.start.line).toBe(7);
    expect(slice(DOC, `agents.${ID}.spec.instruction`)).toBe('""');
  });

  it('marks the key of an object or array rather than its whole body', () => {
    expect(slice(DOC, 'entrypoints')).toBe('"entrypoints"');
    expect(slice(DOC, `agents.${ID}`)).toBe(`"${ID}"`);
    expect(locatePath(DOC, 'entrypoints').match).toBe('exact');
  });

  it('follows array indexes in dotted and bracket form', () => {
    expect(slice(DOC, `agents.${ID}.spec.tools.0`)).toBe('"search"');
    expect(slice(DOC, `agents.${ID}.spec.tools[1].name`)).toBe('"lookup"');
  });

  it('marks an object inside an array on its first line', () => {
    const located = locatePath(DOC, `agents.${ID}.spec.tools.1`);
    expect(located.match).toBe('exact');
    expect(slice(DOC, `agents.${ID}.spec.tools.1`)).toBe('{ "name": "lookup" }');
  });

  it('resolves keys that contain dots', () => {
    expect(locatePath(DOC, 'settings.a.b.c').match).toBe('exact');
    expect(slice(DOC, 'settings.a.b.c')).toBe('true');
  });

  it('falls back to the nearest ancestor that exists', () => {
    const located = locatePath(DOC, `agents.${ID}.spec.model.name`);
    expect(located.match).toBe('ancestor');
    expect(slice(DOC, `agents.${ID}.spec.model.name`)).toBe('"spec"');
    expect(locatePath(DOC, 'agents.missing-agent.spec').match).toBe('ancestor');
    expect(slice(DOC, 'agents.missing-agent.spec')).toBe('"agents"');
    expect(slice(DOC, `agents.${ID}.spec.tools.9`)).toBe('"tools"');
  });

  it('falls back to line 1 for the whole document, unknown roots and broken JSON', () => {
    for (const [text, path] of [
      [DOC, ''],
      [DOC, 'nothing.here'],
      ['', 'agents'],
      ['not json at all', 'agents'],
    ] as const) {
      const located = locatePath(text, path);
      expect(located.match).toBe('document');
      expect(located.range.start).toEqual({ line: 0, character: 0 });
      expect(located.range.end.line).toBe(0);
    }
    expect(locatePath(DOC, '').range.end.character).toBe(1);
  });

  it('still resolves what it can in a document with a syntax error further down', () => {
    const broken = '{\n  "name": "x",\n  "agents": { "a": { "spec": 1 }\n';
    expect(locatePath(broken, 'name').match).toBe('exact');
    expect(locatePath(broken, 'name').range.start.line).toBe(1);
  });

  it('counts lines correctly with CRLF endings', () => {
    const crlf = DOC.replace(/\n/g, '\r\n');
    const located = locatePath(crlf, `agents.${ID}.spec.instruction`);
    expect(located.range.start.line).toBe(7);
    expect(located.range.start.character).toBe(DOC.split('\n')[7]?.indexOf('""'));
  });
});

describe('offsetToPosition', () => {
  it('maps offsets to lines and columns and clamps out-of-range values', () => {
    expect(offsetToPosition('ab\ncd', 0)).toEqual({ line: 0, character: 0 });
    expect(offsetToPosition('ab\ncd', 4)).toEqual({ line: 1, character: 1 });
    expect(offsetToPosition('ab\r\ncd', 4)).toEqual({ line: 1, character: 0 });
    expect(offsetToPosition('ab\ncd', 99)).toEqual({ line: 1, character: 2 });
    expect(offsetToPosition('ab', -5)).toEqual({ line: 0, character: 0 });
  });
});

describe('splitDottedPath', () => {
  it('splits dots and brackets and drops empty segments', () => {
    expect(splitDottedPath('a.b[2].c')).toEqual(['a', 'b', '2', 'c']);
    expect(splitDottedPath('')).toEqual([]);
    expect(splitDottedPath('.a..b.')).toEqual(['a', 'b']);
  });
});

describe('readProjectId', () => {
  it('reads the top-level project_id', () => {
    expect(readProjectId(DOC)).toBe('p-1');
  });

  it('returns undefined when it is missing, empty, not a string, or the text is not an object', () => {
    expect(readProjectId('{"name":"x"}')).toBeUndefined();
    expect(readProjectId('{"project_id":"  "}')).toBeUndefined();
    expect(readProjectId('{"project_id":42}')).toBeUndefined();
    expect(readProjectId('[]')).toBeUndefined();
    expect(readProjectId('')).toBeUndefined();
  });

  it('does not pick up a nested project_id', () => {
    expect(readProjectId('{"meta":{"project_id":"inner"}}')).toBeUndefined();
  });
});
