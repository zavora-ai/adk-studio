import * as vscode from 'vscode';
import { mcpCommand } from './core/mcpConfig';
import { locateBinary, type Host } from './host';

export const MCP_PROVIDER_ID = 'adkStudio.mcp';

/**
 * The MCP provider API arrived after the oldest VS Code this extension
 * supports, and editors built on older forks do not have it, so it is typed
 * here and looked up at runtime instead of through `@types/vscode`.
 */
interface McpStdioServerDefinitionLike {
  cwd?: vscode.Uri;
}
type McpStdioCtor = new (
  label: string,
  command: string,
  args?: string[],
  env?: Record<string, string | number | null>,
  version?: string,
) => McpStdioServerDefinitionLike;
interface McpProviderLike {
  onDidChangeMcpServerDefinitions?: vscode.Event<void>;
  provideMcpServerDefinitions(): McpStdioServerDefinitionLike[];
}
type RegisterMcp = (id: string, provider: McpProviderLike) => vscode.Disposable;

function mcpApi(): { register: RegisterMcp; Definition: McpStdioCtor } | undefined {
  const api = vscode as unknown as { lm?: { registerMcpServerDefinitionProvider?: unknown }; McpStdioServerDefinition?: unknown };
  const lm = api.lm;
  if (
    lm === undefined ||
    typeof lm.registerMcpServerDefinitionProvider !== 'function' ||
    typeof api.McpStdioServerDefinition !== 'function'
  ) {
    return undefined;
  }
  return {
    register: (lm.registerMcpServerDefinitionProvider as RegisterMcp).bind(lm),
    Definition: api.McpStdioServerDefinition as McpStdioCtor,
  };
}

export interface McpRegistration extends vscode.Disposable {
  /** True when this editor has the MCP provider API and the provider is registered. */
  readonly registered: boolean;
  /** Number of servers currently offered to the editor. */
  count(): number;
}

/**
 * Offers `adk-studio --dir <folder> mcp` to the editor's agent for every
 * workspace folder. Nothing is offered in Restricted Mode or without a binary.
 */
export function registerMcpProvider(host: Host): McpRegistration {
  const folders = (): vscode.WorkspaceFolder[] =>
    (vscode.workspace.workspaceFolders ?? []).filter((folder) => folder.uri.scheme === 'file');

  const servers = (): { label: string; command: string; args: string[]; folder: vscode.WorkspaceFolder }[] => {
    if (!vscode.workspace.isTrusted) {
      return [];
    }
    const all = folders();
    const result = [];
    for (const folder of all) {
      const binary = locateBinary(host, folder.uri.fsPath);
      if (!binary.ok) {
        continue;
      }
      result.push({
        label: all.length === 1 ? 'ADK Studio' : `ADK Studio (${folder.name})`,
        ...mcpCommand(binary.path, folder.uri.fsPath),
        folder,
      });
    }
    return result;
  };

  const api = mcpApi();
  if (api === undefined) {
    host.log.info(
      'This editor has no MCP server provider API. Use "ADK Studio: Copy MCP Configuration" to connect a coding agent.',
    );
    return { registered: false, count: () => servers().length, dispose: () => undefined };
  }

  const changed = new vscode.EventEmitter<void>();
  const disposables: vscode.Disposable[] = [
    changed,
    vscode.workspace.onDidChangeWorkspaceFolders(() => changed.fire()),
    vscode.workspace.onDidGrantWorkspaceTrust(() => changed.fire()),
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (event.affectsConfiguration('adkStudio.binaryPath')) {
        changed.fire();
      }
    }),
  ];
  try {
    disposables.push(
      api.register(MCP_PROVIDER_ID, {
        onDidChangeMcpServerDefinitions: changed.event,
        provideMcpServerDefinitions: () =>
          servers().map((server) => {
            const definition = new api.Definition(server.label, server.command, server.args, {});
            definition.cwd = server.folder.uri;
            return definition;
          }),
      }),
    );
  } catch (error) {
    host.log.warn(`Could not register the MCP server provider: ${error instanceof Error ? error.message : String(error)}`);
    disposables.forEach((disposable) => disposable.dispose());
    return { registered: false, count: () => servers().length, dispose: () => undefined };
  }
  host.log.info('Registered ADK Studio as an MCP server provider.');
  return {
    registered: true,
    count: () => servers().length,
    dispose: () => disposables.forEach((disposable) => disposable.dispose()),
  };
}
