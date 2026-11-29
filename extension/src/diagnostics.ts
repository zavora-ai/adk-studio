import * as fs from 'node:fs/promises';
import * as vscode from 'vscode';
import { locatePath, type TextRange } from './core/jsonPath';
import { samePath, type SessionManager } from './session';

const SOURCE = 'ADK Studio';

function toRange(range: TextRange): vscode.Range {
  return new vscode.Range(range.start.line, range.start.character, range.end.line, range.end.character);
}

/** The text ranges are computed against: the open editor's buffer if there is one, else the file. */
async function textOf(fsPath: string): Promise<string | undefined> {
  const open = vscode.workspace.textDocuments.find(
    (document) => document.uri.scheme === 'file' && samePath(document.uri.fsPath, fsPath),
  );
  if (open !== undefined) {
    return open.getText();
  }
  try {
    return await fs.readFile(fsPath, 'utf8');
  } catch {
    return undefined;
  }
}

/** Publishes Studio's findings, and refused files, as diagnostics on studio.project.json. */
export class StudioDiagnostics implements vscode.Disposable {
  private readonly collection = vscode.languages.createDiagnosticCollection('adk-studio');
  private readonly subscription: vscode.Disposable;
  private run = 0;

  constructor(private readonly manager: SessionManager) {
    this.subscription = manager.onDidChange(() => void this.update());
  }

  dispose(): void {
    this.subscription.dispose();
    this.collection.dispose();
  }

  async update(): Promise<void> {
    const run = ++this.run;
    const entries: [vscode.Uri, vscode.Diagnostic[]][] = [];
    for (const session of this.manager.all()) {
      const { workspace, checks } = session.snapshot;
      if (session.state.kind !== 'ready' || workspace === undefined) {
        continue;
      }
      for (const project of workspace.projects) {
        const check = checks.get(project.id);
        if (check === undefined) {
          continue;
        }
        const file = session.fileFor(project);
        const text = check.findings.length > 0 ? ((await textOf(file)) ?? '') : '';
        const diagnostics = check.findings.map((finding) => {
          const located = locatePath(text, finding.path);
          const diagnostic = new vscode.Diagnostic(
            toRange(located.range),
            located.match === 'exact' || finding.path === '' ? finding.message : `${finding.message} (at ${finding.path})`,
            finding.severity === 'warning' ? vscode.DiagnosticSeverity.Warning : vscode.DiagnosticSeverity.Error,
          );
          diagnostic.source = SOURCE;
          if (finding.code !== '') {
            diagnostic.code = finding.code;
          }
          return diagnostic;
        });
        entries.push([vscode.Uri.file(file), diagnostics]);
      }
      for (const problem of workspace.problems) {
        const diagnostic = new vscode.Diagnostic(
          new vscode.Range(0, 0, 0, 1),
          `Studio could not load this file: ${problem.message}`,
          vscode.DiagnosticSeverity.Error,
        );
        diagnostic.source = SOURCE;
        diagnostic.code = 'refused';
        entries.push([vscode.Uri.file(session.fileFor(problem)), [diagnostic]]);
      }
    }
    if (run !== this.run) {
      return;
    }
    this.collection.clear();
    this.collection.set(entries);
  }
}
