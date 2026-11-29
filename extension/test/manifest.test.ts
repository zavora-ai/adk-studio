import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const root = join(__dirname, '..');
const manifest = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8')) as {
  activationEvents: string[];
  contributes: {
    commands: { command: string; title: string; category: string }[];
    menus: Record<string, { command: string }[]>;
    viewsWelcome: { contents: string }[];
    walkthroughs: { steps: { description: string; media: { markdown: string }; completionEvents: string[] }[] }[];
    customEditors: { viewType: string; priority: string; selector: { filenamePattern: string }[] }[];
  };
};
const commandsSource = readFileSync(join(root, 'src', 'commands.ts'), 'utf8');
const contributed = manifest.contributes.commands.map((entry) => entry.command);

/** Commands of VS Code itself that the manifest links to. */
const BUILT_IN = new Set(['vscode.openFolder', 'workbench.trust.manage']);

describe('package.json', () => {
  it('registers a handler for every contributed command', () => {
    for (const command of contributed) {
      expect(commandsSource, command).toContain(`['${command}',`);
    }
  });

  it('puts every command in the ADK Studio category', () => {
    for (const entry of manifest.contributes.commands) {
      expect(entry.category, entry.command).toBe('ADK Studio');
    }
  });

  it('only references commands that exist, in menus, welcome views and walkthroughs', () => {
    const referenced = new Set<string>();
    for (const items of Object.values(manifest.contributes.menus)) {
      items.forEach((item) => referenced.add(item.command));
    }
    const links = [
      ...manifest.contributes.viewsWelcome.map((entry) => entry.contents),
      ...manifest.contributes.walkthroughs.flatMap((walkthrough) => walkthrough.steps.map((step) => step.description)),
    ].join('\n');
    for (const match of links.matchAll(/\(command:([\w.]+)\)/g)) {
      referenced.add(match[1] ?? '');
    }
    for (const walkthrough of manifest.contributes.walkthroughs) {
      for (const step of walkthrough.steps) {
        for (const event of step.completionEvents) {
          if (event.startsWith('onCommand:')) {
            referenced.add(event.slice('onCommand:'.length));
          }
        }
      }
    }
    for (const command of referenced) {
      expect(contributed.includes(command) || BUILT_IN.has(command), command).toBe(true);
    }
  });

  it('ships the media every walkthrough step points to', () => {
    for (const walkthrough of manifest.contributes.walkthroughs) {
      for (const step of walkthrough.steps) {
        expect(existsSync(join(root, step.media.markdown)), step.media.markdown).toBe(true);
      }
    }
  });

  it('makes the canvas the default editor for studio.project.json only', () => {
    expect(manifest.contributes.customEditors).toEqual([
      expect.objectContaining({
        viewType: 'adkStudio.canvas',
        priority: 'default',
        selector: [{ filenamePattern: '**/studio.project.json' }],
      }),
    ]);
  });

  it('does not activate on startup', () => {
    expect(manifest.activationEvents).not.toContain('onStartupFinished');
    expect(manifest.activationEvents).not.toContain('*');
    expect(manifest.activationEvents).toContain('workspaceContains:**/studio.project.json');
  });

  it('has no characters outside plain text in its user-facing strings', () => {
    const text = JSON.stringify(manifest.contributes);
    expect(text).toMatch(/^[\x20-\x7e]*$/);
  });
});
