/** Names for tool server credentials kept by the editor.
 *
 *  A tool server reads a credential from an environment variable spelled like
 *  the slot the project names, in upper case (`github_token` → `GITHUB_TOKEN`).
 *  The editor stores the value and hands it to the Studio server's environment. */

/** Variables a credential must not replace: they belong to the system, to
 *  Studio, or to the model providers, which have their own command. */
const RESERVED = new Set([
  'PATH', 'HOME', 'USER', 'SHELL', 'TMPDIR', 'TEMP', 'TMP', 'LANG',
  'GOOGLE_API_KEY', 'OPENAI_API_KEY', 'ANTHROPIC_API_KEY',
]);

/** The environment variable a typed name stands for: a slot or a variable name. */
export function credentialVariable(input: string): string {
  return input.trim().replace(/[\s-]+/g, '_').toUpperCase();
}

/** Why a name cannot be used, or undefined when it can. */
export function credentialNameProblem(input: string): string | undefined {
  const name = credentialVariable(input);
  if (name === '') {
    return 'Type the name the tool server expects, for example GITHUB_TOKEN.';
  }
  if (!/^[A-Z_][A-Z0-9_]*$/.test(name)) {
    return 'Use letters, digits and underscores, starting with a letter.';
  }
  if (RESERVED.has(name)) {
    return name.endsWith('_API_KEY')
      ? `${name} is a model provider key. Use "Set Provider Key" for it.`
      : `${name} is used by the system and cannot be a credential.`;
  }
  if (name.startsWith('ADK_STUDIO_') || name.startsWith('STUDIO_')) {
    return `${name} is one of Studio's own settings.`;
  }
  return undefined;
}

/** Names as stored: valid, unique, sorted. Tolerates whatever an older version wrote. */
export function cleanCredentialNames(stored: unknown): string[] {
  if (!Array.isArray(stored)) {
    return [];
  }
  const names = stored
    .filter((name): name is string => typeof name === 'string')
    .map(credentialVariable)
    .filter((name) => credentialNameProblem(name) === undefined);
  return [...new Set(names)].sort();
}
