import { describe, expect, it } from 'vitest';
import { libraryPicks, readLibrary, templateDescription, type LibraryTemplate } from '../src/core/library';
import { newProjectBody } from '../src/core/starts';

const template = (id: string, category: string, extra: Partial<LibraryTemplate> = {}): LibraryTemplate => ({
  id, name: id, category, category_name: category, summary: `${id} summary`, level: 'simple', shape: 'agent',
  tools: [], agents: [{ name: 'A' }], starters: [], ...extra,
});

describe('the agent library in the editor', () => {
  it('groups templates under their category, in the library order, and skips empty categories', () => {
    const listing = {
      categories: [
        { key: 'marketing', name: 'Marketing', count: 1 },
        { key: 'sales', name: 'Sales', count: 0 },
        { key: 'support', name: 'Customer support', count: 2 },
      ],
      templates: [template('support-a', 'support'), template('marketing-a', 'marketing'), template('support-b', 'support')],
    };
    expect(libraryPicks(listing).map((row) => (row.kind === 'separator' ? `# ${row.label}` : row.label)))
      .toEqual(['# Marketing', 'marketing-a', '# Customer support', 'support-a', 'support-b']);
  });

  it('describes a template by its shape and tools', () => {
    expect(templateDescription(template('x', 'y'))).toBe('One agent');
    expect(templateDescription(template('x', 'y', {
      shape: 'team', agents: [{ name: 'A' }, { name: 'B' }, { name: 'C' }], tools: ['web_search', 'draw'],
    }))).toBe('Team of 3 · searches the web · draws cards');
  });

  it('reads only a real listing', () => {
    expect(readLibrary({ categories: [], templates: [] })).toEqual({ categories: [], templates: [] });
    expect(readLibrary({ templates: [] })).toBeUndefined();
    expect(readLibrary(null)).toBeUndefined();
  });

  it('asks the server for a project from a library template', () => {
    expect(newProjectBody({ name: ' Desk ', template: 'library', library: 'support-helpdesk-team' }))
      .toEqual({ name: 'Desk', template: 'library', library: 'support-helpdesk-team' });
    expect(newProjectBody({ name: 'A', template: 'agent' })).toEqual({ name: 'A', template: 'agent' });
  });
});
