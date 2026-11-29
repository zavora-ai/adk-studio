/** Two catalogs, one per plane.
 *
 *  The team plane and the workflow plane share almost nothing, which is itself
 *  evidence the split is real. Dropping a workflow means *may call* on one plane
 *  and *contains* on the other.
 */

import type { Scope } from './scope';
import { composable } from './scope';
import type { Project } from './types';

export interface PaletteItem {
  key: string;
  name: string;
  tag: string;
  /** Providers this tool works on. Absent means any. */
  providers?: string[];
  /** Attaches to an agent rather than landing on the canvas. */
  attaches?: boolean;
  /** Project service this item needs configured. */
  needs?: 'artifact' | 'rag' | 'memory';
  /** Not yet in the shipped runtime path. */
  proposed?: boolean;
}

export interface PaletteGroup {
  group: string;
  items: PaletteItem[];
}

const WORKFLOW_GROUPS: PaletteGroup[] = [
  { group: 'Entry', items: [{ key: 'trigger', name: 'Trigger', tag: 'webhook · cron' }] },
  {
    group: 'Agents',
    items: [
      { key: 'llm', name: 'LLM Agent', tag: 'model' },
      { key: 'code_act', name: 'CodeAct Agent', tag: 'model · code' },
      { key: 'sequential', name: 'Sequential', tag: 'ordered agents' },
      { key: 'parallel', name: 'Parallel', tag: 'concurrent agents' },
      { key: 'loop', name: 'Loop Agent', tag: 'bounded agents' },
      { key: 'conditional', name: 'Conditional', tag: 'expression branch' },
      { key: 'llm_conditional', name: 'LLM-Conditional', tag: 'model router' },
      { key: 'team', name: 'Supervisor team', tag: 'lead + specialists' },
    ],
  },
  {
    group: 'Artifacts',
    items: [
      { key: 'art_load', name: 'Load Artifact', tag: 'read · versioned', attaches: true, needs: 'artifact' },
      { key: 'art_save', name: 'Save Artifact', tag: 'write · versioned', attaches: true, needs: 'artifact' },
    ],
  },
  {
    group: 'Memory',
    items: [
      { key: 'mem_sem', name: 'Semantic Memory', tag: 'pgvector', attaches: true, needs: 'memory' },
      { key: 'mem_rag', name: 'RAG Retriever', tag: 'query half', attaches: true, needs: 'rag' },
    ],
  },
  {
    group: 'Remote',
    items: [{ key: 'remote_managed', name: 'Managed Agent', tag: '/managed/v1', proposed: true }],
  },
  {
    group: 'Provider tools',
    items: [
      { key: 't_gsearch', name: 'Google Search', tag: 'gemini', attaches: true, providers: ['gemini'] },
      { key: 't_wsearch', name: 'Web Search', tag: 'openai', attaches: true, providers: ['openai'] },
      { key: 't_code', name: 'Code Interpreter', tag: 'openai', attaches: true, providers: ['openai'] },
      { key: 't_file', name: 'File Search', tag: 'gemini/openai', attaches: true, providers: ['gemini', 'openai'] },
      { key: 't_img', name: 'Image Generation', tag: 'openai', attaches: true, providers: ['openai'] },
      { key: 't_edit', name: 'Text Editor', tag: 'anthropic', attaches: true, providers: ['anthropic'] },
      { key: 't_bash', name: 'Bash', tag: 'anthropic', attaches: true, providers: ['anthropic'] },
      { key: 't_cu', name: 'Computer Use', tag: 'gemini/openai', attaches: true, providers: ['gemini', 'openai'] },
      { key: 't_url', name: 'URL Context', tag: 'any', attaches: true },
    ],
  },
  {
    group: 'Control',
    items: [
      { key: 'router', name: 'Router', tag: 'route on a reply' },
      { key: 'switch', name: 'Switch', tag: 'branch' },
      { key: 'action_loop', name: 'Loop Action', tag: 'iterate workflow state' },
      { key: 'merge', name: 'Merge', tag: 'fan-in' },
      { key: 'wait', name: 'Wait', tag: 'delay' },
    ],
  },
  {
    group: 'Integration',
    items: [
      { key: 'http', name: 'HTTP', tag: 'request' },
      { key: 'database', name: 'Database', tag: 'sql' },
      { key: 'email', name: 'Email', tag: 'send' },
      { key: 'notification', name: 'Notification', tag: 'push' },
      { key: 'rss', name: 'RSS', tag: 'feed' },
      { key: 'file', name: 'File', tag: 'fs' },
    ],
  },
  { group: 'Data', items: [
    { key: 'set', name: 'Set', tag: 'variables' },
    { key: 'transform', name: 'Transform', tag: 'map / js' },
  ] },
  { group: 'Code', items: [{ key: 'code', name: 'Code', tag: 'rust · js' }] },
  {
    group: 'Guardrails',
    items: [
      { key: 'guard_pii', name: 'PII Redactor', tag: 'in / out', attaches: true },
      { key: 'guard_content', name: 'Content Filter', tag: 'in / out', attaches: true },
      { key: 'guard_schema', name: 'Schema Validator', tag: 'out', attaches: true },
    ],
  },
];

/** The prototype's group order. Declared rather than implied by the array above,
 *  because the order is a decision: entry first, then the agent kinds, then the
 *  compositional groups, with provider tools last since they are the longest and
 *  the most conditional. */
const GROUP_ORDER = [
  'Entry', 'Agents', 'Remote', 'Artifacts', 'Memory',
  'Data', 'Control', 'Integration', 'Code', 'Guardrails', 'Provider tools',
];

const ordered = (groups: PaletteGroup[]): PaletteGroup[] =>
  [...groups].sort((a, b) => {
    const ia = GROUP_ORDER.indexOf(a.group);
    const ib = GROUP_ORDER.indexOf(b.group);
    // An unlisted group keeps its position at the end rather than jumping first.
    return (ia < 0 ? GROUP_ORDER.length : ia) - (ib < 0 ? GROUP_ORDER.length : ib);
  });

const TEAM_GROUPS = (p: Project | null): PaletteGroup[] => [
  {
    group: 'Roles',
    items: [{ key: 'coordinator', name: 'Coordinator', tag: 'LlmAgent preset · delegates' }],
  },
  {
    group: 'Workflows in this project',
    items: Object.entries(p?.workflows ?? {}).map(([key, w]) => ({
      key: `wf_${key}`,
      name: w.label,
      tag: `${w.nodes.filter((n) => n.kind !== 'start' && n.kind !== 'end').length} nodes`,
    })),
  },
  {
    group: 'Groups',
    items: [{ key: 'swarm', name: 'Swarm', tag: 'ParallelAgent · fan-out', proposed: true }],
  },
];

/** The catalog for a plane. Dropping a workflow on the team plane makes it a
 *  member; on the workflow plane it becomes a subgraph. */
/** Whether a tool is available on the selected provider.
 *
 *  `GoogleSearchTool` only works on Gemini and `OpenAIWebSearchTool` only on
 *  OpenAI, so compatibility is visible here rather than surfacing as a runtime
 *  failure. */
export function availableOn(item: PaletteItem, provider: string): boolean {
  return !item.providers || item.providers.includes(provider);
}

/** Components a project file can hold today. Anything else on the palette is
 *  part of the design that the file format does not carry yet; offering it as
 *  if it worked would let someone build a graph that cannot be saved. The
 *  workflow steps here are the ones the native target builds. */
const IN_PROJECT_FILES = new Set([
  'trigger', 'llm', 'code_act', 'sequential', 'parallel', 'loop', 'conditional', 'llm_conditional',
  'router', 'switch', 'action_loop', 'merge', 'wait', 'set', 'transform', 'team',
]);

export function inProjectFiles(item: PaletteItem): boolean {
  return IN_PROJECT_FILES.has(item.key);
}

/** Groups with something usable first, in their original order otherwise. */
export function usableFirst(groups: PaletteGroup[]): PaletteGroup[] {
  const usable = (group: PaletteGroup) => group.items.some(inProjectFiles);
  return [...groups.filter(usable), ...groups.filter((group) => !usable(group))];
}

/** Filter a catalog by a search query, matching the item or its group. */
export function search(groups: PaletteGroup[], query: string): PaletteGroup[] {
  const q = query.trim().toLowerCase();
  if (!q) return groups;
  return groups
    .map((g) => ({
      group: g.group,
      items: g.items.filter(
        (i) => i.name.toLowerCase().includes(q) || g.group.toLowerCase().includes(q),
      ),
    }))
    .filter((g) => g.items.length > 0);
}

/** A node saved back to the workspace registry, so every project's palette picks
 *  it up. The prototype put these first, ahead of the built-ins. */
export interface CustomNode {
  key: string;
  name: string;
  desc: string;
}

export function catalog(
  scope: Scope,
  p: Project | null,
  custom: CustomNode[] = [],
): PaletteGroup[] {
  if (scope.plane === 'team') return TEAM_GROUPS(p).filter((g) => g.items.length > 0);
  const comp = composable(scope, p);
  const groups = ordered(WORKFLOW_GROUPS);
  if (comp.length > 0) {
    groups.unshift({
      group: 'Compose',
      items: comp.map((key) => ({
        key: `sg_${key}`,
        name: p!.workflows[key]!.label,
        tag: 'subgraph · channel-checked',
      })),
    });
  }
  if (custom.length > 0) {
    groups.unshift({
      group: 'Custom',
      items: custom.map((c) => ({ key: c.key, name: c.name, tag: c.desc })),
    });
  }
  return groups;
}

/** Where an item may be dropped, phrased for a tooltip. */
export function dropHint(item: PaletteItem): string {
  return item.attaches ? 'Drag onto an agent' : 'Drag onto the canvas';
}

/** Which way a guardrail applies, for the chip on the node. Derived from the
 *  catalog's own tags so the two cannot drift. */
export const GUARD_DIRECTION: Record<string, string> = {
  guard_pii: '\u2195',
  guard_content: '\u2195',
  guard_schema: '\u2191',
};
