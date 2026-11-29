/** The agent library as the browser shows it: finding templates, and saying
 *  in plain words what a template is and how its agents work together. Pure,
 *  so it is tested without a DOM. */

import type { LibraryFlow, LibraryTemplate, LibraryTool } from './api';

/** Templates in a category (or all), whose words contain every word of
 *  `query`, best first: a match in the name, then in the tags or category,
 *  then in the summary, then only in an agent's description. */
export function findTemplates(templates: readonly LibraryTemplate[], query: string, category: string | null): LibraryTemplate[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const inCategory = templates.filter((template) => !category || template.category === category);
  if (words.length === 0) return [...inCategory];
  const scored = inCategory.flatMap((template, index) => {
    const fields = [
      `${template.name} ${template.id}`,
      `${template.tags.join(' ')} ${template.category_name}`,
      template.summary,
      template.agents.map((agent) => `${agent.name} ${agent.description}`).join(' '),
    ].map((field) => field.toLowerCase());
    if (!words.every((word) => fields.some((field) => field.includes(word)))) return [];
    // Each word scores by the best field it is found in.
    const score = words.reduce((total, word) => total + Math.max(...fields.map((field, at) => (field.includes(word) ? 4 - at : 0))), 0);
    return [{ template, score, index }];
  });
  scored.sort((a, b) => b.score - a.score || a.index - b.index);
  return scored.map((entry) => entry.template);
}

export const TOOL_WORDS: Record<LibraryTool, string> = {
  web_search: 'Searches the web',
  draw: 'Draws cards',
  charts: 'Draws charts',
};

/** "Team · 4 agents", "Workflow · 3 agents", "One agent". */
export function shapeLine(template: LibraryTemplate): string {
  const count = template.agents.length;
  if (template.shape === 'agent') return 'One agent';
  return `${template.shape === 'team' ? 'Team' : 'Workflow'} · ${count} agent${count === 1 ? '' : 's'}`;
}

/** The friendly name of an agent or flow key. */
function nameOf(template: LibraryTemplate, key: string): string {
  return template.agents.find((agent) => agent.key === key)?.name
    ?? template.flows?.find((flow) => flow.key === key)?.name
    ?? key;
}

/** How one flow runs, in a sentence. */
export function flowSentence(template: LibraryTemplate, flow: LibraryFlow): string {
  const names = (keys: string[] | undefined) => (keys ?? []).map((key) => nameOf(template, key));
  const list = (items: string[]) => (items.length <= 1
    ? items.join('')
    : `${items.slice(0, -1).join(', ')} and ${items.at(-1)}`);
  switch (flow.kind) {
    case 'sequential':
      return `${list(names(flow.steps))} work in turn, each reading what came before.`;
    case 'parallel':
      return `${list(names(flow.steps))} work at the same time on the same request.`;
    case 'loop':
      return `${list(names(flow.steps))} take turns, up to ${flow.max_iterations ?? 1} round${flow.max_iterations === 1 ? '' : 's'}.`;
    case 'route': {
      const routes = (flow.routes ?? []).map((route) => nameOf(template, route.to));
      const fallback = flow.default ? ` Anything else goes to ${nameOf(template, flow.default)}.` : '';
      return `Each message goes to one of ${list(routes)}.${fallback}`;
    }
  }
}

/** The flows from the entry inwards, so the outermost reads first. */
export function flowsInOrder(template: LibraryTemplate): LibraryFlow[] {
  const flows = template.flows ?? [];
  const ordered: LibraryFlow[] = [];
  const visit = (key: string) => {
    const flow = flows.find((candidate) => candidate.key === key);
    if (!flow || ordered.includes(flow)) return;
    ordered.push(flow);
    for (const child of [...(flow.steps ?? []), ...(flow.routes ?? []).map((route) => route.to), ...(flow.default ? [flow.default] : [])]) {
      visit(child);
    }
  };
  visit(template.entry);
  return ordered;
}

/** A model id as a short label: "claude-sonnet-5-5" → "Sonnet". */
export function modelLabel(model: string | undefined): string {
  const id = model ?? 'claude-opus-5-5';
  const match = /^claude-(opus|sonnet|haiku)/.exec(id);
  return match ? match[1]!.charAt(0).toUpperCase() + match[1]!.slice(1) : id;
}
