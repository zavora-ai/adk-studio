import * as fs from 'node:fs/promises';
import * as vscode from 'vscode';
import { locatePath } from './core/jsonPath';
import { failureText, readReport, readSuites } from './core/testModel';
import { messageOf } from './host';
import { samePath, type SessionManager, type StudioSession } from './session';

async function textOf(fsPath: string): Promise<string> {
  const open = vscode.workspace.textDocuments.find(
    (document) => document.uri.scheme === 'file' && samePath(document.uri.fsPath, fsPath),
  );
  if (open !== undefined) {
    return open.getText();
  }
  return fs.readFile(fsPath, 'utf8').catch(() => '');
}

interface ProjectItem {
  session: StudioSession;
  projectId: string;
}

/**
 * A project's tests in the editor's Testing view.
 *
 * The tree is read from the project file (project > suite > case), so it is
 * there before anything runs and each case opens where it is written. Running
 * goes to the Studio server, which replays the scripted replies: no provider
 * key and no cost, the same run as the Tests tab and `adk-studio test`.
 */
export class StudioTests implements vscode.Disposable {
  private readonly controller = vscode.tests.createTestController('adkStudio.tests', 'ADK Studio');
  private readonly subscriptions: vscode.Disposable[] = [];
  private readonly projects = new Map<string, ProjectItem>();
  private pass = 0;

  constructor(private readonly manager: SessionManager) {
    this.controller.createRunProfile(
      'Run with scripted replies',
      vscode.TestRunProfileKind.Run,
      (request, token) => this.run(request, token),
      true,
    );
    this.controller.refreshHandler = () => this.update();
    this.subscriptions.push(
      manager.onDidChange(() => void this.update()),
      vscode.workspace.onDidSaveTextDocument(() => void this.update()),
    );
  }

  dispose(): void {
    for (const subscription of this.subscriptions) {
      subscription.dispose();
    }
    this.controller.dispose();
  }

  /** Rebuild the tree from the project files the servers list. */
  async update(): Promise<void> {
    const pass = ++this.pass;
    const roots: vscode.TestItem[] = [];
    const projects = new Map<string, ProjectItem>();
    for (const session of this.manager.all()) {
      const workspace = session.snapshot.workspace;
      if (session.state.kind !== 'ready' || workspace === undefined) {
        continue;
      }
      for (const project of workspace.projects) {
        const file = session.fileFor(project);
        const uri = vscode.Uri.file(file);
        const text = await textOf(file);
        const suites = readSuites(text);
        if (suites.length === 0) {
          continue;
        }
        const range = (path: string): vscode.Range => {
          const located = locatePath(text, path).range;
          return new vscode.Range(located.start.line, located.start.character, located.end.line, located.end.character);
        };
        const root = this.controller.createTestItem(`project:${project.id}`, project.name, uri);
        projects.set(root.id, { session, projectId: project.id });
        for (const suite of suites) {
          const suiteItem = this.controller.createTestItem(`suite:${project.id}:${suite.id}`, suite.name, uri);
          suiteItem.range = range(suite.path);
          for (const entry of suite.cases) {
            const caseItem = this.controller.createTestItem(`case:${project.id}:${entry.id}`, entry.name, uri);
            caseItem.range = range(entry.path);
            suiteItem.children.add(caseItem);
          }
          root.children.add(suiteItem);
        }
        roots.push(root);
      }
    }
    if (pass !== this.pass) {
      return;
    }
    this.projects.clear();
    for (const [id, project] of projects) {
      this.projects.set(id, project);
    }
    this.controller.items.replace(roots);
  }

  /** The project root an item belongs to. */
  private rootOf(item: vscode.TestItem): vscode.TestItem {
    let current = item;
    while (current.parent !== undefined) {
      current = current.parent;
    }
    return current;
  }

  private async run(request: vscode.TestRunRequest, token: vscode.CancellationToken): Promise<void> {
    const run = this.controller.createTestRun(request);
    const wanted: vscode.TestItem[] = [];
    if (request.include !== undefined) {
      wanted.push(...request.include);
    } else {
      this.controller.items.forEach((item) => wanted.push(item));
    }
    const excluded = new Set((request.exclude ?? []).map((item) => item.id));

    // The server runs a project's tests together, so group what was asked for by project.
    const byRoot = new Map<vscode.TestItem, Set<string> | 'all'>();
    const collectCases = (item: vscode.TestItem, into: Set<string>): void => {
      if (excluded.has(item.id)) {
        return;
      }
      if (item.id.startsWith('case:')) {
        into.add(item.id);
      }
      item.children.forEach((child) => collectCases(child, into));
    };
    for (const item of wanted) {
      const root = this.rootOf(item);
      if (item === root && excluded.size === 0) {
        byRoot.set(root, 'all');
        continue;
      }
      const existing = byRoot.get(root);
      if (existing === 'all') {
        continue;
      }
      const cases = existing ?? new Set<string>();
      collectCases(item, cases);
      byRoot.set(root, cases);
    }

    try {
      for (const [root, selection] of byRoot) {
        if (token.isCancellationRequested) {
          break;
        }
        const project = this.projects.get(root.id);
        const cases: vscode.TestItem[] = [];
        const suites: vscode.TestItem[] = [];
        root.children.forEach((suite) => {
          suites.push(suite);
          suite.children.forEach((item) => {
            if (selection === 'all' || selection.has(item.id)) {
              cases.push(item);
            }
          });
        });
        for (const item of cases) {
          run.started(item);
        }
        if (project === undefined) {
          for (const item of cases) {
            run.errored(item, new vscode.TestMessage('Studio no longer lists this project. Refresh the tests.'));
          }
          continue;
        }
        run.appendOutput(`Running the tests of ${root.label}. The first run builds the project.\r\n`);
        let results;
        try {
          results = readReport(await project.session.runTests(project.projectId));
        } catch (error) {
          for (const item of cases) {
            run.errored(item, new vscode.TestMessage(`The tests could not be run: ${messageOf(error)}`));
          }
          continue;
        }
        for (const suite of suites) {
          const error = results.suiteErrors.get(suite.id.split(':')[2] ?? '');
          if (error !== undefined) {
            run.appendOutput(`${suite.label}: ${error}\r\n`);
          }
        }
        for (const item of cases) {
          const result = results.cases.get(item.id.split(':')[2] ?? '');
          const suiteError = item.parent !== undefined
            ? results.suiteErrors.get(item.parent.id.split(':')[2] ?? '')
            : undefined;
          if (result === undefined) {
            if (suiteError !== undefined) {
              run.errored(item, new vscode.TestMessage(suiteError));
            } else {
              run.skipped(item);
            }
            continue;
          }
          if (result.outcome === 'passed') {
            run.passed(item, result.durationMs);
          } else if (result.outcome === 'failed') {
            const message = new vscode.TestMessage(failureText(result));
            if (item.uri !== undefined && item.range !== undefined) {
              message.location = new vscode.Location(item.uri, item.range);
            }
            run.failed(item, message, result.durationMs);
          } else {
            run.appendOutput(`${item.label}: not run. ${result.reasons.join(' ')}\r\n`);
            run.skipped(item);
          }
        }
      }
    } finally {
      run.end();
    }
  }
}
