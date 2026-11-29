/** Talking to a project's agent from an editor terminal: `adk-studio run`. */

/** Arguments for `adk-studio run` on one project of a workspace folder. The
 *  project is named by its folder, which is what the CLI resolves first and
 *  what stays the same when the project is renamed. */
export function talkArgs(root: string, projectFolder: string): string[] {
  return ['--dir', root, 'run', projectFolder];
}

/** The terminal's name: short enough for the tab, clear about what it is. */
export function talkTerminalName(projectName: string): string {
  const name = projectName.trim() === '' ? 'agent' : projectName.trim();
  return `Talk: ${name.length > 32 ? `${name.slice(0, 31)}…` : name}`;
}
