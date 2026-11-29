/** The workspace: where the project files are, and what happens to them on disk.
 *
 *  Only the local host has these routes. On a host without them (the
 *  Enterprise platform keeps projects in a database) `info()` resolves to
 *  `null` and everything built on it stays out of the way.
 */

import type { Finding } from './types';

const BASE = '/api/v1/studio';

export interface WorkspaceProject {
  id: string;
  name: string;
  revision: number;
  /** Project folder relative to the workspace root. */
  path: string | null;
}

export interface DiskProblem {
  path: string;
  project_id: string | null;
  message: string;
}

export interface WorkspaceInfo {
  root: string;
  version: string;
  project_file: string;
  layout_file: string;
  projects: WorkspaceProject[];
  problems: DiskProblem[];
}

export type DiskChangeKind = 'opened' | 'edited' | 'removed' | 'invalid';

export interface DiskChange {
  project_id: string | null;
  revision: number | null;
  kind: DiskChangeKind;
  path: string;
  message: string | null;
  /** `disk` for an edit made outside Studio, or the part of Studio that
   *  saved on someone's behalf, such as `builder`. */
  source?: string;
}

/** A finding as the server reports it for a project file. */
export interface FileFinding {
  code: string;
  severity: 'error' | 'warning';
  /** Dotted path into `studio.project.json`. */
  path: string;
  message: string;
}

export interface CheckReport {
  project: WorkspaceProject;
  summary: { errors: number; warnings: number };
  findings: FileFinding[];
}

async function get<T>(path: string): Promise<T | null> {
  const res = await fetch(BASE + path, { credentials: 'include' });
  if (res.status === 404) return null;
  if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
  return (await res.json()) as T;
}

export const workspaceApi = {
  /** `null` on a host that does not keep projects as files. */
  info: () => get<WorkspaceInfo>('/workspace'),
  check: (id: string) => get<CheckReport>(`/projects/${id}/check`),
  eventsUrl: `${BASE}/workspace/events`,
};

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** Place a file finding on the canvas.
 *
 *  A path under `agents.<id>` or `entrypoints.<id>` belongs to the node drawn
 *  for that component. One under `workflows.<id>.spec.nodes.<step>` belongs to
 *  the node drawn for that step, which `steps` names (an agent step is drawn
 *  as its agent); one about a whole workflow goes on the node `steps` names
 *  for the workflow. Anything else is about the project as a whole. Only ids
 *  the canvas actually draws are anchored, so a finding never points at a node
 *  that is not there. */
export function toCanvasFinding(
  finding: FileFinding,
  nodeIds: ReadonlySet<string>,
  steps: ReadonlyMap<string, string> = new Map(),
): Finding {
  const [collection, id, part, kind, step] = finding.path.split('.');
  const drawn = collection === 'workflows'
    ? (kind === 'nodes' && step ? steps.get(step) : id ? steps.get(id) : undefined)
    // A team's box carries its own findings; a member's go on its agent.
    : collection === 'teams'
      ? (part === 'members' && kind ? steps.get(kind) : id)
      : (collection === 'agents' || collection === 'entrypoints') && id !== undefined && UUID.test(id) ? id : undefined;
  const anchored = drawn !== undefined && nodeIds.has(drawn);
  return {
    code: finding.code,
    severity: finding.severity,
    message: finding.message,
    workflow: anchored ? 'main' : null,
    node: anchored ? drawn! : null,
    member: null,
    edge: null,
    toolServer: collection === 'toolsets' && id !== undefined && UUID.test(id) ? id : null,
  };
}

/** The part of `EventSource` used here, so tests can supply a fake. */
export interface ChangeSource {
  addEventListener(type: string, listener: (event: MessageEvent<string>) => void): void;
  close(): void;
}

/** Follow changes made to project files outside this window.
 *
 *  `EventSource` reconnects on its own after a drop. A change that happened
 *  while it was down is not replayed, so every (re)connection after the first
 *  reports `resync` and the caller re-reads what it shows. */
export function followWorkspace(
  handlers: { onChange: (change: DiskChange) => void; onResync: () => void },
  open: () => ChangeSource = () => new EventSource(workspaceApi.eventsUrl, { withCredentials: true }),
): () => void {
  const source = open();
  let connections = 0;
  source.addEventListener('open', () => {
    connections += 1;
    if (connections > 1) handlers.onResync();
  });
  source.addEventListener('change', (event) => {
    try {
      handlers.onChange(JSON.parse(event.data) as DiskChange);
    } catch {
      // A malformed event is not worth losing the stream over.
    }
  });
  source.addEventListener('resync', () => handlers.onResync());
  return () => source.close();
}

/** `support-desk/studio.project.json`, or just the file name at the root. */
export function projectFilePath(info: WorkspaceInfo, projectId: string): string | null {
  const project = info.projects.find((candidate) => candidate.id === projectId);
  if (!project || project.path === null) return null;
  return project.path === '.' ? info.project_file : `${project.path}/${info.project_file}`;
}
