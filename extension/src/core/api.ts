/**
 * Shapes of the Studio HTTP API, with tolerant readers: the server is a
 * separate binary that may be older or newer than this extension, so nothing
 * here trusts a field to be present.
 */

export interface ProjectRef {
  id: string;
  name: string;
  revision: number;
  /** Project folder relative to the workspace root; "." when the root is the project. */
  path: string;
}

export interface WorkspaceProblem {
  path: string;
  projectId: string | undefined;
  message: string;
}

export interface WorkspaceListing {
  root: string;
  version: string;
  projectFile: string;
  layoutFile: string;
  projects: ProjectRef[];
  problems: WorkspaceProblem[];
}

export type FindingSeverity = 'error' | 'warning';

export interface Finding {
  code: string;
  severity: FindingSeverity;
  /** Dotted path into studio.project.json; empty for the whole document. */
  path: string;
  message: string;
}

export interface CheckResult {
  project: ProjectRef | undefined;
  errors: number;
  warnings: number;
  findings: Finding[];
}

export type WorkspaceChangeKind = 'opened' | 'edited' | 'removed' | 'invalid';

export interface WorkspaceChange {
  projectId: string | undefined;
  revision: number | undefined;
  kind: WorkspaceChangeKind | string;
  path: string;
  message: string;
}

export const DEFAULT_PROJECT_FILE = 'studio.project.json';
export const DEFAULT_LAYOUT_FILE = 'studio.layout.json';

type Json = Record<string, unknown>;

function record(value: unknown): Json | undefined {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Json) : undefined;
}

function text(value: unknown, fallback = ''): string {
  return typeof value === 'string' ? value : fallback;
}

function count(value: unknown): number {
  return typeof value === 'number' && Number.isFinite(value) ? value : 0;
}

function list(value: unknown): unknown[] {
  return Array.isArray(value) ? value : [];
}

function readProject(value: unknown): ProjectRef | undefined {
  const item = record(value);
  if (item === undefined || typeof item.id !== 'string' || item.id === '') {
    return undefined;
  }
  return {
    id: item.id,
    name: text(item.name, item.id) || item.id,
    revision: count(item.revision),
    path: text(item.path, '.') || '.',
  };
}

export function readWorkspace(value: unknown): WorkspaceListing {
  const body = record(value);
  if (body === undefined) {
    throw new Error('The Studio server returned a workspace listing that is not a JSON object.');
  }
  const projects: ProjectRef[] = [];
  for (const entry of list(body.projects)) {
    const project = readProject(entry);
    if (project !== undefined) {
      projects.push(project);
    }
  }
  const problems: WorkspaceProblem[] = [];
  for (const entry of list(body.problems)) {
    const item = record(entry);
    if (item === undefined) {
      continue;
    }
    problems.push({
      path: text(item.path, '.') || '.',
      projectId: typeof item.project_id === 'string' && item.project_id !== '' ? item.project_id : undefined,
      message: text(item.message, 'Studio could not load this file.'),
    });
  }
  return {
    root: text(body.root),
    version: text(body.version),
    projectFile: text(body.project_file, DEFAULT_PROJECT_FILE) || DEFAULT_PROJECT_FILE,
    layoutFile: text(body.layout_file, DEFAULT_LAYOUT_FILE) || DEFAULT_LAYOUT_FILE,
    projects,
    problems,
  };
}

export function readCheck(value: unknown): CheckResult {
  const body = record(value);
  if (body === undefined) {
    throw new Error('The Studio server returned a check result that is not a JSON object.');
  }
  const findings: Finding[] = [];
  for (const entry of list(body.findings)) {
    const item = record(entry);
    if (item === undefined) {
      continue;
    }
    findings.push({
      code: text(item.code),
      severity: item.severity === 'warning' ? 'warning' : 'error',
      path: text(item.path),
      message: text(item.message, text(item.code, 'Studio reported a finding.')),
    });
  }
  const summary = record(body.summary);
  const counted = (severity: FindingSeverity): number =>
    findings.filter((finding) => finding.severity === severity).length;
  return {
    project: readProject(body.project),
    errors: summary !== undefined && typeof summary.errors === 'number' ? summary.errors : counted('error'),
    warnings: summary !== undefined && typeof summary.warnings === 'number' ? summary.warnings : counted('warning'),
    findings,
  };
}

/** Reads the data of a `change` event; undefined when it is not usable JSON. */
export function readChange(data: string): WorkspaceChange | undefined {
  let value: unknown;
  try {
    value = JSON.parse(data);
  } catch {
    return undefined;
  }
  const body = record(value);
  if (body === undefined) {
    return undefined;
  }
  return {
    projectId: typeof body.project_id === 'string' && body.project_id !== '' ? body.project_id : undefined,
    revision: typeof body.revision === 'number' ? body.revision : undefined,
    kind: text(body.kind),
    path: text(body.path),
    message: text(body.message),
  };
}

/** The id of a project returned by `POST projects/new`. */
export function readCreatedProjectId(value: unknown): string | undefined {
  const metadata = record(record(value)?.metadata);
  return metadata !== undefined && typeof metadata.id === 'string' && metadata.id !== '' ? metadata.id : undefined;
}

/** The most useful message in an error response body. */
export function readErrorMessage(body: string, status: number): string {
  const trimmed = body.trim();
  if (trimmed !== '') {
    try {
      const parsed = record(JSON.parse(trimmed));
      if (parsed !== undefined) {
        for (const key of ['message', 'error', 'detail']) {
          const value = parsed[key];
          if (typeof value === 'string' && value.trim() !== '') {
            return value.trim();
          }
          const nested = record(value);
          if (nested !== undefined && typeof nested.message === 'string' && nested.message.trim() !== '') {
            return nested.message.trim();
          }
        }
      }
    } catch {
      // Not JSON: fall through to the text itself.
    }
    if (trimmed.length <= 300 && !trimmed.startsWith('<')) {
      return trimmed;
    }
  }
  return `The Studio server answered with HTTP ${status}.`;
}

/**
 * Relative path (POSIX separators) of the project file a listing entry or a
 * refused-file entry refers to. `path` is normally the project folder, but a
 * path that already names a JSON file is used as it is.
 */
export function projectFileRelativePath(entryPath: string, projectFile = DEFAULT_PROJECT_FILE): string {
  const clean = entryPath.replace(/\\/g, '/').replace(/^\.\/+/, '').replace(/\/+$/, '');
  if (clean === '' || clean === '.') {
    return projectFile;
  }
  if (clean.toLowerCase().endsWith('.json')) {
    return clean;
  }
  return `${clean}/${projectFile}`;
}

export function plural(n: number, singular: string, pluralForm = `${singular}s`): string {
  return `${n} ${n === 1 ? singular : pluralForm}`;
}

/** "2 errors, 1 warning", or "no findings". */
export function findingsSummary(errors: number, warnings: number): string {
  const parts: string[] = [];
  if (errors > 0) {
    parts.push(plural(errors, 'error'));
  }
  if (warnings > 0) {
    parts.push(plural(warnings, 'warning'));
  }
  return parts.length === 0 ? 'no findings' : parts.join(', ');
}

/**
 * Whether a path names a project file, whatever document scheme it came from
 * (the git side of a comparison has the same path as the file on disk).
 */
export function isProjectFilePath(path: string): boolean {
  const name = path.split(/[\\/]/).pop() ?? '';
  return name === DEFAULT_PROJECT_FILE;
}
