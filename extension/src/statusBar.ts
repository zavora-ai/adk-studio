import * as vscode from 'vscode';
import { findingsSummary, plural } from './core/api';
import { PROJECTS_VIEW_ID } from './projectsView';
import type { SessionManager } from './session';

/** "ADK Studio" in the status bar with project and finding counts; click opens the view. */
export class StudioStatusBar implements vscode.Disposable {
  private readonly item = vscode.window.createStatusBarItem('adkStudio.status', vscode.StatusBarAlignment.Left, 10);
  private readonly subscriptions: vscode.Disposable[];

  constructor(private readonly manager: SessionManager) {
    this.item.name = 'ADK Studio';
    this.item.command = `${PROJECTS_VIEW_ID}.focus`;
    this.subscriptions = [
      manager.onDidChange(() => this.update()),
      vscode.workspace.onDidGrantWorkspaceTrust(() => this.update()),
    ];
    this.update();
  }

  dispose(): void {
    this.subscriptions.forEach((subscription) => subscription.dispose());
    this.item.dispose();
  }

  update(): void {
    const sessions = this.manager.all();
    if (sessions.length === 0) {
      this.item.hide();
      return;
    }
    const tooltip = new vscode.MarkdownString();
    let projects = 0;
    let errors = 0;
    let warnings = 0;
    let ready = 0;
    let starting = 0;
    let missing = 0;
    let failed = 0;
    for (const session of sessions) {
      const state = session.state;
      let line: string;
      if (state.kind === 'ready') {
        ready++;
        const totals = session.totals();
        projects += totals.projects;
        errors += totals.errors;
        warnings += totals.warnings;
        line = `${plural(totals.projects, 'project')}, ${findingsSummary(totals.errors, totals.warnings)}`;
        if (totals.refused > 0) {
          line += `, ${plural(totals.refused, 'refused file')}`;
        }
        if (session.snapshot.checkUnavailable) {
          line += ' (this adk-studio build does not report findings)';
        }
      } else if (state.kind === 'starting') {
        starting++;
        line = 'starting';
      } else if (state.kind === 'failed') {
        if (state.error.code === 'binary-missing') {
          missing++;
          line = 'adk-studio binary not found';
        } else {
          failed++;
          line = 'server could not start';
        }
      } else if (state.kind === 'untrusted' || !vscode.workspace.isTrusted) {
        line = 'Restricted Mode: server not started';
      } else {
        line = 'not started';
      }
      tooltip.appendMarkdown(`**${session.name.replace(/[\\`*_{}[\]()#+\-.!|<>]/g, '\\$&')}**: ${line}\n\n`);
    }
    tooltip.appendMarkdown('Click to open the ADK Studio view.');

    let text: string;
    if (!vscode.workspace.isTrusted) {
      text = '$(shield) ADK Studio: Restricted Mode';
    } else if (ready > 0) {
      text = `$(type-hierarchy) ADK Studio: ${plural(projects, 'project')}`;
      if (errors > 0 || warnings > 0) {
        text += `  $(error) ${errors} $(warning) ${warnings}`;
      }
      if (missing + failed > 0) {
        text += '  $(alert)';
      }
    } else if (starting > 0) {
      text = '$(sync~spin) ADK Studio: starting';
    } else if (missing > 0) {
      text = '$(warning) ADK Studio: binary not found';
    } else if (failed > 0) {
      text = '$(error) ADK Studio: server stopped';
    } else {
      text = '$(type-hierarchy) ADK Studio';
    }
    this.item.text = text;
    this.item.tooltip = tooltip;
    this.item.backgroundColor =
      ready > 0 && errors > 0 ? new vscode.ThemeColor('statusBarItem.errorBackground') : undefined;
    this.item.show();
  }
}
