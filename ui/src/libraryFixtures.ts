/** Two library templates for tests: a routed team and nested flows. */
import type { LibraryTemplate } from './api';

export const agent = (key: string, name: string, description = `${name} role`) => ({ key, name, description, instruction: '' });

export const desk: LibraryTemplate = {
  id: 'support-helpdesk-team', name: 'Helpdesk team', category: 'support', category_name: 'Customer support',
  summary: 'Routes each customer message to a specialist.', description: 'A router and specialists.',
  level: 'advanced', tags: ['helpdesk', 'routing'], shape: 'team', tools: [],
  agents: [agent('billing', 'Billing specialist'), agent('technical', 'Technical specialist'), agent('general', 'General support')],
  flows: [{ key: 'desk', name: 'Helpdesk router', kind: 'route', routes: [{ label: 'billing', to: 'billing' }, { label: 'technical', to: 'technical' }], default: 'general' }],
  entry: 'desk', starters: ['I was charged twice.'], tests: [{ name: 't', say: 's', reply: 'r', expect: ['r'] }],
};

export const book: LibraryTemplate = {
  id: 'writing-book-creator', name: 'Book creator', category: 'writing', category_name: 'Writing and publishing',
  summary: 'Takes a book idea to an outline and a chapter.', description: 'Editors and a writer.',
  level: 'advanced', tags: ['books'], shape: 'workflow', tools: ['web_search'],
  agents: [agent('developer', 'Development editor'), agent('outliner', 'Outliner'), agent('writer', 'Chapter writer'), agent('editor', 'Line editor')],
  flows: [
    { key: 'drafting', name: 'Write and edit', kind: 'loop', steps: ['writer', 'editor'], max_iterations: 3 },
    { key: 'book', name: 'Brief to chapter', kind: 'sequential', steps: ['developer', 'outliner', 'drafting'] },
  ],
  entry: 'book', starters: ['A cosy mystery.'], tests: [{ name: 't', say: 's', reply: 'r', expect: ['r'] }],
};
