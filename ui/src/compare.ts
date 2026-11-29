/** Changes since a git commit, as the server reports them, and what the canvas
 *  does with them.
 *
 *  The server compares the project file with its content at a revision and
 *  answers in components (agents, entrypoints, tool servers, test suites), so
 *  the canvas can mark nodes and list the rest in words. */

export type ChangeKind = 'added' | 'removed' | 'changed';

export interface ComponentChange {
  change: ChangeKind;
  /** `project`, `agent`, `entrypoint`, `tool_server`, `test_suite`, or
   *  another section of the project file. */
  component: string;
  id: string;
  name: string;
  previous_name?: string;
  fields?: string[];
  /** The canvas node that shows this change, when one does. */
  node_id?: string;
  summary: string;
}

export interface Comparison {
  project: { id: string; name: string; revision: number; path: string | null };
  base: { revision: string; commit: string; subject: string; exists: boolean };
  path: string;
  changes: ComponentChange[];
  summary: string;
}

export type CompareResult =
  | { ok: true; comparison: Comparison }
  | { ok: false; code: string | null; message: string };

const BASE = '/api/v1/studio';

/** Ask the server what changed since `base`. A refusal (no git, a revision
 *  that names nothing) is an answer with the server's own sentence. */
export async function fetchComparison(
  projectId: string,
  base = 'HEAD',
  fetcher: typeof fetch = fetch,
): Promise<CompareResult> {
  let res: Response;
  try {
    res = await fetcher(`${BASE}/projects/${projectId}/compare?base=${encodeURIComponent(base)}`, {
      credentials: 'include',
    });
  } catch (error) {
    return { ok: false, code: null, message: `Studio did not answer: ${error instanceof Error ? error.message : String(error)}` };
  }
  let body: unknown = null;
  try {
    body = await res.json();
  } catch {
    // Not JSON: an old host without the route, or a proxy's error page.
  }
  if (res.ok && body && typeof body === 'object') return { ok: true, comparison: body as Comparison };
  const record = (body && typeof body === 'object' ? body : {}) as Record<string, unknown>;
  // The server writes its reasons to follow "adk-studio: " on a terminal; a
  // banner starts a sentence.
  const message = typeof record.error === 'string' && record.error.trim() !== ''
    ? record.error.charAt(0).toUpperCase() + record.error.slice(1)
    : res.status === 404 || res.status === 405
      ? 'This Studio cannot compare with a commit. Update adk-studio.'
      : `The comparison failed (${res.status}).`;
  return { ok: false, code: typeof record.code === 'string' ? record.code : null, message };
}

/** `?compare=HEAD` (or another revision) asks to open in compare mode. The
 *  server decides which revisions it accepts; this only drops nonsense. */
export function compareFromQuery(search: string): string | null {
  const value = new URLSearchParams(search).get('compare');
  if (value === null) return null;
  const trimmed = value.trim();
  if (trimmed === '' || trimmed === '1' || trimmed === 'true') return 'HEAD';
  return trimmed.length <= 100 && !/\s/.test(trimmed) ? trimmed : null;
}

/** Node marks for the canvas: what is new and what was edited.
 *
 *  Agents and entrypoints are nodes. A tool server is drawn on the agents that
 *  hold it, so a server that was added or edited marks its agent as edited.
 *  Only nodes the canvas draws are marked. */
export function compareMarks(
  comparison: Comparison,
  drawn: ReadonlySet<string>,
): { added: string[]; changed: string[] } {
  const added = new Set<string>();
  const changed = new Set<string>();
  for (const change of comparison.changes) {
    if (change.change === 'removed') continue;
    if (change.component === 'agent' || change.component === 'entrypoint') {
      if (!drawn.has(change.id)) continue;
      (change.change === 'added' ? added : changed).add(change.id);
    } else if (change.component === 'tool_server' && change.node_id && drawn.has(change.node_id)) {
      changed.add(change.node_id);
    }
  }
  for (const id of added) changed.delete(id);
  return { added: [...added], changed: [...changed] };
}

const LABELS: Record<string, string> = {
  project: 'Project',
  agent: 'Agent',
  entrypoint: 'Entrypoint',
  tool_server: 'Tool server',
  test_suite: 'Tests',
  credential: 'Credential',
};

/** The short word in front of a change in the list. */
export function componentLabel(component: string): string {
  const known = LABELS[component];
  if (known) return known;
  const words = component.replace(/_/g, ' ');
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** The headline: "Changes since last commit", or since a named revision. */
export function compareHeadline(base: string): string {
  return base === 'HEAD' ? 'Changes since last commit' : `Changes since ${base}`;
}
