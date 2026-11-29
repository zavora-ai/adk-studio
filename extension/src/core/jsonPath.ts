/**
 * Mapping a Studio finding path such as `agents.<uuid>.spec.instruction` to a
 * place in the text of studio.project.json.
 */
import { findNodeAtLocation, parseTree, type Node } from 'jsonc-parser';

export interface TextPosition {
  /** Zero-based line. */
  line: number;
  /** Zero-based UTF-16 column. */
  character: number;
}

export interface TextRange {
  start: TextPosition;
  end: TextPosition;
}

export type PathMatch =
  /** The path resolved to a node. */
  | 'exact'
  /** Part of the path resolved; the range is the deepest node that exists. */
  | 'ancestor'
  /** Nothing resolved (or the text is not JSON); the range is the first line. */
  | 'document';

export interface LocatedPath {
  range: TextRange;
  match: PathMatch;
}

/** Splits `a.b[0].c` into segments. Brackets are treated as another separator. */
export function splitDottedPath(path: string): string[] {
  return path
    .replace(/\[(\d+)\]/g, '.$1')
    .split('.')
    .filter((segment) => segment !== '');
}

interface Walk {
  node: Node;
  consumed: number;
}

/**
 * Walks as far along `segments` as the document allows. Object keys may
 * themselves contain dots, so several segments are tried as one key.
 */
function walk(node: Node, segments: string[], from: number): Walk {
  let best: Walk = { node, consumed: from };
  if (from >= segments.length) {
    return best;
  }
  if (node.type === 'object') {
    for (let end = from + 1; end <= segments.length; end++) {
      const key = segments.slice(from, end).join('.');
      const child = findNodeAtLocation(node, [key]);
      if (child === undefined) {
        continue;
      }
      const result = walk(child, segments, end);
      if (result.consumed === segments.length) {
        return result;
      }
      if (result.consumed > best.consumed) {
        best = result;
      }
    }
  } else if (node.type === 'array') {
    const segment = segments[from];
    if (segment !== undefined && /^\d+$/.test(segment)) {
      const child = findNodeAtLocation(node, [Number(segment)]);
      if (child !== undefined) {
        return walk(child, segments, from + 1);
      }
    }
  }
  return best;
}

export function offsetToPosition(text: string, offset: number): TextPosition {
  const clamped = Math.max(0, Math.min(offset, text.length));
  let line = 0;
  let lineStart = 0;
  for (let index = 0; index < clamped; index++) {
    const code = text.charCodeAt(index);
    if (code === 10) {
      line++;
      lineStart = index + 1;
    } else if (code === 13) {
      if (text.charCodeAt(index + 1) === 10 && index + 1 < clamped) {
        index++;
      }
      line++;
      lineStart = index + 1;
    }
  }
  return { line, character: clamped - lineStart };
}

function endOfLine(text: string, offset: number): number {
  let index = offset;
  while (index < text.length && text[index] !== '\n' && text[index] !== '\r') {
    index++;
  }
  return index;
}

function firstLine(text: string): TextRange {
  return { start: { line: 0, character: 0 }, end: { line: 0, character: endOfLine(text, 0) } };
}

/**
 * The span to underline for a node. Underlining a whole object or array would
 * paint most of the file, so containers are marked at their property key (or,
 * for array elements, the first line).
 */
function spanOf(text: string, node: Node): [number, number] {
  const container = node.type === 'object' || node.type === 'array';
  if (!container) {
    return [node.offset, node.offset + node.length];
  }
  const key = node.parent?.type === 'property' ? node.parent.children?.[0] : undefined;
  if (key !== undefined) {
    return [key.offset, key.offset + key.length];
  }
  return [node.offset, Math.min(node.offset + node.length, endOfLine(text, node.offset))];
}

/** Resolves a dotted finding path to a range in `text`. Never throws. */
export function locatePath(text: string, dottedPath: string): LocatedPath {
  const root = parseTree(text, [], { allowTrailingComma: true, disallowComments: false });
  if (root === undefined) {
    return { range: firstLine(text), match: 'document' };
  }
  const segments = splitDottedPath(dottedPath);
  if (segments.length === 0) {
    return { range: firstLine(text), match: 'document' };
  }
  const result = walk(root, segments, 0);
  if (result.consumed === 0) {
    return { range: firstLine(text), match: 'document' };
  }
  const [start, end] = spanOf(text, result.node);
  return {
    range: { start: offsetToPosition(text, start), end: offsetToPosition(text, end) },
    match: result.consumed === segments.length ? 'exact' : 'ancestor',
  };
}

/** Reads the top-level `project_id` of a project document, if it has one. */
export function readProjectId(text: string): string | undefined {
  const root = parseTree(text, [], { allowTrailingComma: true });
  if (root === undefined || root.type !== 'object') {
    return undefined;
  }
  const node = findNodeAtLocation(root, ['project_id']);
  if (node === undefined || node.type !== 'string' || typeof node.value !== 'string') {
    return undefined;
  }
  const id = node.value.trim();
  return id === '' ? undefined : id;
}
