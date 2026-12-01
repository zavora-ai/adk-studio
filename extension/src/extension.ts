import { FindingQuickFixes } from './quickFixes';
import * as nodePath from 'node:path';
import * as vscode from 'vscode';
import { DEFAULT_LAYOUT_FILE, DEFAULT_PROJECT_FILE } from './core/api';
import { CanvasEditorProvider } from './canvas';
import { registerCommands } from './commands';
import { StudioDiagnostics } from './diagnostics';
import { ProviderKeys, ToolCredentials, type Host } from './host';
import { registerMcpProvider } from './mcp';
import { ProjectsTree, PROJECTS_VIEW_ID } from './projectsView';
import { SessionManager } from './session';
import { foldersWithProjects, SetupChecks } from './setup';
import { StudioStatusBar } from './statusBar';
import { StudioTests } from './tests';
import { registerParticipant } from './participant';
import { RoomViewProvider } from './room';

export async function activate(context: vscode.ExtensionContext): Promise<void> {
  const log = vscode.window.createOutputChannel('ADK Studio', { log: true });
  const host: Host = { context, log, keys: new ProviderKeys(context.secrets), toolCredentials: new ToolCredentials(context) };
  const manager = new SessionManager(host);
  const mcp = registerMcpProvider(host);
  const setup = new SetupChecks(host, manager, mcp);
  const tree = new ProjectsTree(manager);
  const view = vscode.window.createTreeView(PROJECTS_VIEW_ID, { treeDataProvider: tree, showCollapseAll: true });
  const diagnostics = new StudioDiagnostics(manager);
  const room = new RoomViewProvider(host, manager);

  /** Starts the servers of the folders that already hold a project, so diagnostics appear. */
  const startWhereProjectsExist = async (): Promise<void> => {
    if (!vscode.workspace.isTrusted) {
      return;
    }
    for (const folder of await foldersWithProjects()) {
      const session = manager.forUri(folder.uri);
      if (session !== undefined && session.state.kind === 'idle') {
        session.start().catch(() => undefined);
      }
    }
  };

  /** A project file was created, saved or deleted in the editor: re-read rather than wait for the watcher. */
  const touched = (uri: vscode.Uri): void => {
    if (uri.scheme !== 'file') {
      return;
    }
    const name = nodePath.basename(uri.fsPath);
    if (name !== DEFAULT_PROJECT_FILE && name !== DEFAULT_LAYOUT_FILE) {
      return;
    }
    const session = manager.forUri(uri);
    if (session === undefined) {
      return;
    }
    if (session.state.kind === 'ready') {
      session.scheduleRefresh(400);
    } else if (session.state.kind === 'idle' && vscode.workspace.isTrusted) {
      session.start().catch(() => undefined);
    }
    setup.schedule();
  };

  const watcher = vscode.workspace.createFileSystemWatcher(`**/${DEFAULT_PROJECT_FILE}`, false, true, false);

  context.subscriptions.push(
    log,
    manager,
    mcp,
    setup,
    tree,
    view,
    diagnostics,
    new StudioStatusBar(manager),
    new StudioTests(manager),
    registerParticipant(host, manager),
    new CanvasEditorProvider(host, manager, () =>
      room.reveal(() => vscode.commands.executeCommand('workbench.action.focusActiveEditorGroup')),
    ).register(),
    // The ADK Studio icon in the activity bar opens the agents beside it.
    view.onDidChangeVisibility((event) => {
      if (event.visible) {
        void room.reveal(() => vscode.commands.executeCommand(`${PROJECTS_VIEW_ID}.focus`));
      }
    }),
    room,
    room.register(),
    new FindingQuickFixes().register(),
    ...registerCommands(host, manager, setup, room),
    watcher,
    watcher.onDidCreate(touched),
    watcher.onDidDelete(touched),
    vscode.workspace.onDidSaveTextDocument((document) => touched(document.uri)),
    vscode.workspace.onDidGrantWorkspaceTrust(() => void startWhereProjectsExist()),
    vscode.workspace.onDidChangeWorkspaceFolders(() => void startWhereProjectsExist()),
  );

  log.info(`ADK Studio extension ${String(context.extension.packageJSON.version)} activated.`);
  if (!vscode.workspace.isTrusted) {
    log.info('The workspace is in Restricted Mode: the Studio server is not started until it is trusted.');
  }
  await setup.refresh();
  void startWhereProjectsExist();
  // A folder with a Studio project opens with its agents beside the editor.
  if ((await foldersWithProjects()).length > 0) {
    void room.reveal(() =>
      vscode.window.activeTextEditor !== undefined || vscode.window.tabGroups.activeTabGroup.activeTab !== undefined
        ? vscode.commands.executeCommand('workbench.action.focusActiveEditorGroup')
        : Promise.resolve(),
    );
  }
}

export function deactivate(): void {
  // Everything, including the server processes, is disposed through context.subscriptions.
}
