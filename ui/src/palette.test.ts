import { describe, expect, it } from 'vitest';
import { availableOn, catalog, inProjectFiles, search, usableFirst } from './palette';
import { wf } from './scope';

const items = () => catalog(wf('main'), null).flatMap((g) => g.items);

describe('provider gating', () => {
  it('offers a provider tool only where it works', () => {
    // GoogleSearchTool is Gemini-only and OpenAIWebSearchTool is OpenAI-only,
    // so the demo made compatibility visible rather than a runtime surprise.
    const gs = items().find((i) => i.key === 't_gsearch')!;
    const ws = items().find((i) => i.key === 't_wsearch')!;
    const bash = items().find((i) => i.key === 't_bash')!;
    expect(availableOn(gs, 'gemini')).toBe(true);
    expect(availableOn(gs, 'openai')).toBe(false);
    expect(availableOn(ws, 'openai')).toBe(true);
    expect(availableOn(ws, 'gemini')).toBe(false);
    expect(availableOn(bash, 'anthropic')).toBe(true);
  });

  it('a tool with no declared providers works on any', () => {
    const url = items().find((i) => i.key === 't_url')!;
    for (const p of ['gemini', 'openai', 'anthropic']) {
      expect(availableOn(url, p)).toBe(true);
    }
  });

  it('a plain node is never provider-gated', () => {
    const http = items().find((i) => i.key === 'http')!;
    expect(availableOn(http, 'anthropic')).toBe(true);
  });
});

describe('palette search', () => {
  const groups = catalog(wf('main'), null);

  it('matches an item by name', () => {
    const found = search(groups, 'database').flatMap((g) => g.items).map((i) => i.key);
    expect(found).toContain('database');
    expect(found).not.toContain('http');
  });

  it('matches every item in a group by the group name', () => {
    const found = search(groups, 'guardrails').flatMap((g) => g.items).map((i) => i.key);
    expect(found).toContain('guard_pii');
    expect(found).toContain('guard_schema');
  });

  it('is case- and whitespace-insensitive', () => {
    expect(search(groups, '  HTTP ').flatMap((g) => g.items).map((i) => i.key)).toContain('http');
  });

  it('drops groups with no match rather than showing empty headers', () => {
    const result = search(groups, 'database');
    expect(result.every((g) => g.items.length > 0)).toBe(true);
  });

  it('an empty query returns everything unchanged', () => {
    expect(search(groups, '   ')).toBe(groups);
  });

  it('a query matching nothing returns nothing', () => {
    expect(search(groups, 'zzzzz')).toEqual([]);
  });
});

/** The existing Studio Next catalog, retaining the prototype's groups and order
 * while exposing every canonical composition agent through the same UI. */
const PROTOTYPE: { group: string; items: [string, string, string][] }[] = [
  { group: 'Entry', items: [['trigger', 'Trigger', 'webhook · cron']] },
  { group: 'Agents', items: [
    ['llm', 'LLM Agent', 'model'], ['code_act', 'CodeAct Agent', 'model · code'],
    ['sequential', 'Sequential', 'ordered agents'],
    ['parallel', 'Parallel', 'concurrent agents'], ['loop', 'Loop Agent', 'bounded agents'],
    ['conditional', 'Conditional', 'expression branch'],
    ['llm_conditional', 'LLM-Conditional', 'model router'],
    ['team', 'Supervisor team', 'lead + specialists'],
  ] },
  { group: 'Remote', items: [['remote_managed', 'Managed Agent', '/managed/v1']] },
  { group: 'Artifacts', items: [
    ['art_load', 'Load Artifact', 'read · versioned'],
    ['art_save', 'Save Artifact', 'write · versioned'],
  ] },
  { group: 'Memory', items: [
    ['mem_sem', 'Semantic Memory', 'pgvector'], ['mem_rag', 'RAG Retriever', 'query half'],
  ] },
  { group: 'Data', items: [['set', 'Set', 'variables'], ['transform', 'Transform', 'map / js']] },
  { group: 'Control', items: [
    ['router', 'Router', 'route on a reply'],
    ['switch', 'Switch', 'branch'], ['action_loop', 'Loop Action', 'iterate workflow state'],
    ['merge', 'Merge', 'fan-in'], ['wait', 'Wait', 'delay'],
  ] },
  { group: 'Integration', items: [
    ['http', 'HTTP', 'request'], ['database', 'Database', 'sql'], ['email', 'Email', 'send'],
    ['notification', 'Notification', 'push'], ['rss', 'RSS', 'feed'], ['file', 'File', 'fs'],
  ] },
  { group: 'Code', items: [['code', 'Code', 'rust · js']] },
  { group: 'Guardrails', items: [
    ['guard_pii', 'PII Redactor', 'in / out'], ['guard_content', 'Content Filter', 'in / out'],
    ['guard_schema', 'Schema Validator', 'out'],
  ] },
  { group: 'Provider tools', items: [
    ['t_gsearch', 'Google Search', 'gemini'], ['t_wsearch', 'Web Search', 'openai'],
    ['t_code', 'Code Interpreter', 'openai'], ['t_file', 'File Search', 'gemini/openai'],
    ['t_img', 'Image Generation', 'openai'], ['t_edit', 'Text Editor', 'anthropic'],
    ['t_bash', 'Bash', 'anthropic'], ['t_cu', 'Computer Use', 'gemini/openai'],
    ['t_url', 'URL Context', 'any'],
  ] },
];

describe('the workflow palette matches the prototype', () => {
  const mine = catalog(wf('main'), null);

  it('has the same groups in the same order', () => {
    expect(mine.map((g) => g.group)).toEqual(PROTOTYPE.map((g) => g.group));
  });

  it('has every item, with the same key, name and tag', () => {
    for (const [i, group] of PROTOTYPE.entries()) {
      const got = mine[i]!;
      expect(got.items.map((it) => [it.key, it.name, it.tag]), group.group).toEqual(group.items);
    }
  });

  it('carries 40 items in total: the prototype\'s 38, the router and the team', () => {
    expect(mine.reduce((n, g) => n + g.items.length, 0)).toBe(40);
  });
});

describe('the dynamic groups the prototype prepended', () => {
  it('puts saved reusable nodes first, ahead of the built-ins', () => {
    const custom = [{ key: 'cust_a', name: 'Lead scorer', desc: 'saved node' }];
    const groups = catalog(wf('main'), null, custom);
    expect(groups[0]!.group).toBe('Custom');
    expect(groups[0]!.items[0]!.key).toBe('cust_a');
    // and it does not displace anything
    expect(groups.reduce((n, g) => n + g.items.length, 0)).toBe(41);
  });

  it('omits Custom entirely when nothing has been saved', () => {
    expect(catalog(wf('main'), null).some((g) => g.group === 'Custom')).toBe(false);
  });
});

describe('what a project file can hold', () => {
  it('offers triggers, agents and the workflow steps the native target builds, and holds back the rest', () => {
    const items = catalog(wf('main'), null).flatMap((group) => group.items);
    const usable = items.filter(inProjectFiles).map((item) => item.key).sort();
    expect(usable).toEqual([
      'action_loop', 'code_act', 'conditional', 'llm', 'llm_conditional', 'loop', 'merge', 'parallel',
      'router', 'sequential', 'set', 'switch', 'team', 'transform', 'trigger', 'wait',
    ]);
    for (const held of ['http', 'code', 'database', 'email', 'notification', 'rss', 'file']) {
      expect(inProjectFiles(items.find((item) => item.key === held)!), held).toBe(false);
    }
  });

  it('lists groups with something usable first', () => {
    const ordered = usableFirst(catalog(wf('main'), null));
    const firstHeldBack = ordered.findIndex((group) => !group.items.some(inProjectFiles));
    expect(firstHeldBack).toBeGreaterThan(0);
    expect(ordered.slice(firstHeldBack).every((group) => !group.items.some(inProjectFiles))).toBe(true);
    expect(ordered).toHaveLength(catalog(wf('main'), null).length);
  });
});
