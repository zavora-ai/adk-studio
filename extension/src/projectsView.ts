import * as vscode from 'vscode';
import { findingsSummary, plural, projectFileRelativePath, type Finding, type ProjectRef, type WorkspaceProblem } from './core/api';
import type { SessionManager, StudioSession } from './session';

export const PROJECTS_VIEW_ID = 'adkStudio.projects';

export type StudioNode =
  | { kind: 'folder'; session: StudioSession }
  | { kind: 'project'; session: StudioSession; project: ProjectRef }
  | { kind: 'finding'; session: StudioSession; project: ProjectRef; finding: Finding }
  | { kind: 'refused'; session: StudioSession }
  | { kind: 'problem'; session: StudioSession; problem: WorkspaceProblem }
  | { kind: 'note'; session: StudioSession; label: string; icon: string; command?: vscode.Command };

/** Which welcome message the view shows when the tree is empty. */
export type ViewState = 'noFolder' | 'untrusted' | 'binaryMissing' | 'starting' | 'failed' | 'ready';

export function viewState(manager: SessionManager): ViewState {
  const sessions = manager.all();
  if (sessions.length === 0) {
    return 'noFolder';
  }
  if (!vscode.workspace.isTrusted) {
    return 'untrusted';
  }
  if (sessions.length > 1) {
    return 'ready';
  }
  const session = sessions[0];
  if (session === undefined) {
    return 'noFolder';
  }
  const state = session.state;
  switch (state.kind) {
    case 'untrusted':
      return 'untrusted';
    case 'failed':
      return state.error.code === 'binary-missing' ? 'binaryMissing' : 'failed';
    case 'ready':
      return session.snapshot.workspace === undefined ? 'starting' : 'ready';
    default:
      return 'starting';
  }
}

function severityIcon(errors: number, warnings: number, ok: string): vscode.ThemeIcon {
  if (errors > 0) {
    return new vscode.ThemeIcon('error', new vscode.ThemeColor('list.errorForeground'));
  }
  if (warnings > 0) {
    return new vscode.ThemeIcon('warning', new vscode.ThemeColor('list.warningForeground'));
  }
  return new vscode.ThemeIcon(ok);
}

function sessionSummary(session: StudioSession): string {
  const state = session.state;
  switch (state.kind) {
    case 'idle':
      return vscode.workspace.isTrusted ? 'not started' : 'Restricted Mode';
    case 'untrusted':
      return 'Restricted Mode';
    case 'starting':
      return 'starting';
    case 'failed':
      return state.error.code === 'binary-missing' ? 'adk-studio not found' : 'server could not start';
    case 'ready': {
      const totals = session.totals();
      const parts = [plural(totals.projects, 'project')];
      if (totals.errors + totals.warnings > 0) {
        parts.push(findingsSummary(totals.errors, totals.warnings));
      }
      if (totals.refused > 0) {
        parts.push(`${totals.refused} refused`);
      }
      return parts.join(', ');
    }
  }
}

export class ProjectsTree implements vscode.TreeDataProvider<StudioNode>, vscode.Disposable {
  private readonly emitter = new vscode.EventEmitter<StudioNode | undefined>();
  private readonly subscription: vscode.Disposable;
  readonly onDidChangeTreeData = this.emitter.event;

  constructor(private readonly manager: SessionManager) {
    this.subscription = manager.onDidChange(() => this.emitter.fire(undefined));
  }

  dispose(): void {
    this.subscription.dispose();
    this.emitter.dispose();
  }

  getChildren(node?: StudioNode): StudioNode[] {
    if (node === undefined) {
      const sessions = this.manager.all();
      // Showing the view is what starts the servers.
      if (vscode.workspace.isTrusted) {
        for (const session of sessions) {
          if (session.state.kind === 'idle') {
            session.start().catch(() => undefined);
          }
        }
      }
      const only = sessions[0];
      if (sessions.length === 1 && only !== undefined) {
        // One folder: no folder level, and an empty tree lets the welcome view explain the state.
        return only.state.kind === 'ready' ? this.sessionChildren(only) : [];
      }
      return sessions.map((session) => ({ kind: 'folder', session }));
    }
    switch (node.kind) {
      case 'folder':
        return this.sessionChildren(node.session);
      case 'project':
        return (node.session.snapshot.checks.get(node.project.id)?.findings ?? []).map((finding) => ({
          kind: 'finding',
          session: node.session,
          project: node.project,
          finding,
        }));
      case 'refused':
        return (node.session.snapshot.workspace?.problems ?? []).map((problem) => ({
          kind: 'problem',
          session: node.session,
          problem,
        }));
      default:
        return [];
    }
  }

  private sessionChildren(session: StudioSession): StudioNode[] {
    const state = session.state;
    if (state.kind !== 'ready') {
      // Only reached with several folders; a single folder uses the welcome view.
      const note = (label: string, icon: string, command?: vscode.Command): StudioNode[] => [
        { kind: 'note', session, label, icon, command },
      ];
      if (state.kind === 'untrusted' || !vscode.workspace.isTrusted) {
        return note('Trust the workspace to start the Studio server', 'shield', {
          command: 'workbench.trust.manage',
          title: 'Manage Workspace Trust',
        });
      }
      if (state.kind === 'failed') {
        return state.error.code === 'binary-missing'
          ? note('adk-studio was not found. Select the binary...', 'warning', {
              command: 'adkStudio.selectBinary',
              title: 'Select Studio Binary',
            })
          : note('The server could not start. Show the log...', 'error', {
              command: 'adkStudio.showLog',
              title: 'Show Studio Log',
            });
      }
      return note('Starting the Studio server...', 'loading~spin');
    }
    const workspace = session.snapshot.workspace;
    if (workspace === undefined) {
      return [];
    }
    const nodes: StudioNode[] = workspace.projects.map((project) => ({ kind: 'project', session, project }));
    if (workspace.problems.length > 0) {
      nodes.push({ kind: 'refused', session });
    }
    if (nodes.length === 0 && this.manager.all().length > 1) {
      nodes.push({
        kind: 'note',
        session,
        label: 'No projects yet. Create one...',
        icon: 'add',
        command: { command: 'adkStudio.newProject', title: 'New Project', arguments: [{ kind: 'folder', session }] },
      });
    }
    return nodes;
  }

  getTreeItem(node: StudioNode): vscode.TreeItem {
    switch (node.kind) {
      case 'folder': {
        const item = new vscode.TreeItem(node.session.name, vscode.TreeItemCollapsibleState.Expanded);
        item.description = sessionSummary(node.session);
        item.iconPath = new vscode.ThemeIcon('root-folder');
        item.tooltip = node.session.root;
        item.contextValue = 'folder';
        return item;
      }
      case 'project': {
        const { project, session } = node;
        const check = session.snapshot.checks.get(project.id);
        const findings = check?.findings.length ?? 0;
        const item = new vscode.TreeItem(
          project.name,
          findings > 0 ? vscode.TreeItemCollapsibleState.Collapsed : vscode.TreeItemCollapsibleState.None,
        );
        const parts = [`revision ${project.revision}`];
        if (check !== undefined) {
          parts.push(findingsSummary(check.errors, check.warnings));
        }
        item.description = parts.join(' · ');
        item.iconPath = severityIcon(check?.errors ?? 0, check?.warnings ?? 0, 'type-hierarchy');
        const relative = projectFileRelativePath(project.path, session.snapshot.workspace?.projectFile);
        item.tooltip = new vscode.MarkdownString(
          [
            `**${project.name.replace(/[\\`*_{}[\]()#+\-.!|<>]/g, '\\$&')}**`,
            `File: \`${relative}\``,
            `Project id: \`${project.id}\``,
            `Revision: ${project.revision}`,
            check !== undefined
              ? `Check: ${findingsSummary(check.errors, check.warnings)}`
              : session.snapshot.checkUnavailable
                ? 'Check: not available from this adk-studio build'
                : 'Check: not read yet',
          ].join('\n\n'),
        );
        item.contextValue = 'project';
        item.command = { command: 'adkStudio.openCanvas', title: 'Open Canvas', arguments: [node] };
        return item;
      }
      case 'finding': {
        const { finding } = node;
        const item = new vscode.TreeItem(finding.message, vscode.TreeItemCollapsibleState.None);
        item.description = [finding.code, finding.path].filter((part) => part !== '').join(' · ');
        item.iconPath = severityIcon(finding.severity === 'error' ? 1 : 0, finding.severity === 'warning' ? 1 : 0, 'info');
        item.tooltip = `${finding.message}\n${finding.path === '' ? 'Whole document' : finding.path}`;
        item.contextValue = 'finding';
        item.command = { command: 'adkStudio.revealFinding', title: 'Show Finding in File', arguments: [node] };
        return item;
      }
      case 'refused': {
        const count = node.session.snapshot.workspace?.problems.length ?? 0;
        const item = new vscode.TreeItem('Refused files', vscode.TreeItemCollapsibleState.Expanded);
        item.description = String(count);
        item.iconPath = new vscode.ThemeIcon('circle-slash', new vscode.ThemeColor('list.errorForeground'));
        item.tooltip = 'Project files Studio found but could not load. Open one as text to fix it.';
        item.contextValue = 'refused';
        return item;
      }
      case 'problem': {
        const relative = projectFileRelativePath(node.problem.path, node.session.snapshot.workspace?.projectFile);
        const item = new vscode.TreeItem(relative, vscode.TreeItemCollapsibleState.None);
        item.description = node.problem.message;
        item.tooltip = `${relative}\n${node.problem.message}`;
        item.iconPath = new vscode.ThemeIcon('error', new vscode.ThemeColor('list.errorForeground'));
        item.contextValue = 'problem';
        item.command = { command: 'adkStudio.openAsText', title: 'Open as Text', arguments: [node] };
        return item;
      }
      case 'note': {
        const item = new vscode.TreeItem(node.label, vscode.TreeItemCollapsibleState.None);
        item.iconPath = new vscode.ThemeIcon(node.icon);
        item.command = node.command;
        item.contextValue = 'note';
        return item;
      }
    }
  }
}
