/** The agent library as the editor shows it: a quick pick grouped by
 *  category. Pure, so it is tested without an editor. */

export type LibraryTool = 'web_search' | 'draw' | 'charts';

export interface LibraryTemplate {
  id: string;
  name: string;
  category: string;
  category_name: string;
  summary: string;
  level: string;
  shape: 'agent' | 'workflow' | 'team';
  tools: LibraryTool[];
  agents: { name: string }[];
  starters: string[];
}

export interface LibraryListing {
  categories: { key: string; name: string; count: number }[];
  templates: LibraryTemplate[];
}

/** One row of the pick: a category heading, or a template. */
export type LibraryPick =
  | { kind: 'separator'; label: string }
  | { kind: 'template'; label: string; description: string; detail: string; template: LibraryTemplate };

const TOOL_WORDS: Record<LibraryTool, string> = { web_search: 'searches the web', draw: 'draws cards', charts: 'draws charts' };

/** "Team of 4 · searches the web". */
export function templateDescription(template: LibraryTemplate): string {
  const count = template.agents.length;
  const shape = template.shape === 'agent'
    ? 'One agent'
    : `${template.shape === 'team' ? 'Team' : 'Workflow'} of ${count}`;
  return [shape, ...template.tools.map((tool) => TOOL_WORDS[tool])].join(' · ');
}

/** Rows for the quick pick: each category under its own heading, in the
 *  library's order. */
export function libraryPicks(listing: LibraryListing): LibraryPick[] {
  const rows: LibraryPick[] = [];
  for (const category of listing.categories) {
    const templates = listing.templates.filter((template) => template.category === category.key);
    if (templates.length === 0) continue;
    rows.push({ kind: 'separator', label: category.name });
    for (const template of templates) {
      rows.push({
        kind: 'template',
        label: template.name,
        description: templateDescription(template),
        detail: template.summary,
        template,
      });
    }
  }
  return rows;
}

/** Read `GET library`: `undefined` when the answer is not a listing. */
export function readLibrary(value: unknown): LibraryListing | undefined {
  if (value === null || typeof value !== 'object') return undefined;
  const listing = value as Partial<LibraryListing>;
  if (!Array.isArray(listing.categories) || !Array.isArray(listing.templates)) return undefined;
  return listing as LibraryListing;
}
