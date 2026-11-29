import * as vscode from 'vscode';

const SOURCE = 'ADK Studio';

/** Offers the builder as a quick fix on every Studio finding in a project file. */
export class FindingQuickFixes implements vscode.CodeActionProvider {
  static readonly kinds = [vscode.CodeActionKind.QuickFix];

  provideCodeActions(
    document: vscode.TextDocument,
    _range: vscode.Range,
    context: vscode.CodeActionContext,
  ): vscode.CodeAction[] {
    const actions: vscode.CodeAction[] = [];
    for (const diagnostic of context.diagnostics) {
      // A file Studio could not load has nothing for the builder to edit.
      if (diagnostic.source !== SOURCE || diagnostic.code === 'refused') {
        continue;
      }
      const code = typeof diagnostic.code === 'string' ? diagnostic.code : 'finding';
      const fix = new vscode.CodeAction(`Fix with the Builder: ${code}`, vscode.CodeActionKind.QuickFix);
      fix.diagnostics = [diagnostic];
      fix.command = {
        command: 'adkStudio.fixWithBuilder',
        title: 'Fix with the Builder',
        arguments: [document.uri, code, diagnostic.message],
      };
      actions.push(fix);
      const show = new vscode.CodeAction('Show on the canvas', vscode.CodeActionKind.QuickFix);
      show.diagnostics = [diagnostic];
      show.command = { command: 'adkStudio.openCanvas', title: 'Open Canvas', arguments: [document.uri] };
      actions.push(show);
    }
    return actions;
  }

  register(): vscode.Disposable {
    return vscode.languages.registerCodeActionsProvider(
      { scheme: 'file', pattern: '**/studio.project.json' },
      this,
      { providedCodeActionKinds: FindingQuickFixes.kinds },
    );
  }
}
