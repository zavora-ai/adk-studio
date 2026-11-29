/** How a coding agent starts Studio's MCP server for one workspace folder. */
export interface McpCommand {
  command: string;
  args: string[];
}

export const MCP_SERVER_NAME = 'adk-studio';

export function mcpCommand(binaryPath: string, workspaceDir: string): McpCommand {
  return { command: binaryPath, args: ['--dir', workspaceDir, 'mcp'] };
}

/**
 * `vscode`: the `.vscode/mcp.json` shape (`servers`, explicit `type`).
 * `mcpServers`: the shape Cursor, Windsurf, Kiro, Claude Code and Claude Desktop read.
 */
export type McpConfigFlavor = 'vscode' | 'mcpServers';

export interface McpFolder {
  /** Folder name, used to tell servers apart when there are several. */
  name: string;
  dir: string;
}

function serverKey(folder: McpFolder, total: number, used: Set<string>): string {
  if (total === 1) {
    return MCP_SERVER_NAME;
  }
  const slug = folder.name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
  const base = slug === '' ? MCP_SERVER_NAME : `${MCP_SERVER_NAME}-${slug}`;
  let key = base;
  for (let n = 2; used.has(key); n++) {
    key = `${base}-${n}`;
  }
  return key;
}

/** A ready-to-paste JSON document with one server entry per folder. */
export function mcpConfigSnippet(flavor: McpConfigFlavor, binaryPath: string, folders: McpFolder[]): string {
  const servers: Record<string, unknown> = {};
  const used = new Set<string>();
  for (const folder of folders) {
    const key = serverKey(folder, folders.length, used);
    used.add(key);
    const { command, args } = mcpCommand(binaryPath, folder.dir);
    servers[key] = flavor === 'vscode' ? { type: 'stdio', command, args } : { command, args };
  }
  const document = flavor === 'vscode' ? { servers } : { mcpServers: servers };
  return `${JSON.stringify(document, null, 2)}\n`;
}
