/**
 * Locating the `adk-studio` binary. No `vscode` import: everything the host
 * knows is passed in, so the rules can be tested for every platform.
 */
import * as nodePath from 'node:path';

export const BINARY_NAME = 'adk-studio';

export type BinarySource = 'setting' | 'bundled' | 'path' | 'cargo';

export interface BinaryLookup {
  /** Value of the `adkStudio.binaryPath` setting; empty or undefined when unset. */
  configuredPath?: string;
  /** Folder that relative configured paths and `${workspaceFolder}` resolve against. */
  workspaceRoot?: string;
  /** Root of the installed extension, for a bundled binary. */
  extensionPath: string;
  platform: NodeJS.Platform;
  arch: string;
  env: Record<string, string | undefined>;
  homeDir: string;
  /** True when the path exists and is a regular file. */
  isFile(path: string): boolean;
}

export type BinaryResolution =
  | { ok: true; path: string; source: BinarySource }
  | { ok: false; reason: 'configured-missing' | 'not-found'; message: string; tried: string[] };

function pathApi(platform: NodeJS.Platform): nodePath.PlatformPath {
  return platform === 'win32' ? nodePath.win32 : nodePath.posix;
}

/** Reads an environment variable; Windows names are case-insensitive (`Path`, `PATH`). */
export function envValue(
  env: Record<string, string | undefined>,
  name: string,
  platform: NodeJS.Platform,
): string | undefined {
  if (platform !== 'win32') {
    return env[name];
  }
  const wanted = name.toLowerCase();
  for (const [key, value] of Object.entries(env)) {
    if (key.toLowerCase() === wanted && value !== undefined) {
      return value;
    }
  }
  return undefined;
}

/**
 * Extensions tried for a bare command name on Windows. Only real executables:
 * the server is spawned without a shell, and Node refuses to run `.bat`/`.cmd`
 * that way.
 */
export function windowsExecutableExtensions(pathext: string | undefined): string[] {
  const spawnable = new Set(['.exe', '.com']);
  const fromEnv = (pathext ?? '')
    .split(';')
    .map((ext) => ext.trim().toLowerCase())
    .filter((ext) => spawnable.has(ext));
  const unique = [...new Set(fromEnv)];
  return unique.length > 0 ? unique : ['.exe'];
}

/** File names a command may have on this platform. */
export function executableNames(
  command: string,
  platform: NodeJS.Platform,
  env: Record<string, string | undefined>,
): string[] {
  if (platform !== 'win32') {
    return [command];
  }
  if (/\.(exe|com)$/i.test(command)) {
    return [command];
  }
  return windowsExecutableExtensions(envValue(env, 'PATHEXT', platform)).map((ext) => command + ext);
}

/** Searches `PATH` the way a shell would, without starting one. */
export function findOnPath(
  command: string,
  lookup: Pick<BinaryLookup, 'platform' | 'env' | 'isFile'>,
): string | undefined {
  const { platform, env, isFile } = lookup;
  const api = pathApi(platform);
  const raw = envValue(env, 'PATH', platform) ?? '';
  const names = executableNames(command, platform, env);
  for (const entry of raw.split(platform === 'win32' ? ';' : ':')) {
    const dir = entry.trim().replace(/^"(.*)"$/, '$1');
    if (dir === '' || !api.isAbsolute(dir)) {
      continue;
    }
    for (const name of names) {
      const candidate = api.join(dir, name);
      if (isFile(candidate)) {
        return candidate;
      }
    }
  }
  return undefined;
}

/** Expands `~` and `${workspaceFolder}` and resolves a relative path against the workspace. */
export function expandConfiguredPath(
  value: string,
  lookup: Pick<BinaryLookup, 'platform' | 'homeDir' | 'workspaceRoot'>,
): string {
  const api = pathApi(lookup.platform);
  let expanded = value.trim();
  if (lookup.workspaceRoot !== undefined) {
    expanded = expanded.split('${workspaceFolder}').join(lookup.workspaceRoot);
  }
  if (expanded === '~') {
    expanded = lookup.homeDir;
  } else if (expanded.startsWith('~/') || (lookup.platform === 'win32' && expanded.startsWith('~\\'))) {
    expanded = api.join(lookup.homeDir, expanded.slice(2));
  }
  if (!api.isAbsolute(expanded) && lookup.workspaceRoot !== undefined) {
    expanded = api.resolve(lookup.workspaceRoot, expanded);
  }
  return api.normalize(expanded);
}

export function bundledBinaryPath(
  extensionPath: string,
  platform: NodeJS.Platform,
  arch: string,
): string {
  const api = pathApi(platform);
  const file = platform === 'win32' ? `${BINARY_NAME}.exe` : BINARY_NAME;
  return api.join(extensionPath, 'bin', `${platform}-${arch}`, file);
}

export function cargoBinaryPath(homeDir: string, platform: NodeJS.Platform, command = BINARY_NAME): string {
  const api = pathApi(platform);
  return api.join(homeDir, '.cargo', 'bin', platform === 'win32' ? `${command}.exe` : command);
}

/**
 * Resolution order: the setting, a binary bundled with the extension, `PATH`,
 * then cargo's install folder (a VS Code started from the desktop often has a
 * `PATH` without `~/.cargo/bin`).
 *
 * A configured path that does not exist is an error rather than a fall
 * through: the user asked for that binary, so silently running another one
 * would hide the mistake.
 */
export function resolveBinary(lookup: BinaryLookup): BinaryResolution {
  const configured = lookup.configuredPath?.trim() ?? '';
  if (configured !== '') {
    const candidate = expandConfiguredPath(configured, lookup);
    if (lookup.isFile(candidate)) {
      return { ok: true, path: candidate, source: 'setting' };
    }
    return {
      ok: false,
      reason: 'configured-missing',
      tried: [candidate],
      message:
        `The setting adkStudio.binaryPath points to "${candidate}", which is not a file. ` +
        'Correct the setting, or clear it to use adk-studio from PATH.',
    };
  }

  const tried: string[] = [];

  const bundled = bundledBinaryPath(lookup.extensionPath, lookup.platform, lookup.arch);
  tried.push(bundled);
  if (lookup.isFile(bundled)) {
    return { ok: true, path: bundled, source: 'bundled' };
  }

  const onPath = findOnPath(BINARY_NAME, lookup);
  tried.push('PATH');
  if (onPath !== undefined) {
    return { ok: true, path: onPath, source: 'path' };
  }

  const cargo = cargoBinaryPath(lookup.homeDir, lookup.platform);
  tried.push(cargo);
  if (lookup.isFile(cargo)) {
    return { ok: true, path: cargo, source: 'cargo' };
  }

  return {
    ok: false,
    reason: 'not-found',
    tried,
    message:
      'The adk-studio binary was not found. Install it with "cargo install adk-studio", ' +
      'or set adkStudio.binaryPath to the binary you want to use.',
  };
}
