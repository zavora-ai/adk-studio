import { afterEach, describe, expect, it, vi } from 'vitest';

import { ApiError, allPages, api, canonicalApi, redirectToLogin } from './api';

const json = (value: unknown, status = 200) => Promise.resolve(new Response(JSON.stringify(value), {
  status,
  headers: { 'content-type': 'application/json' },
}));

const loadedProject = (id: string, entrypointIds: string[]) => ({
  metadata: {
    id,
    name: 'Build test',
    description: '',
    current_revision: 4,
    current_pipeline_revision: 1,
    updated_at: '2026-08-25T00:00:00Z',
  },
  authoring: {
    schema_version: '1',
    project_id: id,
    name: 'Build test',
    description: '',
    agents: [],
    entrypoints: entrypointIds.map((entrypointId) => ({
      id: entrypointId,
      activation_id: `activation-${entrypointId}`,
      key: entrypointId,
      name: entrypointId,
      mode: 'conversation',
      agent_id: `agent-${entrypointId}`,
    })),
  },
});

const runnableProject = (id: string, name = 'Runnable project') => ({
  metadata: {
    id,
    name,
    description: '',
    current_revision: 1,
    current_pipeline_revision: null,
    updated_at: '2026-08-25T00:00:00Z',
  },
  authoring: {
    schema_version: '3.0',
    project_id: id,
    name,
    description: '',
    agents: [{
      id: `agent-${id}`, name: 'Assistant', description: '', kind: 'llm', provider: 'openai',
      model: 'gpt-5-mini', instruction: 'Help.', temperature: null, max_output_tokens: 4096,
      members: [], shared_state: null, max_iterations: null, condition: null, if_true: null,
      if_false: null, routes: [], default_route: null, code_runtime: null, max_error_chars: null,
      x: 240, y: 180,
    }],
    entrypoints: [{
      id: `entry-${id}`, activation_id: `activation-${id}`, key: 'chat', name: 'Chat',
      mode: 'conversation', agent_id: `agent-${id}`,
    }],
  },
});

afterEach(() => vi.unstubAllGlobals());

describe('canonical builds', () => {
  it('creates one durable snapshot and builds every entrypoint', async () => {
    const fetch = vi.fn()
      .mockImplementationOnce(() => json(loadedProject('project-build-two', ['entry-a', 'entry-b'])))
      .mockImplementationOnce(() => json({
        id: 'snapshot-1', project_id: 'project-build-two', project_revision: 4,
        target: 'native', snapshot_checksum: 'snapshot-checksum', artifact_id: 'artifact-1',
        retention: 'durable',
      }, 201))
      .mockImplementationOnce(() => json({ id: 'build-a', status: 'succeeded' }, 201))
      .mockImplementationOnce(() => json({ id: 'build-b', status: 'succeeded' }, 201));
    vi.stubGlobal('fetch', fetch);

    const result = await canonicalApi.buildProject('project-build-two');

    expect(result.builds.map((build) => build.id)).toEqual(['build-a', 'build-b']);
    expect(fetch).toHaveBeenCalledTimes(4);
    expect(fetch.mock.calls[1]?.[0]).toBe('/api/v1/studio/projects/project-build-two/snapshots');
    expect(JSON.parse(String(fetch.mock.calls[1]?.[1]?.body))).toMatchObject({
      revision: 4,
      target: 'native',
      entrypoint_ids: ['entry-a', 'entry-b'],
      retention: 'durable',
      expires_at: null,
    });
    expect(fetch.mock.calls[2]?.[0]).toBe('/api/v1/studio/snapshots/snapshot-1/builds');
    expect(fetch.mock.calls[3]?.[0]).toBe('/api/v1/studio/snapshots/snapshot-1/builds');
  });

  it('explains that a project without an entrypoint cannot build', async () => {
    vi.stubGlobal('fetch', vi.fn(() => json(loadedProject('project-build-empty', []))));

    await expect(canonicalApi.buildProject('project-build-empty')).rejects.toMatchObject({
      status: 422,
      message: 'Add a Trigger and connect it to an agent before building.',
    });
  });

  it('pins Run to the verified build selected by the client', async () => {
    const fetch = vi.fn((_input: RequestInfo | URL, _init?: RequestInit) =>
      json({ id: 'run-1', status: 'ready' }, 201));
    vi.stubGlobal('fetch', fetch);

    await canonicalApi.startRun('project-1', 'entry-1', 'live', 'build-1');

    expect(fetch.mock.calls[0]?.[0]).toBe('/api/v1/studio/projects/project-1/runs');
    expect(JSON.parse(String(fetch.mock.calls[0]?.[1]?.body))).toEqual({
      entrypoint_id: 'entry-1',
      build_id: 'build-1',
      mode: 'live',
    });
  });
});

describe('canonical project creation', () => {
  it.each([
    ['agent', undefined],
    ['workflow', undefined],
    ['describe', 'Prepare and review a launch plan'],
    ['blank_team', undefined],
  ] as const)('sends the %s start through the canonical project API', async (start, brief) => {
    const fetch = vi.fn((_input: RequestInfo | URL, _init?: RequestInit) =>
      json(runnableProject(`project-${start}`), 201));
    vi.stubGlobal('fetch', fetch);

    const created = await api.newProject({
      name: `${start} project`,
      start,
      ...(brief === undefined ? {} : { brief }),
    });

    expect(created.id).toBe(`project-${start}`);
    expect(fetch).toHaveBeenCalledTimes(1);
    expect(fetch.mock.calls[0]?.[0]).toBe('/api/v1/studio/projects/new');
    expect(JSON.parse(String(fetch.mock.calls[0]?.[1]?.body))).toMatchObject({
      name: `${start} project`, template: start, source_project_ids: [],
      ...(brief === undefined ? {} : { brief }),
    });
  });

  it('sends unique source project IDs when composing a team', async () => {
    const fetch = vi.fn((_input: RequestInfo | URL, _init?: RequestInit) =>
      json(runnableProject('project-team'), 201));
    vi.stubGlobal('fetch', fetch);

    await api.newProject({
      name: 'Combined team',
      start: 'team_from',
      sources: [
        { project: 'source-a', key: 'main' },
        { project: 'source-a', key: 'other' },
        { project: 'source-b', key: 'main' },
      ],
    });

    expect(JSON.parse(String(fetch.mock.calls[0]?.[1]?.body)).source_project_ids)
      .toEqual(['source-a', 'source-b']);
  });
});

describe('practical template catalog', () => {
  it('maps runnable package metadata to user-facing level, agent count, and setup', async () => {
    const packageResponse = [{
      id: 'template-1', version: '1.0.0', name: 'Research workflow', description: 'Research then write.',
      vertical: 'Knowledge work', category: 'intermediate', tags: ['agents:3'],
      availability: { status: 'available' },
      requirements: {
        capabilities: [],
        bindings: [{ kind: 'credential', key: 'openai_api_key', required: true }],
      },
      content: { project: { agents: { one: {}, two: {}, three: {} } } },
    }];
    vi.stubGlobal('fetch', vi.fn(() => json(packageResponse)));

    await expect(api.templates()).resolves.toEqual([expect.objectContaining({
      id: 'template-1', level: 'intermediate', agents: 3,
      credentials: ['OPENAI_API_KEY'], unavailable: null,
    })]);
  });

  it('clones the exact selected template version and opens the canonical result', async () => {
    const fetch = vi.fn((_input: RequestInfo | URL, _init?: RequestInit) =>
      json(runnableProject('cloned-project', 'My assistant'), 201));
    vi.stubGlobal('fetch', fetch);

    const created = await api.openTemplate('template-1', '1.0.0', 'My assistant');

    expect(created.id).toBe('cloned-project');
    expect(fetch.mock.calls[0]?.[0]).toBe('/api/v1/studio/templates/template-1/clone');
    expect(JSON.parse(String(fetch.mock.calls[0]?.[1]?.body))).toEqual({
      version: '1.0.0', name: 'My assistant',
    });
  });
});

describe('session expiry', () => {
  it('sends the whole console to sign-in when a Studio request is unauthorised', async () => {
    const top = { location: { href: '/console/builder' } };
    vi.stubGlobal('top', top);
    vi.stubGlobal('fetch', vi.fn(() => json({ error: 'Unauthorized' }, 401)));

    await expect(canonicalApi.run('run-1')).rejects.toMatchObject({ status: 401 });
    expect(top.location.href).toBe('/login');
  });

  it('redirects for the legacy and platform namespaces too', async () => {
    const top = { location: { href: '/console/builder' } };
    vi.stubGlobal('top', top);
    vi.stubGlobal('fetch', vi.fn(() => Promise.resolve(new Response('', { status: 401 }))));

    await expect(api.check('project-1')).rejects.toBeInstanceOf(ApiError);
    expect(top.location.href).toBe('/login');

    top.location.href = '/console/builder';
    await expect(canonicalApi.environments()).rejects.toMatchObject({ status: 401 });
    expect(top.location.href).toBe('/login');
  });

  it('leaves its own frame when the parent refuses access', () => {
    const frame = {
      get top(): never { throw new DOMException('Blocked a frame', 'SecurityError'); },
      location: { href: '/studio-next/' },
    };

    redirectToLogin(frame);

    expect(frame.location.href).toBe('/login');
  });

  it('does not redirect for other failures', async () => {
    const top = { location: { href: '/console/builder' } };
    vi.stubGlobal('top', top);
    vi.stubGlobal('fetch', vi.fn(() => json({ error: 'no project with that id in this workspace' }, 404)));

    await expect(canonicalApi.run('run-1')).rejects.toMatchObject({ status: 404 });
    expect(top.location.href).toBe('/console/builder');
  });
});

describe('server refusals', () => {
  const isolation = 'run_isolation_unavailable: isolated execution is not available on this host '
    + '(no OS sandbox found), so the generated target was not started. Install an OS sandbox '
    + '(bubblewrap on Linux), or for local development only set STUDIO_ALLOW_UNSANDBOXED_EXECUTION=true.';

  it('surfaces the isolation refusal verbatim with its code', async () => {
    vi.stubGlobal('fetch', vi.fn(() => json({ error: isolation, code: 'run_isolation_unavailable' }, 503)));

    const refused = await canonicalApi.startRun('project-1', 'entry-1', 'live', 'build-1')
      .catch((error: unknown) => error);

    expect(refused).toBeInstanceOf(ApiError);
    expect(refused).toMatchObject({ status: 503, message: isolation });
    expect((refused as ApiError).details.code).toBe('run_isolation_unavailable');
  });

  it('surfaces an artifact mismatch verbatim', async () => {
    const mismatch = 'run_artifact_mismatch: build evidence lists no `bin/target` output';
    vi.stubGlobal('fetch', vi.fn(() => json({ error: mismatch }, 422)));

    await expect(canonicalApi.startPreview('build-1', null)).rejects.toMatchObject({
      status: 422,
      message: mismatch,
    });
  });

  it('prefers the sentence over the status reason when the platform sends both', async () => {
    vi.stubGlobal('fetch', vi.fn(() => json({ error: 'Service Unavailable', message: isolation }, 503)));

    await expect(canonicalApi.validateDeployment({
      release_id: 'release-1', build_id: 'build-1', entrypoint_id: 'entry-1', environment_id: 'env-1',
      policy: { health_timeout_seconds: 60, max_restarts: 3 },
    })).rejects.toMatchObject({ status: 503, message: isolation });
  });

  it('keeps a plain-text reason and hides a proxy error page', async () => {
    const plain = 'Failed to parse the request body';
    const fallback = 'request failed (502)';
    vi.stubGlobal('fetch', vi.fn()
      .mockImplementationOnce(() => Promise.resolve(new Response(plain, { status: 400 })))
      .mockImplementationOnce(() => Promise.resolve(new Response('<html><body>502 Bad Gateway</body></html>', { status: 502 }))));

    await expect(canonicalApi.run('run-1')).rejects.toMatchObject({ status: 400, message: plain });
    await expect(canonicalApi.run('run-1')).rejects.toMatchObject({ status: 502, message: fallback });
  });
});

describe('paginated lists', () => {
  it('follows next_cursor until the server reports no more pages', async () => {
    const seen: (string | null)[] = [];
    const items = await allPages(async (cursor) => {
      seen.push(cursor);
      return cursor === null
        ? { items: [1, 2], next_cursor: 'page-2', has_more: true }
        : { items: [3], next_cursor: null, has_more: false };
    });

    expect(items).toEqual([1, 2, 3]);
    expect(seen).toEqual([null, 'page-2']);
  });

  it('stops on a cursor that does not advance', async () => {
    const fetchPage = vi.fn(async () => ({ items: ['x'], next_cursor: 'same', has_more: true }));

    expect(await allPages(fetchPage)).toEqual(['x', 'x']);
    expect(fetchPage).toHaveBeenCalledTimes(2);
  });

  it('reads every page of both project lists', async () => {
    const page = (items: unknown[], next: string | null) =>
      json({ items, next_cursor: next, has_more: next !== null });
    const fetch = vi.fn((url: string) => {
      if (url === '/studio-next/api/projects?limit=100') {
        return page([{ id: 'legacy-1', name: 'Legacy', description: '', updated_at: '2026-01-01', workflows: [] }], null);
      }
      if (url === '/api/v1/studio/projects?limit=100') {
        return page([{ id: 'canonical-2', name: 'Two', description: '', current_revision: 1, current_pipeline_revision: 1, updated_at: '2026-03-01' }], 'c2');
      }
      if (url === '/api/v1/studio/projects?limit=100&cursor=c2') {
        return page([{ id: 'canonical-1', name: 'One', description: '', current_revision: 1, current_pipeline_revision: 1, updated_at: '2026-02-01' }], null);
      }
      return json({ error: `unexpected ${url}` }, 500);
    });
    vi.stubGlobal('fetch', fetch);

    const projects = await api.projects();

    expect(projects.map((project) => [project.id, project.composable])).toEqual([
      ['canonical-2', true],
      ['canonical-1', true],
      ['legacy-1', false],
    ]);
  });

  it('reads every page of the workspace environments', async () => {
    const environment = (id: string, order: number) =>
      ({ id, name: id, slug: id, status: 'active', promotion_order: order });
    const fetch = vi.fn((url: string) => {
      if (url === '/api/v1/environments?limit=100') {
        return json({ items: [environment('dev', 0)], next_cursor: 'e2', has_more: true });
      }
      if (url === '/api/v1/environments?limit=100&cursor=e2') {
        return json({ items: [environment('prod', 1)], next_cursor: null, has_more: false });
      }
      return json({ error: `unexpected ${url}` }, 500);
    });
    vi.stubGlobal('fetch', fetch);

    const environments = await canonicalApi.environments();

    expect(environments.map((item) => item.id)).toEqual(['dev', 'prod']);
    expect(fetch).toHaveBeenCalledTimes(2);
  });
});

describe('legacy projects the canonical editor cannot save', () => {
  it('opens them through the legacy alias instead of failing', async () => {
    const legacy = { name: 'Legacy', description: '', version: '3.0', workflows: {} };
    const fetch = vi.fn()
      .mockImplementationOnce(() => json({
        error: 'this legacy project needs repairs before it can be saved canonically',
        code: 'legacy_migration_blocked',
        blockers: ['migration.unmapped_executable_field'],
      }, 422))
      .mockImplementationOnce(() => json(legacy));
    vi.stubGlobal('fetch', fetch);

    expect(await api.getProject('legacy-1')).toEqual(legacy);
    expect(fetch.mock.calls[0]?.[0]).toBe('/api/v1/studio/projects/legacy-1/authoring');
    expect(fetch.mock.calls[1]?.[0]).toBe('/studio-next/api/project?project=legacy-1');
  });

  it('still surfaces other refusals', async () => {
    vi.stubGlobal('fetch', vi.fn(() => json({ error: 'canonical document is invalid', code: 'authoring.unsupported_surface' }, 422)));

    await expect(api.getProject('canonical-1')).rejects.toBeInstanceOf(ApiError);
  });
});
