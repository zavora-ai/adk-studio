import { randomBytes } from 'node:crypto';
import * as nodePath from 'node:path';
import * as vscode from 'vscode';
import { DEFAULT_PROJECT_FILE } from './core/api';
import { pageKey, renderPage, type Page } from './core/html';
import { readProjectId } from './core/jsonPath';
import { originOf, roomUrl } from './core/urls';
import { readRoomMessage, roomBadge } from './core/room';
import { CANVAS_VIEW_TYPE, currentTheme, serverPage } from './canvas';
import type { Host } from './host';
import type { SessionManager, StudioSession } from './session';

/** Put a task in the editor's own chat for the person to send to their coding
 *  agent. The person sends it: the query is left in the input, not submitted.
 *  An editor without that chat gets the task on the clipboard instead. */
export async function sendToEditorChat(task: string): Promise<void> {
  try {
    await vscode.commands.executeCommand('workbench.action.chat.open', { query: task, isPartialQuery: true });
  } catch {
    await vscode.env.clipboard.writeText(task);
    void vscode.window.showInformationMessage('Copied the task. Paste it into your coding agent to have it build the code.');
  }
}

/** The agent sidebar's view: in the editor's secondary side bar, beside its own chat. */
export const ROOM_VIEW_ID = 'adkStudio.room';

function isProjectFile(uri: vscode.Uri): boolean {
  return uri.scheme === 'file' && nodePath.basename(uri.fsPath) === DEFAULT_PROJECT_FILE;
}

/** The project file in the active tab, as canvas or as text. */
function activeProjectUri(): vscode.Uri | undefined {
  const input = vscode.window.tabGroups.activeTabGroup.activeTab?.input;
  if ((input instanceof vscode.TabInputCustom || input instanceof vscode.TabInputText) && isProjectFile(input.uri)) {
    return input.uri;
  }
  const editor = vscode.window.activeTextEditor?.document.uri;
  return editor !== undefined && isProjectFile(editor) ? editor : undefined;
}

/**
 * The agent sidebar: the server's room page in a webview view. It follows the
 * project file in the active editor, shows the waiting count as the view's
 * badge, and opens a project's canvas when the room asks.
 */
export class RoomViewProvider implements vscode.WebviewViewProvider, vscode.Disposable {
  private view: vscode.WebviewView | undefined;
  /** A reveal is under way: the view's first opening takes a moment. */
  private revealing = false;
  private session: StudioSession | undefined;
  private projectId: string | undefined;
  private shownKey = '';
  private readonly disposables: vscode.Disposable[] = [];
  private readonly sessionListeners: vscode.Disposable[] = [];

  constructor(
    private readonly host: Host,
    private readonly manager: SessionManager,
  ) {
    this.disposables.push(
      vscode.window.tabGroups.onDidChangeTabs(() => this.followActive()),
      vscode.window.onDidChangeActiveTextEditor(() => this.followActive()),
      vscode.window.onDidChangeActiveColorTheme(() => this.render()),
      manager.onDidChange(() => this.render()),
    );
  }

  register(): vscode.Disposable {
    return vscode.window.registerWebviewViewProvider(ROOM_VIEW_ID, this, {
      webviewOptions: { retainContextWhenHidden: true },
    });
  }

  dispose(): void {
    this.sessionListeners.forEach((listener) => listener.dispose());
    this.disposables.forEach((disposable) => disposable.dispose());
  }

  resolveWebviewView(view: vscode.WebviewView): void {
    this.view = view;
    this.shownKey = '';
    view.webview.options = { enableScripts: true, localResourceRoots: [] };
    view.onDidDispose(() => {
      if (this.view === view) {
        this.view = undefined;
      }
    });
    view.webview.onDidReceiveMessage((message: unknown) => this.onMessage(message));
    if (!this.followActive()) {
      this.useSession(this.session ?? this.manager.workspaceSessions()[0]);
      this.render();
    }
  }

  /**
   * Open the sidebar without taking the person away from what they are doing:
   * when a Studio folder opens, when a canvas opens, when the ADK Studio view
   * is shown. Does nothing when `adkStudio.openAgentSidebar` is off or the
   * sidebar is already showing. `returnFocus` puts focus back where it was,
   * since the first opening of a view can only be done by focusing it.
   */
  async reveal(returnFocus?: () => Thenable<unknown>): Promise<void> {
    if (!vscode.workspace.getConfiguration('adkStudio').get<boolean>('openAgentSidebar', true)) {
      return;
    }
    if (this.view !== undefined) {
      if (!this.view.visible) {
        this.view.show(true);
      }
      return;
    }
    if (this.revealing) {
      return;
    }
    this.revealing = true;
    try {
      await vscode.commands.executeCommand(`${ROOM_VIEW_ID}.focus`);
      if (returnFocus !== undefined) {
        await returnFocus();
      }
    } catch {
      // A layout that cannot show it (the view was removed by the person): leave it.
    } finally {
      this.revealing = false;
    }
  }

  /** Show the room on a project, from a command. */
  async show(session: StudioSession, projectId: string | undefined): Promise<void> {
    this.useSession(session);
    if (projectId !== undefined) {
      this.projectId = projectId;
    }
    this.render();
    await vscode.commands.executeCommand(`${ROOM_VIEW_ID}.focus`);
  }

  /** Switch to the project in the active editor, if there is one. */
  private followActive(): boolean {
    const uri = activeProjectUri();
    if (uri === undefined) {
      return false;
    }
    const session = this.manager.forUri(uri) ?? this.manager.acquire(uri).session;
    const document = vscode.workspace.textDocuments.find((candidate) => candidate.uri.toString() === uri.toString());
    const id = session.projectAt(uri.fsPath)?.id ?? (document !== undefined ? readProjectId(document.getText()) : undefined);
    this.useSession(session);
    if (id !== undefined) {
      this.projectId = id;
    }
    this.render();
    return true;
  }

  private useSession(session: StudioSession | undefined): void {
    if (session === this.session) {
      return;
    }
    this.sessionListeners.forEach((listener) => listener.dispose());
    this.sessionListeners.length = 0;
    this.session = session;
    if (session !== undefined) {
      this.sessionListeners.push(session.onDidChangeState(() => this.render()));
      if (this.view !== undefined && vscode.workspace.isTrusted) {
        session.start().catch(() => undefined);
      }
    }
  }

  private page(): Page {
    const session = this.session;
    if (session === undefined) {
      return {
        kind: 'error',
        title: 'No workspace folder',
        message: 'Open the folder that holds your ADK Studio projects; its agents show up here.',
        actions: [],
      };
    }
    const state = session.state;
    if (state.kind !== 'ready') {
      return serverPage(state, 'The agent sidebar');
    }
    return {
      kind: 'frame',
      src: roomUrl(state.externalUrl, { theme: currentTheme(), ...(this.projectId !== undefined ? { projectId: this.projectId } : {}) }),
      origin: originOf(state.externalUrl),
      title: 'ADK Studio agents',
    };
  }

  private render(force = false): void {
    const view = this.view;
    if (view === undefined) {
      return;
    }
    if (this.session !== undefined && this.session.state.kind === 'idle' && vscode.workspace.isTrusted) {
      this.session.start().catch(() => undefined);
    }
    const page = this.page();
    const key = pageKey(page);
    if (!force && key === this.shownKey) {
      return;
    }
    this.shownKey = key;
    view.webview.html = renderPage(page, randomBytes(16).toString('base64'));
  }

  private onMessage(message: unknown): void {
    const room = readRoomMessage(message);
    if (room !== undefined) {
      if (this.view !== undefined && 'waiting' in room) {
        this.view.badge = roomBadge(room.waiting);
      }
      if (room.action === 'openCanvas') {
        void this.openCanvas(room.project ?? this.projectId);
      }
      if (room.action === 'handoff' && room.task !== undefined) {
        void sendToEditorChat(room.task);
      }
      return;
    }
    const { type, id } = (message ?? {}) as { type?: unknown; id?: unknown };
    if (type !== 'action' || typeof id !== 'string') {
      return;
    }
    switch (id) {
      case 'retry':
        if (this.session?.state.kind === 'ready') {
          void this.session.refresh().then(() => this.render(true));
        } else {
          this.session?.restart().catch(() => undefined);
        }
        break;
      case 'selectBinary':
        void vscode.commands.executeCommand('adkStudio.selectBinary');
        break;
      case 'showLog':
        this.host.log.show();
        break;
      case 'manageTrust':
        void vscode.commands.executeCommand('workbench.trust.manage');
        break;
      case 'getStarted':
        void vscode.commands.executeCommand('adkStudio.getStarted');
        break;
      default:
        break;
    }
  }

  private async openCanvas(projectId: string | undefined): Promise<void> {
    const project = projectId !== undefined ? this.session?.project(projectId) : undefined;
    if (this.session === undefined || project === undefined) {
      return;
    }
    const uri = vscode.Uri.file(this.session.fileFor(project));
    await vscode.commands.executeCommand('vscode.openWith', uri, CANVAS_VIEW_TYPE);
  }
}
