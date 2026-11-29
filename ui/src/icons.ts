/** The node vocabulary.
 *
 *  The colours are taken from `adk-studio/ui/src/components/ActionNodes/
 *  ActionNodeBase.tsx` rather than reinvented: they are what users already
 *  associate with each node type. The glyphs were emoji there; they are now
 *  icons from `Icon.tsx`, which follow the theme and render the same on every
 *  platform.
 */

import { isIconName, type IconName } from './Icon';

export const ACTION_COLOR: Record<string, string> = {
  trigger: '#6366F1', http: '#3B82F6', set: '#8B5CF6', transform: '#EC4899',
  switch: '#F59E0B', loop: '#10B981', merge: '#06B6D4', wait: '#6B7280',
  code: '#EF4444', database: '#14B8A6', email: '#EA580C', notification: '#22D3EE',
  rss: '#F97316', file: '#A855F7',
};

/** Agent-family kinds take a theme token, so they follow light and dark. */
const AGENT_TOKEN: Record<string, string> = {
  llm: '--node-agent', code_act: '--node-agent', sequential: '--node-sequential', loop: '--node-loop',
  parallel: '--node-parallel', conditional: '--node-router', llm_conditional: '--node-router', router: '--node-router', subgraph: '--node-subgraph',
  remote: '--node-agent', member: '--node-sequential', coordinator: '--node-router',
  swarm: '--node-parallel', team: '--node-sequential',
};

const AGENT_ICON: Record<string, IconName> = {
  llm: 'agent', code_act: 'code_agent', sequential: 'sequential', parallel: 'parallel', loop: 'loop',
  conditional: 'conditional', llm_conditional: 'router', router: 'router',
  subgraph: 'subgraph', remote: 'remote', member: 'workflow', coordinator: 'router',
  swarm: 'swarm', team: 'swarm', agent: 'agent', approval: 'approval',
};

/** Attachment families keep one colour each, so a tool never reads as a node. */
const GUARDRAIL = '#38A169';
const MEMORY = '#0F8A8A';
const TOOL = '#3182CE';
const ARTIFACT = '#805AD5';

export function colorFor(key: string): string {
  if (ACTION_COLOR[key]) return ACTION_COLOR[key]!;
  if (AGENT_TOKEN[key]) return `var(${AGENT_TOKEN[key]})`;
  if (key.startsWith('guard_')) return GUARDRAIL;
  if (key.startsWith('mem_')) return MEMORY;
  if (key.startsWith('art_')) return ARTIFACT;
  if (key.startsWith('t_')) return TOOL;
  if (key.startsWith('sg_')) return 'var(--node-subgraph)';
  if (key.startsWith('wf_')) return 'var(--node-sequential)';
  return 'var(--node-agent)';
}

/** The icon drawn in a node's swatch and on its palette tile. */
export function iconFor(key: string): IconName {
  // Every action kind has an icon of its own name.
  if (ACTION_COLOR[key] && isIconName(key)) return key;
  if (AGENT_ICON[key]) return AGENT_ICON[key]!;
  if (key.startsWith('guard_')) return 'guardrail';
  if (key.startsWith('mem_')) return key === 'mem_rag' ? 'rag' : 'memory';
  if (key.startsWith('art_')) return 'artifact';
  if (key.startsWith('sg_')) return 'subgraph';
  if (key.startsWith('wf_')) return 'workflow';
  if (key.startsWith('ui_')) return 'drawn_ui';
  if (key.startsWith('t_')) return 'tool';
  return 'agent';
}
