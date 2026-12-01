import { randomBytes } from 'node:crypto';
import * as nodePath from 'node:path';
import * as vscode from 'vscode';
import { isProjectFilePath } from './core/api';
import { pageKey, renderPage, type Page, type PageAction } from './core/html';
import { readProjectId } from './core/jsonPath';
import { browserUrl, canvasUrl, originOf, type CanvasTheme } from './core/urls';
import type { Host } from './host';
import type { SessionManager, StudioSession } from './session';

export const CANVAS_VIEW_TYPE = 'adkStudio.canvas';

const OPEN_TEXT: PageAction = { id: 'openText', label: 'Open as Text' };
const COMPARE: PageAction = { id: 'compareCanvas', label: 'Compare on the Canvas' };
const INSTALL_HELP =
  'Install it with:\n    cargo install adk-studio\n' +
  'This needs the Rust toolchain from https://rustup.rs. ' +
  'If you already have the binary somewhere else, select it and the canvas opens right away.';

export function currentTheme(): CanvasTheme {
  const kind = vscode.window.activeColorTheme.kind;
  return kind === vscode.ColorThemeKind.Light || kind === vscode.ColorThemeKind.HighContrastLight ? 'light' : 'dark';
}

/**
 * What a webview over a Studio server shows while the server is not ready:
 * starting, refused in Restricted Mode, or failed with the next step to take.
 * `what` names the view ("The canvas", "The agent sidebar"); `extra` adds
 * actions of the view's own, such as Open as Text.
 */
export function serverPage(
  state: Exclude<StudioSession['state'], { kind: 'ready' }>,
  what: string,
  extra: (actions: PageAction[]) => PageAction[] = (actions) => actions,
): Page {
  switch (state.kind) {
    case 'idle':
      return { kind: 'loading', message: 'Starting the Studio server...' };
    case 'starting':
      return { kind: 'loading', message: state.message };
    case 'untrusted':
      return {
        kind: 'error',
        title: `${what} is not available in Restricted Mode`,
        message:
          'ADK Studio runs a local server over this folder, and it does not start one until you trust the ' +
          'workspace. Trust the workspace to use it; project files can still be edited as text.',
        actions: extra([{ id: 'manageTrust', label: 'Manage Workspace Trust', primary: true }]),
      };
    case 'failed':
      if (state.error.code === 'binary-missing') {
        return {
          kind: 'error',
          title: 'The adk-studio binary was not found',
          message: `${state.error.message}\n\n${INSTALL_HELP}`,
          detail: state.error.detail,
          actions: extra([
            { id: 'selectBinary', label: 'Select Studio Binary...', primary: true },
            { id: 'retry', label: 'Try Again' },
            { id: 'getStarted', label: 'Open the Setup Guide' },
          ]),
        };
      }
      return {
        kind: 'error',
        title: 'The Studio server could not start',
        message: state.error.message,
        detail: state.error.detail,
        actions: extra([
          { id: 'retry', label: 'Try Again', primary: true },
          { id: 'showLog', label: 'Show Studio Log' },
          { id: 'selectBinary', label: 'Select Studio Binary...' },
        ]),
      };
  }
}

/**
 * Keeps one webview showing the Studio UI of one session: a loading page while
 * the server starts, an error page with next steps when it cannot, and
 * otherwise a frame onto the server.
 */
class StudioFrame implements vscode.Disposable {
  private readonly disposables: vscode.Disposable[] = [];
  private shownKey = '';
  private shownKind: Page['kind'] | undefined;

  constructor(
    private readonly host: Host,
    private readonly panel: vscode.WebviewPanel,
    private readonly session: StudioSession,
    /** The project document, or undefined for Studio's start screen. */
    private readonly document: vscode.TextDocument | undefined,
    /** A git revision to show the project's changes since, if any. */
    private readonly compare?: string,
  ) {
    panel.webview.options = { enableScripts: true, localResourceRoots: [] };
    this.disposables.push(
      panel.webview.onDidReceiveMessage((message: unknown) => this.onMessage(message)),
      session.onDidChangeState(() => this.render()),
      session.onDidChangeSnapshot(() => this.render()),
      vscode.window.onDidChangeActiveColorTheme(() => this.render()),
      vscode.workspace.onDidChangeTextDocument((event) => {
        // Only what is on disk matters: the server reads the file, not the buffer.
        if (event.document === this.document && !event.document.isDirty) {
          this.render();
        }
      }),
    );
  }

  open(): void {
    this.render();
    this.session.start().catch(() => undefined);
  }

  dispose(): void {
    this.disposables.forEach((disposable) => disposable.dispose());
  }

  private show(page: Page, force = false): void {
    const key = pageKey(page);
    if (!force && key === this.shownKey) {
      return;
    }
    this.shownKey = key;
    this.shownKind = page.kind;
    this.panel.webview.html = renderPage(page, randomBytes(16).toString('base64'));
  }

  private withText(actions: PageAction[]): PageAction[] {
    return this.document !== undefined ? [...actions, OPEN_TEXT] : actions;
  }

  private page(): Page {
    const state = this.session.state;
    switch (state.kind) {
      case 'idle':
      case 'starting':
      case 'untrusted':
      case 'failed':
        return serverPage(state, 'The canvas', (actions) => this.withText(actions));
      case 'ready': {
        const theme = currentTheme();
        const origin = originOf(state.externalUrl);
        if (this.document === undefined) {
          return {
            kind: 'frame',
            src: canvasUrl(state.externalUrl, { theme }),
            origin,
            title: 'ADK Studio',
          };
        }
        const projectId = readProjectId(this.document.getText());
        if (projectId === undefined) {
          return {
            kind: 'error',
            title: 'This file has no project id',
            message:
              'The canvas opens a project by the "project_id" at the top level of studio.project.json, and this ' +
              'file does not have one (or is not valid JSON). Fix the file as text, or create a project with ' +
              '"ADK Studio: New Project".',
            actions: [{ ...OPEN_TEXT, primary: true }, { id: 'retry', label: 'Try Again' }],
          };
        }
        const refused = this.session.problemAt(this.document.uri.fsPath);
        if (refused !== undefined && this.session.project(projectId) === undefined && this.shownKind !== 'frame') {
          return {
            kind: 'error',
            title: 'Studio refused this file',
            message:
              'Studio read the file but could not load it as a project. Fix the problem below as text; ' +
              'the canvas opens as soon as the file is valid again.',
            detail: refused.message,
            actions: [{ ...OPEN_TEXT, primary: true }, { id: 'retry', label: 'Try Again' }],
          };
        }
        return {
          kind: 'frame',
          src: canvasUrl(state.externalUrl, { projectId, theme, ...(this.compare !== undefined ? { compare: this.compare } : {}) }),
          origin,
          title: this.compare !== undefined ? 'ADK Studio changes' : 'ADK Studio canvas',
        };
      }
    }
  }

  private render(force = false): void {
    this.show(this.page(), force);
  }

  private onMessage(message: unknown): void {
    if (typeof message !== 'object' || message === null) {
      return;
    }
    const { type, id } = message as { type?: unknown; id?: unknown };
    if (type !== 'action' || typeof id !== 'string') {
      return;
    }
    switch (id) {
      case 'openText':
        if (this.document !== undefined) {
          void vscode.commands.executeCommand('vscode.openWith', this.document.uri, 'default', this.panel.viewColumn);
        }
        break;
      case 'retry':
        this.shownKind = undefined;
        if (this.session.state.kind === 'ready') {
          void this.session.refresh().then(() => this.render(true));
        } else {
          this.session.restart().catch(() => undefined);
        }
        break;
      case 'reload':
        this.render(true);
        break;
      case 'openBrowser': {
        const state = this.session.state;
        if (state.kind === 'ready') {
          const id = this.document !== undefined ? readProjectId(this.document.getText()) : undefined;
          void vscode.env.openExternal(vscode.Uri.parse(browserUrl(state.externalUrl, id), true));
        }
        break;
      }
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
}

/**
 * The canvas as the default editor of studio.project.json. It is a custom
 * *text* editor: VS Code owns the document, so undo, dirty state, SCM diffs
 * and "Reopen With > Text Editor" keep working. The canvas itself saves
 * through the server to disk and VS Code reloads the clean document.
 */
export class CanvasEditorProvider implements vscode.CustomTextEditorProvider {
  constructor(
    private readonly host: Host,
    private readonly manager: SessionManager,
    /** A canvas opened on a project: its agents open beside it. */
    private readonly onOpened: () => Promise<void> = async () => undefined,
  ) {}

  register(): vscode.Disposable {
    return vscode.window.registerCustomEditorProvider(CANVAS_VIEW_TYPE, this, {
      webviewOptions: { retainContextWhenHidden: true },
    });
  }

  resolveCustomTextEditor(document: vscode.TextDocument, panel: vscode.WebviewPanel): void {
    if (document.uri.scheme !== 'file') {
      // For example one side of a source control comparison (git:), or an untitled file.
      panel.webview.options = { enableScripts: true, localResourceRoots: [] };
      // An earlier revision of a project file: the canvas can show what changed
      // since the last commit, component by component, on the file on disk.
      const comparable = document.uri.scheme !== 'untitled' && isProjectFilePath(document.uri.fsPath);
      panel.webview.html = renderPage(
        {
          kind: 'error',
          title: comparable ? 'This is an earlier revision of the project' : 'The canvas only opens project files on disk',
          message: comparable
            ? 'The canvas shows the project file in your folder. To see what changed since the last commit, ' +
              'agent by agent, compare on the canvas; to read this revision line by line, open it as text.'
            : `This is a "${document.uri.scheme}" document, and the Studio server only reads the files in your ` +
              'folder. Open it as text to read it.',
          actions: comparable
            ? [{ ...COMPARE, primary: true }, OPEN_TEXT]
            : [{ ...OPEN_TEXT, primary: true }],
        },
        randomBytes(16).toString('base64'),
      );
      const listener = panel.webview.onDidReceiveMessage((message: { type?: string; id?: string }) => {
        if (message?.type === 'action' && message.id === 'openText') {
          void vscode.commands.executeCommand('vscode.openWith', document.uri, 'default', panel.viewColumn);
        } else if (message?.type === 'action' && message.id === COMPARE.id) {
          void openCompareCanvas(this.host, this.manager, vscode.Uri.file(document.uri.fsPath));
        }
      });
      panel.onDidDispose(() => listener.dispose());
      return;
    }
    const { session, release } = this.manager.acquire(document.uri);
    const frame = new StudioFrame(this.host, panel, session, document);
    panel.onDidDispose(() => {
      frame.dispose();
      release();
    });
    frame.open();
    void this.onOpened();
  }
}

const startPanels = new Map<StudioSession, vscode.WebviewPanel>();

/** Opens Studio's own start screen (templates, saved-project teams) in an editor tab. */
export function openStartScreen(host: Host, session: StudioSession): void {
  const existing = startPanels.get(session);
  if (existing !== undefined) {
    existing.reveal();
    return;
  }
  const panel = vscode.window.createWebviewPanel(
    'adkStudio.start',
    `ADK Studio: ${session.name}`,
    vscode.ViewColumn.Active,
    { enableScripts: true, retainContextWhenHidden: true, localResourceRoots: [] },
  );
  const frame = new StudioFrame(host, panel, session, undefined);
  startPanels.set(session, panel);
  panel.onDidDispose(() => {
    startPanels.delete(session);
    frame.dispose();
  });
  frame.open();
}

const comparePanels = new Map<string, vscode.WebviewPanel>();

/**
 * Opens a project's canvas in compare mode: what changed since the last
 * commit, marked on the nodes and listed in words. A tab of its own, since the
 * project's editor tab is the canvas as it is now.
 */
export async function openCompareCanvas(host: Host, manager: SessionManager, uri: vscode.Uri, base = 'HEAD'): Promise<void> {
  const key = `${uri.fsPath}@${base}`;
  const existing = comparePanels.get(key);
  if (existing !== undefined) {
    existing.reveal();
    return;
  }
  const document = await vscode.workspace.openTextDocument(uri);
  const { session, release } = manager.acquire(uri);
  const folder = nodePath.basename(nodePath.dirname(uri.fsPath));
  const panel = vscode.window.createWebviewPanel(
    'adkStudio.compare',
    `${folder}: changes since ${base === 'HEAD' ? 'last commit' : base}`,
    vscode.ViewColumn.Active,
    { enableScripts: true, retainContextWhenHidden: true, localResourceRoots: [] },
  );
  const frame = new StudioFrame(host, panel, session, document, base);
  comparePanels.set(key, panel);
  panel.onDidDispose(() => {
    comparePanels.delete(key);
    frame.dispose();
    release();
  });
  frame.open();
}
