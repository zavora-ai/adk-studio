import { execFile } from 'node:child_process';
import * as vscode from 'vscode';
import { locateBinary, locateTool, type Host } from './host';
import type { McpRegistration } from './mcp';
import { viewState } from './projectsView';
import type { SessionManager } from './session';

const PROJECT_GLOB = '**/studio.project.json';

function setContext(key: string, value: unknown): void {
  void vscode.commands.executeCommand('setContext', key, value);
}

function firstRoot(): string | undefined {
  return vscode.workspace.workspaceFolders?.find((folder) => folder.uri.scheme === 'file')?.uri.fsPath;
}

function runVersion(command: string): Promise<string | undefined> {
  return new Promise((resolve) => {
    execFile(command, ['--version'], { timeout: 5000, windowsHide: true }, (error, stdout) => {
      const line = stdout.split(/\r?\n/)[0]?.trim() ?? '';
      resolve(error === null && line !== '' ? line : undefined);
    });
  });
}

/** Folders of the workspace that contain at least one project file. */
export async function foldersWithProjects(): Promise<vscode.WorkspaceFolder[]> {
  const result: vscode.WorkspaceFolder[] = [];
  for (const folder of vscode.workspace.workspaceFolders ?? []) {
    if (folder.uri.scheme !== 'file') {
      continue;
    }
    const found = await vscode.workspace.findFiles(
      new vscode.RelativePattern(folder, PROJECT_GLOB),
      '**/{node_modules,target,.git}/**',
      1,
    );
    if (found.length > 0) {
      result.push(folder);
    }
  }
  return result;
}

/**
 * The context keys behind the welcome view and the walkthrough. Each one is
 * the result of a real check, so a walkthrough step completes only when the
 * thing it asks for is true.
 */
export class SetupChecks implements vscode.Disposable {
  private readonly subscriptions: vscode.Disposable[];
  private timer: NodeJS.Timeout | undefined;

  constructor(
    private readonly host: Host,
    private readonly manager: SessionManager,
    private readonly mcp: McpRegistration,
  ) {
    this.subscriptions = [
      manager.onDidChange(() => this.schedule()),
      vscode.workspace.onDidGrantWorkspaceTrust(() => this.schedule()),
      vscode.workspace.onDidChangeWorkspaceFolders(() => this.schedule()),
      vscode.workspace.onDidChangeConfiguration((event) => {
        if (event.affectsConfiguration('adkStudio')) {
          this.schedule();
        }
      }),
      host.context.secrets.onDidChange(() => this.schedule()),
    ];
  }

  dispose(): void {
    if (this.timer !== undefined) {
      clearTimeout(this.timer);
    }
    this.subscriptions.forEach((subscription) => subscription.dispose());
  }

  schedule(): void {
    if (this.timer !== undefined) {
      return;
    }
    this.timer = setTimeout(() => {
      this.timer = undefined;
      void this.refresh();
    }, 100);
  }

  async refresh(): Promise<void> {
    setContext('adkStudio.viewState', viewState(this.manager));
    const binary = locateBinary(this.host, firstRoot());
    setContext('adkStudio.hasBinary', binary.ok);
    setContext('adkStudio.hasRust', locateTool('rustc') !== undefined);
    setContext('adkStudio.mcpRegistered', this.mcp.registered && this.mcp.count() > 0);
    setContext('adkStudio.hasProviderKey', await this.host.keys.hasAny());
    const listed = this.manager.all().some((session) => (session.snapshot.workspace?.projects.length ?? 0) > 0);
    setContext('adkStudio.hasProjects', listed || (await foldersWithProjects()).length > 0);
  }

  /** The "Check Setup" command: runs the checks and says what, if anything, to do next. */
  async report(): Promise<void> {
    await this.refresh();
    const lines: string[] = [];
    const actions: string[] = [];

    const rustc = locateTool('rustc');
    const rustVersion = rustc !== undefined ? await runVersion(rustc) : undefined;
    if (rustc === undefined) {
      lines.push('Rust: not found. Install it from https://rustup.rs, then restart VS Code so PATH is picked up.');
      actions.push('Get Rust');
    } else {
      lines.push(`Rust: ${rustVersion ?? 'found'} (${rustc})`);
    }

    const binary = locateBinary(this.host, firstRoot());
    if (binary.ok) {
      const running = this.manager.all().find((session) => session.state.kind === 'ready');
      const version = running?.state.kind === 'ready' && running.state.info.version !== '' ? ` ${running.state.info.version}` : '';
      lines.push(`ADK Studio:${version} ${binary.path} (from ${binary.source})`);
    } else {
      lines.push(`ADK Studio: ${binary.message}`);
      actions.push('Select Studio Binary');
    }

    lines.push(
      (await this.host.keys.hasAny())
        ? 'Provider key: set'
        : 'Provider key: not set (optional; scripted runs need none)',
    );
    lines.push(
      this.mcp.registered
        ? `Agent tools: registered with this editor (${this.mcp.count()} server(s))`
        : 'Agent tools: this editor has no MCP provider API; use "Copy MCP Configuration"',
    );
    if (!vscode.workspace.isTrusted) {
      lines.push('Workspace: Restricted Mode, so the Studio server is not started');
    }

    for (const line of lines) {
      this.host.log.info(`[setup] ${line}`);
    }
    const ok = rustc !== undefined && binary.ok;
    const show = ok ? vscode.window.showInformationMessage : vscode.window.showWarningMessage;
    const choice = await show(
      ok ? 'ADK Studio is set up.' : 'ADK Studio setup is not complete.',
      { modal: true, detail: lines.join('\n') },
      ...actions,
    );
    if (choice === 'Get Rust') {
      void vscode.env.openExternal(vscode.Uri.parse('https://rustup.rs'));
    } else if (choice === 'Select Studio Binary') {
      void vscode.commands.executeCommand('adkStudio.selectBinary');
    }
  }
}
