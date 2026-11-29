import { describe, expect, it } from 'vitest';
import {
  compareFromQuery, compareHeadline, compareMarks, componentLabel, fetchComparison,
  type Comparison, type ComponentChange,
} from './compare';

const change = (partial: Partial<ComponentChange>): ComponentChange => ({
  change: 'changed', component: 'agent', id: 'a', name: 'A', summary: '', ...partial,
});

const comparison = (changes: ComponentChange[]): Comparison => ({
  project: { id: 'p', name: 'Desk', revision: 3, path: 'desk' },
  base: { revision: 'HEAD', commit: 'abc1234', subject: 'Start', exists: true },
  path: 'desk/studio.project.json',
  changes,
  summary: '',
});

describe('marks on the canvas', () => {
  it('marks new and edited nodes, and the agent holding an edited tool server', () => {
    const marks = compareMarks(comparison([
      change({ change: 'added', component: 'agent', id: 'new-agent' }),
      change({ component: 'agent', id: 'edited-agent' }),
      change({ component: 'entrypoint', id: 'chat' }),
      change({ change: 'added', component: 'tool_server', id: 'files', node_id: 'holder' }),
      change({ change: 'removed', component: 'agent', id: 'gone' }),
      change({ component: 'test_suite', id: 'suite', node_id: 'chat' }),
      change({ component: 'agent', id: 'not-drawn' }),
    ]), new Set(['new-agent', 'edited-agent', 'chat', 'holder']));
    expect(marks.added).toEqual(['new-agent']);
    expect(marks.changed.sort()).toEqual(['chat', 'edited-agent', 'holder']);
  });

  it('never marks a new node as edited too', () => {
    const marks = compareMarks(comparison([
      change({ change: 'added', component: 'agent', id: 'a' }),
      change({ change: 'added', component: 'tool_server', id: 't', node_id: 'a' }),
    ]), new Set(['a']));
    expect(marks).toEqual({ added: ['a'], changed: [] });
  });
});

describe('asking the server', () => {
  const respond = (status: number, body: unknown) =>
    (async () => new Response(JSON.stringify(body), { status })) as unknown as typeof fetch;

  it('returns the comparison', async () => {
    const result = await fetchComparison('p', 'HEAD', respond(200, comparison([])));
    expect(result.ok).toBe(true);
  });

  it('passes on the server\'s own reason for refusing', async () => {
    const result = await fetchComparison('p', 'HEAD', respond(404, {
      error: 'this workspace is not in a git repository, so there is no commit to compare with',
      code: 'compare_not_a_repository',
    }));
    expect(result).toEqual({
      ok: false,
      code: 'compare_not_a_repository',
      message: 'This workspace is not in a git repository, so there is no commit to compare with',
    });
  });

  it('explains an older host and an unreachable one', async () => {
    const old = await fetchComparison('p', 'HEAD', (async () => new Response('<html>', { status: 405 })) as unknown as typeof fetch);
    expect(old).toEqual({ ok: false, code: null, message: 'This Studio cannot compare with a commit. Update adk-studio.' });
    const down = await fetchComparison('p', 'HEAD', (async () => { throw new Error('offline'); }) as unknown as typeof fetch);
    expect(down).toEqual({ ok: false, code: null, message: 'Studio did not answer: offline' });
  });

  it('puts the revision in the query safely', async () => {
    let asked = '';
    await fetchComparison('p', 'release/3.0', (async (url: string) => {
      asked = url;
      return new Response('{}', { status: 200 });
    }) as unknown as typeof fetch);
    expect(asked).toBe('/api/v1/studio/projects/p/compare?base=release%2F3.0');
  });
});

describe('words', () => {
  it('reads the revision from the address', () => {
    expect(compareFromQuery('?compare=HEAD')).toBe('HEAD');
    expect(compareFromQuery('?compare=')).toBe('HEAD');
    expect(compareFromQuery('?compare=1')).toBe('HEAD');
    expect(compareFromQuery('?compare=main&embed=vscode')).toBe('main');
    expect(compareFromQuery('?compare=a%20b')).toBeNull();
    expect(compareFromQuery('?embed=vscode')).toBeNull();
  });

  it('labels components and headlines', () => {
    expect(componentLabel('tool_server')).toBe('Tool server');
    expect(componentLabel('test_suite')).toBe('Tests');
    expect(componentLabel('retrieval_pipeline')).toBe('Retrieval pipeline');
    expect(compareHeadline('HEAD')).toBe('Changes since last commit');
    expect(compareHeadline('main')).toBe('Changes since main');
  });
});
