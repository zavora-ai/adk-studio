import { cleanCredentialNames } from './core/credentials';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as vscode from 'vscode';
import { findOnPath, cargoBinaryPath, resolveBinary, type BinaryResolution } from './core/binary';

/** Provider keys kept in VS Code SecretStorage and handed to the server as environment variables. */
export const PROVIDERS = [
  { env: 'GOOGLE_API_KEY', label: 'Google Gemini' },
  { env: 'OPENAI_API_KEY', label: 'OpenAI' },
  { env: 'ANTHROPIC_API_KEY', label: 'Anthropic' },
] as const;

export type ProviderEnv = (typeof PROVIDERS)[number]['env'];

/** Other names the same key is read under. Gemini projects read
 *  `GEMINI_API_KEY`, Google's own tools `GOOGLE_API_KEY`: pass both. */
export const PROVIDER_ALIASES: Partial<Record<ProviderEnv, readonly string[]>> = {
  GOOGLE_API_KEY: ['GEMINI_API_KEY'],
};

const secretName = (env: ProviderEnv): string => `adkStudio.providerKey.${env}`;

export class ProviderKeys {
  constructor(private readonly secrets: vscode.SecretStorage) {}

  async get(env: ProviderEnv): Promise<string | undefined> {
    const value = await this.secrets.get(secretName(env));
    return value !== undefined && value !== '' ? value : undefined;
  }

  async set(env: ProviderEnv, value: string): Promise<void> {
    await this.secrets.store(secretName(env), value);
  }

  async remove(env: ProviderEnv): Promise<void> {
    await this.secrets.delete(secretName(env));
  }

  /** Stored keys as environment variables. Never logged, never written to disk. */
  async environment(): Promise<Record<string, string>> {
    const env: Record<string, string> = {};
    for (const provider of PROVIDERS) {
      const value = await this.get(provider.env);
      if (value !== undefined) {
        env[provider.env] = value;
        for (const alias of PROVIDER_ALIASES[provider.env] ?? []) {
          env[alias] = value;
        }
      }
    }
    return env;
  }

  /** True when a key is stored, or one is already in the editor's own environment. */
  async hasAny(): Promise<boolean> {
    for (const provider of PROVIDERS) {
      if ((await this.get(provider.env)) !== undefined || (process.env[provider.env] ?? '') !== '') {
        return true;
      }
    }
    return false;
  }
}

const TOOL_NAMES_KEY = 'adkStudio.toolCredentialNames';
const toolSecretName = (name: string): string => `adkStudio.toolCredential.${name}`;

/** Credentials for tool servers: named by the person, kept in SecretStorage,
 *  handed to the Studio server as environment variables. Secret storage cannot
 *  list what it holds, so the names (never the values) are kept beside it. */
export class ToolCredentials {
  constructor(private readonly context: vscode.ExtensionContext) {}

  names(): string[] {
    return cleanCredentialNames(this.context.globalState.get(TOOL_NAMES_KEY));
  }

  async set(name: string, value: string): Promise<void> {
    await this.context.secrets.store(toolSecretName(name), value);
    await this.context.globalState.update(TOOL_NAMES_KEY, cleanCredentialNames([...this.names(), name]));
  }

  async remove(name: string): Promise<void> {
    await this.context.secrets.delete(toolSecretName(name));
    await this.context.globalState.update(TOOL_NAMES_KEY, this.names().filter((kept) => kept !== name));
  }

  async environment(): Promise<Record<string, string>> {
    const env: Record<string, string> = {};
    for (const name of this.names()) {
      const value = await this.context.secrets.get(toolSecretName(name));
      if (value !== undefined && value !== '') {
        env[name] = value;
      }
    }
    return env;
  }
}

/** What every part of the extension shares. */
export interface Host {
  readonly context: vscode.ExtensionContext;
  readonly log: vscode.LogOutputChannel;
  readonly keys: ProviderKeys;
  readonly toolCredentials: ToolCredentials;
}

export function isFile(path: string): boolean {
  try {
    return fs.statSync(path).isFile();
  } catch {
    return false;
  }
}

/** Resolves the Studio binary for a workspace folder (the setting may differ per folder). */
export function locateBinary(host: Host, workspaceRoot?: string): BinaryResolution {
  const scope = workspaceRoot !== undefined ? vscode.Uri.file(workspaceRoot) : undefined;
  const configured = vscode.workspace.getConfiguration('adkStudio', scope).get<string>('binaryPath') ?? '';
  return resolveBinary({
    configuredPath: configured,
    workspaceRoot,
    extensionPath: host.context.extensionPath,
    platform: process.platform,
    arch: process.arch,
    env: process.env,
    homeDir: os.homedir(),
    isFile,
  });
}

/** Finds a toolchain command such as `rustc` on PATH or in cargo's bin folder. */
export function locateTool(command: string): string | undefined {
  const onPath = findOnPath(command, { platform: process.platform, env: process.env, isFile });
  if (onPath !== undefined) {
    return onPath;
  }
  const cargo = cargoBinaryPath(os.homedir(), process.platform, command);
  return isFile(cargo) ? cargo : undefined;
}

export function startupTimeoutMs(workspaceRoot?: string): number {
  const scope = workspaceRoot !== undefined ? vscode.Uri.file(workspaceRoot) : undefined;
  const seconds = vscode.workspace.getConfiguration('adkStudio', scope).get<number>('startupTimeoutSeconds') ?? 30;
  const safe = Number.isFinite(seconds) ? Math.min(300, Math.max(5, seconds)) : 30;
  return safe * 1000;
}

export function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
