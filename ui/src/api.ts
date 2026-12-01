/** The one place the UI talks to the core. Checks, metering and scoring all
 *  live in Rust; re-implementing them here would guarantee the two drift. */

import type { CaseRun, Estimate, Finding, Project } from './types';
import type { CanonicalAuthoringProject } from './generated/CanonicalAuthoringProject';
import { authoringToProject, projectToAuthoring } from './canonicalView';
import { explainInvalidDocument } from './documentProblems';
import type { RunSummary } from './runs';

const BASE = '/studio-next/api';

export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
    readonly details: Record<string, unknown> = {},
  ) {
    super(message);
  }
}

/** The parts of `window` the sign-in redirect touches, so tests can supply one. */
export interface Frame {
  readonly top: { readonly location: { href: string } } | null;
  readonly location: { href: string };
}

/** Studio runs inside the console's iframe. A lost session sends the whole
 *  console to its sign-in page, as the legacy Studio does, rather than leaving
 *  an error inside the frame that signing in again cannot reach. */
export function redirectToLogin(frame: Frame = window): void {
  try {
    (frame.top ?? frame).location.href = '/login';
  } catch {
    // A parent on another origin may refuse access; leave this frame instead.
    frame.location.href = '/login';
  }
}

/** The error for a failed response. The Studio server sends `{ error }` and the
 *  platform sends `{ error: <status reason>, message }`; either way the server's
 *  own sentence is surfaced verbatim, never replaced with generic text. */
function failure(res: Response, text: string): ApiError {
  if (res.status === 401) redirectToLogin();
  let details: Record<string, unknown> = {};
  try {
    const parsed: unknown = text ? JSON.parse(text) : null;
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
      details = parsed as Record<string, unknown>;
    }
  } catch {
    // Not JSON: a plain-text reason, or a proxy's error page.
  }
  const reason = [details.message, details.error]
    .find((value): value is string => typeof value === 'string' && value.trim().length > 0);
  const plain = text.trim();
  const message = reason
    ?? (plain && !plain.startsWith('<') && !plain.startsWith('{') ? plain : `request failed (${res.status})`);
  return new ApiError(res.status, message, details);
}

async function req<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(BASE + path, {
    ...init,
    credentials: 'include',
    headers: { 'content-type': 'application/json', ...(init?.headers ?? {}) },
  });
  const text = await res.text();
  if (!res.ok) throw failure(res, text);
  return (text ? JSON.parse(text) : null) as T;
}

async function reqText(path: string): Promise<string> {
  const res = await fetch(BASE + path, { credentials: 'include' });
  const text = await res.text();
  if (!res.ok) throw failure(res, text);
  return text;
}

/** One page of a cursor-paginated server list. */
export interface Page<T> {
  items: T[];
  next_cursor: string | null;
  has_more: boolean;
}

/** The most pages one list read follows, so a misbehaving cursor cannot loop. */
const MAX_LIST_PAGES = 50;

/** Largest page the Studio server returns. */
const LIST_PAGE_SIZE = 100;

const pagePath = (path: string, cursor: string | null) =>
  `${path}?limit=${LIST_PAGE_SIZE}${cursor ? `&cursor=${encodeURIComponent(cursor)}` : ''}`;

/** Read a list to its end by following `next_cursor` while `has_more`. */
export async function allPages<T>(
  fetchPage: (cursor: string | null) => Promise<Page<T>>,
): Promise<T[]> {
  const items: T[] = [];
  let cursor: string | null = null;
  for (let read = 0; read < MAX_LIST_PAGES; read += 1) {
    const page: Page<T> = await fetchPage(cursor);
    items.push(...page.items);
    if (!page.has_more || !page.next_cursor || page.next_cursor === cursor) break;
    cursor = page.next_cursor;
  }
  return items;
}

/** The canonical editor cannot open this project, but the legacy alias can:
 *  it has no canonical record (404), or it is a legacy project the server
 *  cannot yet save canonically (`legacy_migration_blocked`). */
export function opensThroughLegacyAlias(error: ApiError): boolean {
  return error.status === 404
    || (error.status === 422 && error.details.code === 'legacy_migration_blocked');
}

/// Which project a call concerns. The server holds no "open project" — one slot
/// for a whole process meant two people overwrote each other — so every call
/// that reads or writes a project names it.
const at = (path: string, id: string) =>
  `${path}${path.includes('?') ? '&' : '?'}project=${encodeURIComponent(id)}`;

export const api = {
  /// The workspace's saved projects, newest first, each with its workflows.
  /// One call feeds both the recent list and the existing-workflows picker.
  projects: async () => {
    const [legacy, canonical] = await Promise.all([
      allPages((cursor) => req<Page<ProjectSummary>>(pagePath('/projects', cursor))),
      canonicalApi.projects(),
    ]);
    const legacyIds = new Set(legacy.map((project) => project.id));
    return [
      ...canonical
        .filter((project) => !legacyIds.has(project.id))
        .map((project): ProjectSummary => ({
          id: project.id,
          name: project.name,
          description: project.description,
          updated_at: project.updated_at,
          workflows: [{ key: 'main', label: 'workflow', nodes: 1 }],
          composable: true,
        })),
      ...legacy.map((project) => ({ ...project, composable: false })),
    ].sort((left, right) => right.updated_at.localeCompare(left.updated_at));
  },
  getProject: async (id: string) => {
    try {
      const loaded = await canonicalApi.loadProject(id);
      canonicalSessions.set(id, loaded);
      return authoringToProject(loaded.authoring);
    } catch (error) {
      if (!(error instanceof ApiError) || !opensThroughLegacyAlias(error)) throw error;
      return req<Project>(at('/project', id));
    }
  },
  putProject: async (id: string, project: Project) => {
    const session = canonicalSessions.get(id);
    if (!session) {
      return req<Project>(at('/project', id), { method: 'PUT', body: JSON.stringify(project) });
    }
    const authoring = projectToAuthoring(project, session.authoring);
    let saved: Awaited<ReturnType<typeof canonicalApi.saveProject>>;
    try {
      saved = await canonicalApi.saveProject(id, session.metadata.current_revision, authoring);
    } catch (error) {
      // A project that is not complete yet is refused with codes; say what
      // is missing, by the names in the project that was sent.
      if (error instanceof ApiError) {
        throw new ApiError(error.status, explainInvalidDocument(error.message, authoring), error.details);
      }
      throw error;
    }
    canonicalSessions.set(id, saved);
    return authoringToProject(saved.authoring);
  },
  deleteProject: async (id: string) => {
    if (canonicalSessions.has(id)) {
      await canonicalApi.deleteProject(id);
      canonicalSessions.delete(id);
      return null;
    }
    return req<null>(at('/project', id), { method: 'DELETE' });
  },
  newProject: async (request: NewProject) => {
    // Every start now uses the canonical project store. Mixing canonical and
    // legacy creation was why some choices could draw a canvas but could not
    // Build, Run, Preview, or deploy.
    const loaded = await canonicalApi.createProject({
      name: request.name,
      template: request.start,
      ...(request.brief === undefined ? {} : { brief: request.brief }),
      source_project_ids: [...new Set((request.sources ?? []).map((source) => source.project))],
    });
    canonicalSessions.set(loaded.metadata.id, loaded);
    return {
      id: loaded.metadata.id,
      project: authoringToProject(loaded.authoring),
      opens: { plane: 'workflow' as const, workflow: 'main' },
    };
  },
  isCanonical: (id: string) => canonicalSessions.has(id),
  /** The revision this window last loaded or saved, when the project has one. */
  revision: (id: string) => canonicalSessions.get(id)?.metadata.current_revision ?? null,
  /** Put an earlier revision back as a new one, then load it. History is kept. */
  restore: async (id: string, targetRevision: number) => {
    const session = canonicalSessions.get(id);
    if (!session) throw new Error('this project has no revisions to restore');
    await canonicalApi.restoreProject(id, session.metadata.current_revision, targetRevision);
    const loaded = await canonicalApi.loadProject(id);
    canonicalSessions.set(id, loaded);
    return authoringToProject(loaded.authoring);
  },
  importProject: (json: string) =>
    req<Created>('/project/import', { method: 'POST', body: json }),
  check: (id: string) => req<Finding[]>(at('/check', id)),
  estimate: (id: string) => req<Estimate>(at('/estimate', id)),
  runCases: (id: string) => req<CaseRun>(at('/cases/run', id), { method: 'POST' }),
  setBaseline: (id: string) =>
    req<{ cases: number }>(at('/cases/baseline', id), { method: 'POST' }),
  generate: (id: string) =>
    req<{ files: { path: string; contents: string }[] }>(at('/generate', id)),
  document: (id: string, workflow: string | null) => canonicalSessions.has(id)
    ? canonicalApi.document(id)
    : reqText(at(workflow ? `/document?workflow=${encodeURIComponent(workflow)}` : '/document', id)),
  preflight: (id: string) => req<Destination[]>(at('/publish/preflight', id)),
  templates: async () => (await canonicalApi.templates()).map(toTemplateEntry),
  /** A new project from an agent library template. */
  newFromLibrary: async (name: string, templateId: string) => {
    const loaded = await canonicalApi.createProject({ name, template: 'library', library: templateId });
    canonicalSessions.set(loaded.metadata.id, loaded);
    return {
      id: loaded.metadata.id,
      project: authoringToProject(loaded.authoring),
      opens: { plane: 'workflow' as const, workflow: 'main' },
    };
  },
  /** Add a library template's agents to a saved project, as a new revision. */
  addFromLibrary: async (projectId: string, templateId: string) => {
    const session = canonicalSessions.get(projectId);
    if (!session) throw new Error('save the project before adding agents to it');
    const added = await canonicalApi.addLibraryTemplate(projectId, session.metadata.current_revision, templateId);
    return added.added;
  },
  openTemplate: async (id: string, version: string, name: string) => {
    const loaded = await canonicalApi.cloneTemplate(id, version, name);
    canonicalSessions.set(loaded.metadata.id, loaded);
    return {
      id: loaded.metadata.id,
      project: authoringToProject(loaded.authoring),
      opens: { plane: 'workflow' as const, workflow: 'main' },
    };
  },
  publish: (id: string, destination: string) =>
    req<{ files: { path: string; contents: string }[] }>(at('/publish', id), {
      method: 'POST',
      body: JSON.stringify({ destination }),
    }),
};

const canonicalSessions = new Map<string, LoadedAuthoringProject>();

const CANONICAL_BASE = '/api/v1/studio';

async function canonicalReq<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(CANONICAL_BASE + path, {
    ...init,
    credentials: 'include',
    headers: { 'content-type': 'application/json', ...(init?.headers ?? {}) },
  });
  const text = await res.text();
  if (!res.ok) throw failure(res, text);
  return (text ? JSON.parse(text) : null) as T;
}

async function platformReq<T>(path: string): Promise<T> {
  const res = await fetch(`/api/v1${path}`, { credentials: 'include' });
  const text = await res.text();
  if (!res.ok) throw failure(res, text);
  return (text ? JSON.parse(text) : null) as T;
}

/** Where Studio reaches a provider: its own endpoint, or one the person set
 *  with OPENAI_BASE_URL or ANTHROPIC_BASE_URL. */
export interface ModelEndpoint {
  provider: string;
  url: string;
  custom: boolean;
  /** The variable that set it, when `custom`. */
  variable?: string;
}

/** `GET /models?provider=…`: the models an endpoint offers for conversation. */
export interface ModelList {
  endpoint: ModelEndpoint;
  models: { id: string; name?: string }[];
  /** Listed models that cannot hold a conversation (embeddings, speech, images). */
  hidden: number;
}

export interface CanonicalProjectSummary {
  id: string;
  name: string;
  description: string;
  current_revision: number;
  current_pipeline_revision: number | null;
  updated_at: string;
}

/** The agent library (`GET /library`): ready-made templates kept as data in
 *  the Studio binary. */
export type LibraryTool = 'web_search' | 'draw' | 'charts';
export type LibraryLevel = 'simple' | 'intermediate' | 'advanced';

export interface LibraryAgent {
  key: string;
  name: string;
  description: string;
  instruction: string;
  model?: string;
  temperature?: number;
  max_output_tokens?: number;
  tools?: LibraryTool[];
}

export interface LibraryFlow {
  key: string;
  name: string;
  kind: 'sequential' | 'parallel' | 'loop' | 'route';
  steps?: string[];
  max_iterations?: number;
  instruction?: string;
  routes?: { label: string; to: string }[];
  default?: string;
  model?: string;
}

export interface LibraryTemplate {
  id: string;
  name: string;
  category: string;
  category_name: string;
  summary: string;
  description: string;
  level: LibraryLevel;
  tags: string[];
  agents: LibraryAgent[];
  flows?: LibraryFlow[];
  entry: string;
  starters: string[];
  tests: { name: string; say: string; reply: string; expect: string[] }[];
  shape: 'agent' | 'workflow' | 'team';
  tools: LibraryTool[];
}

export interface LibraryListing {
  categories: { key: string; name: string; count: number }[];
  templates: LibraryTemplate[];
}

export interface LibraryAdded {
  entry_agent_id: string;
  entrypoint_id: string;
  entrypoint_name: string;
  agents: number;
}

export interface LoadedAuthoringProject {
  metadata: CanonicalProjectSummary;
  authoring: CanonicalAuthoringProject;
}

export type LocalRunStatus =
  | 'starting' | 'ready' | 'running' | 'completed' | 'cancelled' | 'failed' | 'stopped';

export interface LocalRunRecord {
  id: string;
  workspace_id: string;
  project_id: string;
  project_revision: number;
  snapshot_id: string;
  snapshot_checksum: string;
  target: 'native' | 'managed';
  build_id: string;
  entrypoint_id: string;
  entrypoint_manifest_checksum: string;
  binding_fingerprint: string;
  effective_policy_fingerprint: string;
  app_name: string;
  user_id: string;
  status: LocalRunStatus;
  created_at: string;
  /** Tokens the run's model calls have reported. Absent on an older host. */
  tokens_used?: number;
  /** The run's token ceiling; absent when it has none. */
  max_tokens?: number | null;
  /** Why the host ended the run by itself, when it did. */
  stop_reason?: string | null;
}

/** The host's answer to a message sent to a running turn. */
export interface SteerReceipt {
  run_id: string;
  status: 'accepted';
  steer_id: string;
}

export interface TargetEvent {
  protocol_version: string;
  request_id: string | null;
  session_id: string | null;
  sequence: number;
  event: string;
  payload?: Record<string, unknown> | null;
}

export type PipelinePreset = 'simple' | 'platform' | 'governed' | 'external';
export type PipelineEmitter = 'automatic' | 'managed_definition' | 'native_rust';
export type PipelineBuildExecutor = 'local' | 'enterprise' | 'external';
export type PipelineRunLocation = 'local' | 'enterprise_preview' | 'external';
export type PipelineDeploymentController = 'none' | 'enterprise' | 'external';
export type PipelineGate =
  | 'validate' | 'tests' | 'evaluation' | 'approval' | 'provenance' | 'protocol_smoke';

export interface PipelineStrategy {
  schema_version: number;
  preset: PipelinePreset;
  snapshot: 'on_run' | 'on_release' | 'manual';
  emitter: PipelineEmitter;
  build_executor: PipelineBuildExecutor;
  run_location: PipelineRunLocation;
  deployment_controller: PipelineDeploymentController;
  gates: PipelineGate[];
}

export interface PipelineStrategyState {
  project_id: string;
  revision: number;
  strategy: PipelineStrategy;
  updated_by: string;
  updated_at: string;
}

export interface EffectivePipeline {
  emitter: PipelineEmitter;
  build_executor: PipelineBuildExecutor;
  run_location: PipelineRunLocation;
  deployment_controller: PipelineDeploymentController;
}

/** What Studio says about evidence from developer-owned CI. There is no
 *  `verified`: CI signs with a key it chose itself, so evidence that passes
 *  every check is self-attested, never verified, and no gate accepts it. */
export type ExternalVerification =
  | { status: 'self_attested'; signing_key_id: string }
  | { status: 'unverified'; reasons: string[] };

export interface PipelineBuildRecord {
  id: string;
  effective_pipeline: EffectivePipeline;
  workspace_id: string;
  snapshot_id: string;
  snapshot_checksum: string;
  entrypoint_id: string;
  status: 'queued' | 'building' | 'succeeded' | 'failed' | 'unverified';
  evidence: null | {
    output: { checksum_sha256: string };
    tests_passed: boolean;
    protocol_smoke: { handshake: boolean; entrypoint_discovery: boolean; scripted_turn: boolean; cancellation: boolean; shutdown: boolean };
  };
  output_artifact_id: string | null;
  /** Only on a build registered by external CI, which is always `unverified`. */
  external_verification: ExternalVerification | null;
  created_at: string;
}

export interface ExecutionSnapshotRecord {
  id: string;
  project_id: string;
  project_revision: number;
  target: 'native' | 'managed';
  snapshot_checksum: string;
  artifact_id: string;
  retention: 'ephemeral' | 'durable';
}

export interface CanonicalBuildResult {
  snapshot: ExecutionSnapshotRecord;
  builds: PipelineBuildRecord[];
}

export type PreviewStatus =
  | 'starting' | 'ready' | 'running' | 'completed' | 'cancelled' | 'failed' | 'stopped' | 'expired';

export interface PreviewSessionRecord {
  id: string;
  snapshot_id: string;
  snapshot_checksum: string;
  build_id: string;
  build_artifact_checksum: string;
  entrypoint_id: string;
  entrypoint_manifest_checksum: string;
  target: 'native' | 'managed';
  environment: { environment_id: string | null };
  limits: { expires_in_seconds: number; max_turns: number; max_cost_micros: number };
  status: PreviewStatus;
  turn_count: number;
  spent_cost_micros: number;
  expires_at: string;
  failure: string | null;
}

export interface EnterpriseEnvironment {
  id: string;
  name: string;
  slug: string;
  status: string;
  promotion_order: number;
}

export interface StudioReleaseRecord {
  id: string;
  project_id: string;
  snapshot_id: string;
  snapshot_checksum: string;
  version: string;
  name: string;
  warnings: string[];
  acknowledgements: string[];
  compatible_build_ids: string[];
  gate_evidence: { build_id: string; output_checksum: string };
  created_at: string;
}

export interface DeploymentRequest {
  release_id: string;
  build_id: string;
  entrypoint_id: string;
  environment_id: string;
  policy: { health_timeout_seconds: number; max_restarts: number };
  activations?: ActivationBinding[];
  ingress?: IngressBinding[];
}

export interface ActivationBinding {
  id: string;
  kind: 'manual' | 'api' | 'webhook' | 'schedule' | 'event' | 'file_watch' | 'realtime';
  content_mapping: Record<string, string>;
  deduplication_key: string | null;
  callback_url: string | null;
}

export interface IngressBinding {
  activation_id: string;
  protocol: 'http' | 'sse' | 'web_socket' | 'a2a' | 'acp' | 'awp' | 'generated_target';
  protocol_version: string;
  route: string;
  authentication: 'workspace_session' | 'api_key' | 'oauth2' | 'workload_identity' | 'mutual_tls' | 'signed_webhook';
  certificate_credential_id?: string | null;
  policy: { allowed_origins: string[]; allowed_networks: string[]; requests_per_minute: number; max_body_bytes: number; retry_attempts: number };
}

export interface DeploymentValidation {
  valid: boolean;
  release_id: string;
  build_id: string;
  entrypoint_id: string;
  environment_id: string;
  binding_set: { fingerprint: string };
  warnings: string[];
}

export interface StudioDeploymentRecord {
  id: string;
  agent_id: string;
  agent_version_id: string;
  release_id: string;
  build_id: string;
  environment_id: string;
  deployment_revision: number;
  previous_deployment_id: string | null;
  promotion_source_deployment_id: string | null;
  rollback_of_deployment_id: string | null;
  status: 'pending' | 'activating' | 'healthy' | 'failed';
  active: boolean;
  failure: string | null;
  /** The run that serves the deployment once its health check passed. */
  runtime_session_id: string | null;
  deployed_at: string;
  binding_set?: { activations?: ActivationBinding[] };
}

export const canonicalApi = {
  projects: () => allPages((cursor) =>
    canonicalReq<Page<CanonicalProjectSummary>>(pagePath('/projects', cursor))),
  createProject: (request: {
    name: string;
    template: 'blank' | 'llm' | 'library' | Start;
    brief?: string;
    source_project_ids?: string[];
    /** With `template: library`, the library template's id. */
    library?: string;
  }) =>
    canonicalReq<LoadedAuthoringProject>('/projects/new', {
      method: 'POST',
      body: JSON.stringify(request),
    }),
  templates: () => canonicalReq<CanonicalTemplatePackage[]>('/templates'),
  library: () => canonicalReq<LibraryListing>('/library'),
  /** The models a provider offers at the endpoint Studio reaches it at. */
  models: (provider: string, refresh = false) =>
    canonicalReq<ModelList>(`/models?provider=${encodeURIComponent(provider)}${refresh ? '&refresh=true' : ''}`),
  addLibraryTemplate: (projectId: string, expectedRevision: number, templateId: string) =>
    canonicalReq<LoadedAuthoringProject & { added: LibraryAdded }>(
      `/projects/${projectId}/library/${encodeURIComponent(templateId)}`,
      { method: 'POST', body: JSON.stringify({ expected_revision: expectedRevision }) },
    ),
  cloneTemplate: (id: string, version: string, name: string) =>
    canonicalReq<LoadedAuthoringProject>(`/templates/${encodeURIComponent(id)}/clone`, {
      method: 'POST',
      body: JSON.stringify({ version, name }),
    }),
  loadProject: (id: string) => canonicalReq<LoadedAuthoringProject>(`/projects/${id}/authoring`),
  saveProject: (id: string, expectedRevision: number, authoring: CanonicalAuthoringProject) =>
    canonicalReq<LoadedAuthoringProject>(`/projects/${id}/authoring`, {
      method: 'PUT',
      body: JSON.stringify({ expected_revision: expectedRevision, authoring }),
    }),
  deleteProject: (id: string) =>
    canonicalReq<null>(`/projects/${id}`, { method: 'DELETE' }),
  restoreProject: (id: string, expectedRevision: number, targetRevision: number) =>
    canonicalReq<unknown>(`/projects/${id}/restore`, {
      method: 'POST',
      body: JSON.stringify({ expected_revision: expectedRevision, target_revision: targetRevision }),
    }),
  document: (id: string) => canonicalReqText(`/projects/${id}/authoring-document`),
  pipelineStrategy: (id: string) =>
    canonicalReq<PipelineStrategyState>(`/projects/${id}/pipeline-strategy`),
  savePipelineStrategy: (id: string, expectedRevision: number, strategy: PipelineStrategy) =>
    canonicalReq<PipelineStrategyState>(`/projects/${id}/pipeline-strategy`, {
      method: 'PUT',
      body: JSON.stringify({ expected_revision: expectedRevision, strategy }),
    }),
  /** Snapshot the project and build each entrypoint. `onRequested` is called
   *  once the snapshot exists and the builds are asked for: a local build
   *  answers only when it has compiled and checked the target, so from then
   *  until it answers, compiling is what is happening. An unchanged snapshot
   *  answers at once with the build the server already verified. */
  buildProject: async (id: string, onRequested?: () => void): Promise<CanonicalBuildResult> => {
    let loaded = canonicalSessions.get(id);
    if (!loaded) {
      loaded = await canonicalReq<LoadedAuthoringProject>(`/projects/${id}/authoring`);
      canonicalSessions.set(id, loaded);
    }
    const entrypointIds = loaded.authoring.entrypoints.map((entrypoint) => entrypoint.id);
    if (entrypointIds.length === 0) {
      throw new ApiError(422, 'Add a Trigger and connect it to an agent before building.');
    }
    const snapshot = await canonicalReq<ExecutionSnapshotRecord>(`/projects/${id}/snapshots`, {
      method: 'POST',
      headers: { 'idempotency-key': crypto.randomUUID() },
      body: JSON.stringify({
        revision: loaded.metadata.current_revision,
        target: 'native',
        entrypoint_ids: entrypointIds,
        retention: 'durable',
        expires_at: null,
      }),
    });
    onRequested?.();
    const builds: PipelineBuildRecord[] = [];
    for (const entrypointId of entrypointIds) {
      builds.push(await canonicalReq<PipelineBuildRecord>(`/snapshots/${snapshot.id}/builds`, {
        method: 'POST',
        body: JSON.stringify({ entrypoint_id: entrypointId, overrides: {} }),
      }));
    }
    return { snapshot, builds };
  },
  build: (id: string) => canonicalReq<PipelineBuildRecord>(`/builds/${id}`),
  /// `onProgress` receives every poll. Without it the caller saw a 15-minute
  /// silence and then a result, which is what made "Preparing target…" opaque.
  waitForBuild: async (
    id: string,
    timeoutMs = 15 * 60 * 1000,
    onProgress?: (build: PipelineBuildRecord) => void,
  ): Promise<PipelineBuildRecord> => {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      const build = await canonicalReq<PipelineBuildRecord>(`/builds/${id}`);
      onProgress?.(build);
      if (build.status === 'succeeded') return build;
      if (build.status === 'failed' || build.status === 'unverified') {
        throw new ApiError(422, 'The Enterprise build did not complete successfully. Try Build again; if it repeats, contact support.');
      }
      await new Promise((resolve) => window.setTimeout(resolve, 1500));
    }
    throw new ApiError(504, 'The Enterprise build is still processing. You can leave this screen and try again shortly.');
  },
  previewCandidates: (id: string) =>
    canonicalReq<PipelineBuildRecord[]>(`/projects/${id}/preview-candidates`),
  /** Every workspace environment, in promotion order, read page by page. */
  environments: () => allPages((cursor) =>
    platformReq<Page<EnterpriseEnvironment>>(pagePath('/environments', cursor))),
  releases: (projectId: string) =>
    canonicalReq<StudioReleaseRecord[]>(`/projects/${projectId}/releases`),
  publishRelease: (
    projectId: string,
    request: {
      snapshot_id: string;
      build_id: string;
      version: string;
      name: string;
      warnings: string[];
      acknowledgements: string[];
    },
  ) => canonicalReq<StudioReleaseRecord>(`/projects/${projectId}/releases`, {
    method: 'POST',
    headers: { 'idempotency-key': crypto.randomUUID() },
    body: JSON.stringify(request),
  }),
  validateDeployment: (request: DeploymentRequest) =>
    canonicalReq<DeploymentValidation>('/deployments/validate', {
      method: 'POST', body: JSON.stringify(request),
    }),
  /** A project's deployments, newest revisions included. */
  deployments: (projectId: string) =>
    canonicalReq<StudioDeploymentRecord[]>(`/deployments?project_id=${encodeURIComponent(projectId)}`),
  deploy: (request: DeploymentRequest) =>
    canonicalReq<StudioDeploymentRecord>('/deployments', {
      method: 'POST',
      headers: { 'idempotency-key': crypto.randomUUID() },
      body: JSON.stringify(request),
    }),
  promoteDeployment: (id: string, destinationEnvironmentId: string) =>
    canonicalReq<StudioDeploymentRecord>(`/deployments/${id}/promote`, {
      method: 'POST',
      headers: { 'idempotency-key': crypto.randomUUID() },
      body: JSON.stringify({ destination_environment_id: destinationEnvironmentId }),
    }),
  rollbackDeployment: (id: string) =>
    canonicalReq<StudioDeploymentRecord>(`/deployments/${id}/rollback`, {
      method: 'POST', headers: { 'idempotency-key': crypto.randomUUID() },
    }),
  startPreview: (
    buildId: string,
    environmentId: string | null,
    limits = { expires_in_seconds: 1800, max_turns: 20, max_cost_micros: 1_000_000 },
  ) => canonicalReq<PreviewSessionRecord>('/preview-sessions', {
    method: 'POST',
    body: JSON.stringify({
      build_id: buildId,
      environment: { environment_id: environmentId },
      limits,
    }),
  }),
  preview: (id: string) => canonicalReq<PreviewSessionRecord>(`/preview-sessions/${id}`),
  previewTurn: (id: string, text: string) => canonicalReq<PreviewSessionRecord>(`/preview-sessions/${id}/turns`, {
    method: 'POST', body: JSON.stringify({ text }),
  }),
  previewState: (id: string) => canonicalReq<Record<string, unknown>>(`/preview-sessions/${id}/state`),
  answerPreviewInterrupt: (id: string, interruptId: string, response: unknown) =>
    canonicalReq<PreviewSessionRecord>(`/preview-sessions/${id}/interrupt-response`, {
      method: 'POST', body: JSON.stringify({ interrupt_id: interruptId, response }),
    }),
  resumePreview: (id: string, checkpointId: string | null = null) =>
    canonicalReq<PreviewSessionRecord>(`/preview-sessions/${id}/resume`, {
      method: 'POST', body: JSON.stringify({ checkpoint_id: checkpointId }),
    }),
  cancelPreview: (id: string, reason?: string) => canonicalReq<PreviewSessionRecord>(`/preview-sessions/${id}/cancel`, {
    method: 'POST', body: JSON.stringify({ reason: reason ?? null }),
  }),
  stopPreview: (id: string) => canonicalReq<PreviewSessionRecord>(`/preview-sessions/${id}/stop`, { method: 'POST' }),
  previewEventsUrl: (id: string, after = 0) => `${CANONICAL_BASE}/preview-sessions/${id}/events?after=${after}`,
  /** `maxTokens` is this run's token ceiling. Left out, the host uses the
   *  entrypoint's invocation budget, when the project has one. */
  startRun: (
    id: string,
    entrypointId?: string,
    mode: 'live' | 'deterministic' = 'live',
    buildId?: string,
    maxTokens?: number,
  ) =>
    canonicalReq<LocalRunRecord>(`/projects/${id}/runs`, {
      method: 'POST',
      body: JSON.stringify({
        entrypoint_id: entrypointId ?? null,
        build_id: buildId ?? null,
        mode,
        ...(maxTokens === undefined ? {} : { max_tokens: maxTokens }),
      }),
    }),
  run: (id: string) => canonicalReq<LocalRunRecord>(`/runs/${id}`),
  /** Every run the host holds for this workspace, newest first. A host
   *  without the route answers 404; see `useRuns`. */
  runs: () => canonicalReq<RunSummary[]>('/runs'),
  /** Forget the finished runs. The host stops any whose worker is still up. */
  clearFinishedRuns: () => canonicalReq<{ cleared: string[] }>('/runs', { method: 'DELETE' }),
  /** Send a message to the turn that is running now. Refused with 409 and
   *  `run_no_active_turn` when no turn is in flight. */
  steerRun: (id: string, text: string) => canonicalReq<SteerReceipt>(`/runs/${id}/steer`, {
    method: 'POST', body: JSON.stringify({ text }),
  }),
  /** Allow or deny a tool call the run is holding. The turn carries on by itself. */
  decideToolCall: (id: string, callId: string, allow: boolean, reason?: string) =>
    canonicalReq<{ run_id: string; call_id: string; status: 'allowed' | 'denied' }>(`/runs/${id}/tool-decisions`, {
      method: 'POST',
      body: JSON.stringify({ call_id: callId, allow, ...(reason ? { reason } : {}) }),
    }),
  /** Send a message and return as soon as the run has taken it; the turn
   *  arrives on the event stream. Waiting for the whole turn would hold a
   *  connection open for its length, and a browser has only six per host:
   *  with a page's event streams beside it, the call that ends the turn
   *  (allowing a held tool call) could wait behind it forever. */
  sendInput: (id: string, text: string) => canonicalReq<LocalRunRecord>(`/runs/${id}/input?wait=false`, {
    method: 'POST', body: JSON.stringify({ text }),
  }),
  cancelRun: (id: string, reason?: string) => canonicalReq<LocalRunRecord>(`/runs/${id}/cancel`, {
    method: 'POST', body: JSON.stringify({ reason: reason ?? null }),
  }),
  stopRun: (id: string) => canonicalReq<LocalRunRecord>(`/runs/${id}/stop`, { method: 'POST' }),
  /** Continue an ended conversation in a new run that remembers it. */
  continueRun: (id: string) =>
    canonicalReq<{ run_id: string; continues: string; remembered: number }>(`/runs/${id}/continue`, { method: 'POST' }),
  runState: (id: string) => canonicalReq<Record<string, unknown>>(`/runs/${id}/state`),
  answerRunInterrupt: (id: string, interruptId: string, response: unknown) =>
    canonicalReq<LocalRunRecord>(`/runs/${id}/interrupt-response`, {
      method: 'POST', body: JSON.stringify({ interrupt_id: interruptId, response }),
    }),
  resumeRun: (id: string, checkpointId: string | null = null) =>
    canonicalReq<LocalRunRecord>(`/runs/${id}/resume`, {
      method: 'POST', body: JSON.stringify({ checkpoint_id: checkpointId }),
    }),
  runEventsUrl: (id: string, after = 0) => `${CANONICAL_BASE}/runs/${id}/events?after=${after}`,
  /** Send a form an agent drew. Rejected, with the host's reason, when a
   *  value does not fit or that version was already sent. */
  sendForm: (runId: string, payload: import('./drawn/drawnModel').FormSendPayload) =>
    canonicalReq<unknown>(`/runs/${runId}/forms`, { method: 'POST', body: JSON.stringify(payload) }),
  /** What the person sent to a run, for a transcript read back later. */
  runInputs: (id: string) =>
    canonicalReq<{ id: string; text: string; after_sequence: number; sent_at: string }[]>(`/runs/${id}/inputs`),
};

async function canonicalReqText(path: string): Promise<string> {
  const res = await fetch(CANONICAL_BASE + path, { credentials: 'include' });
  const text = await res.text();
  if (!res.ok) throw failure(res, text);
  return text;
}

/// The six ways to start, exactly as `adk_studio_next::start::Start`.
export type Start = 'agent' | 'workflow' | 'describe' | 'blank_team' | 'team_from';

export interface WorkflowRef {
  project: string;
  key: string;
}

export interface NewProject {
  name: string;
  start: Start;
  brief?: string;
  sources?: WorkflowRef[];
}

/// A created project and the plane it opens on. The start decides the plane, so
/// the server says which rather than the UI guessing.
export interface Created {
  id: string;
  project: Project;
  opens: { plane: 'team' } | { plane: 'workflow'; workflow: string };
}

export interface WorkflowSummary {
  key: string;
  label: string;
  nodes: number;
}

export interface ProjectSummary {
  id: string;
  name: string;
  description: string;
  updated_at: string;
  workflows: WorkflowSummary[];
  /** Only canonical projects can be copied into a new runnable composition. */
  composable: boolean;
}

export interface TemplateEntry {
  id: string;
  version: string;
  name: string;
  description: string;
  vertical: string;
  level: 'simple' | 'intermediate' | 'advanced';
  agents: number;
  credentials: string[];
  services: string[];
  /** Set when the entry cannot be used here — reported before it is opened. */
  unavailable: string | null;
}

interface CanonicalTemplatePackage {
  id: string;
  version: string;
  name: string;
  description: string;
  vertical: string;
  category: string;
  tags: string[];
  availability: { status: 'available' } | { status: 'unavailable'; reason: string };
  requirements: {
    capabilities: string[];
    bindings: { kind: 'credential' | 'service'; key: string; required: boolean }[];
  };
  content: null | { project: { agents: Record<string, unknown> } };
}

function toTemplateEntry(template: CanonicalTemplatePackage): TemplateEntry {
  const level = ['simple', 'intermediate', 'advanced'].includes(template.category)
    ? template.category as TemplateEntry['level']
    : 'intermediate';
  return {
    id: template.id,
    version: template.version,
    name: template.name,
    description: template.description,
    vertical: template.vertical,
    level,
    agents: Object.keys(template.content?.project.agents ?? {}).length,
    credentials: template.requirements.bindings
      .filter((binding) => binding.kind === 'credential' && binding.required)
      .map((binding) => binding.key.toUpperCase()),
    services: template.requirements.bindings
      .filter((binding) => binding.kind === 'service' && binding.required)
      .map((binding) => binding.key),
    unavailable: template.availability.status === 'unavailable'
      ? template.availability.reason
      : null,
  };
}

export interface Destination {
  key: string;
  label: string;
  detail: string;
  /** Empty when the destination is available. Reported before the attempt. */
  blockers: string[];
}
