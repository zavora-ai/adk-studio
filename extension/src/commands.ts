import * as nodePath from 'node:path';
import * as vscode from 'vscode';
import { DEFAULT_PROJECT_FILE, findingsSummary, isProjectFilePath, type ProjectRef } from './core/api';
import { BINARY_NAME } from './core/binary';
import { applyBuilderEvent, builderOutcome, emptyProgress } from './core/builderProgress';
import { credentialNameProblem, credentialVariable } from './core/credentials';
import { locatePath } from './core/jsonPath';
import { talkArgs, talkTerminalName } from './core/talk';
import { mcpConfigSnippet, type McpConfigFlavor } from './core/mcpConfig';
import { START_OPTIONS, validateProjectName, type StartOption } from './core/starts';
import { libraryPicks, type LibraryTemplate } from './core/library';
import { browserUrl } from './core/urls';
import { CANVAS_VIEW_TYPE, openCompareCanvas } from './canvas';
import { locateBinary, messageOf, PROVIDERS, type Host, type ProviderEnv } from './host';
import type { StudioNode } from './projectsView';
import { StudioError, type ReadyState, type SessionManager, type StudioSession } from './session';
import type { SetupChecks } from './setup';
import type { RoomViewProvider } from './room';

// The extension keeps the Marketplace ID and name of the earlier ADK Rust
// extension, so installs of that extension update to this one.
const WALKTHROUGH_ID = 'zavora-ai.adk-rust-extension#adkStudio.getStarted';

interface Target {
  session: StudioSession;
  uri: vscode.Uri;
  project: ProjectRef | undefined;
}

function isNode(value: unknown): value is StudioNode {
  return typeof value === 'object' && value !== null && 'kind' in value && 'session' in value;
}

function isProjectFile(uri: vscode.Uri): boolean {
  return uri.scheme === 'file' && nodePath.basename(uri.fsPath) === DEFAULT_PROJECT_FILE;
}

/** The project file in the active tab, whether it is shown as canvas or as text. */
function activeProjectUri(): vscode.Uri | undefined {
  const input = vscode.window.tabGroups.activeTabGroup.activeTab?.input;
  if ((input instanceof vscode.TabInputCustom || input instanceof vscode.TabInputText) && isProjectFile(input.uri)) {
    return input.uri;
  }
  const editor = vscode.window.activeTextEditor?.document.uri;
  return editor !== undefined && isProjectFile(editor) ? editor : undefined;
}

export function registerCommands(host: Host, manager: SessionManager, setup: SetupChecks, room: RoomViewProvider): vscode.Disposable[] {
  /** Tells the user why a server did not start and offers the next step. */
  const showStartError = async (error: unknown): Promise<void> => {
    const failure = error instanceof StudioError ? error : new StudioError('start-failed', messageOf(error));
    if (failure.code === 'cancelled') {
      return;
    }
    if (failure.code === 'untrusted') {
      const choice = await vscode.window.showWarningMessage(failure.message, 'Manage Workspace Trust');
      if (choice !== undefined) {
        void vscode.commands.executeCommand('workbench.trust.manage');
      }
      return;
    }
    if (failure.code === 'binary-missing') {
      const choice = await vscode.window.showErrorMessage(failure.message, 'Select Studio Binary', 'Open the Setup Guide');
      if (choice === 'Select Studio Binary') {
        void vscode.commands.executeCommand('adkStudio.selectBinary');
      } else if (choice !== undefined) {
        void vscode.commands.executeCommand('adkStudio.getStarted');
      }
      return;
    }
    const choice = await vscode.window.showErrorMessage(failure.message, 'Show Studio Log', 'Restart Studio Server');
    if (choice === 'Show Studio Log') {
      host.log.show();
    } else if (choice !== undefined) {
      void vscode.commands.executeCommand('adkStudio.restartServer');
    }
  };

  const ensureReady = async (session: StudioSession): Promise<ReadyState | undefined> => {
    try {
      if (session.state.kind === 'ready') {
        return session.state;
      }
      return await vscode.window.withProgress(
        { location: vscode.ProgressLocation.Window, title: 'Starting the Studio server...' },
        () => (session.state.kind === 'failed' ? session.restart() : session.start()),
      );
    } catch (error) {
      await showStartError(error);
      return undefined;
    }
  };

  const pickSession = async (placeHolder: string): Promise<StudioSession | undefined> => {
    const sessions = manager.workspaceSessions();
    if (sessions.length === 0) {
      const choice = await vscode.window.showInformationMessage(
        'ADK Studio works on a folder. Open the folder that holds, or will hold, your projects.',
        'Open Folder',
      );
      if (choice !== undefined) {
        void vscode.commands.executeCommand('vscode.openFolder');
      }
      return undefined;
    }
    if (sessions.length === 1) {
      return sessions[0];
    }
    const picked = await vscode.window.showQuickPick(
      sessions.map((session) => ({ label: session.name, description: session.root, session })),
      { placeHolder },
    );
    return picked?.session;
  };

  const sessionOf = async (arg: unknown, placeHolder: string): Promise<StudioSession | undefined> => {
    if (isNode(arg)) {
      return arg.session;
    }
    const uri = arg instanceof vscode.Uri ? arg : activeProjectUri();
    if (uri !== undefined) {
      const session = manager.forUri(uri);
      if (session !== undefined) {
        return session;
      }
    }
    return pickSession(placeHolder);
  };

  /** Works out which project a command is about: its argument, the active tab, or a pick. */
  const resolveTarget = async (arg: unknown, placeHolder: string): Promise<Target | undefined> => {
    if (isNode(arg)) {
      if (arg.kind === 'project' || arg.kind === 'finding') {
        return { session: arg.session, uri: vscode.Uri.file(arg.session.fileFor(arg.project)), project: arg.project };
      }
      if (arg.kind === 'problem') {
        return { session: arg.session, uri: vscode.Uri.file(arg.session.fileFor(arg.problem)), project: undefined };
      }
    }
    const uri = arg instanceof vscode.Uri && isProjectFile(arg) ? arg : activeProjectUri();
    if (uri !== undefined) {
      const session = manager.forUri(uri) ?? manager.acquire(uri).session;
      return { session, uri, project: session.projectAt(uri.fsPath) };
    }

    const sessions = isNode(arg) ? [arg.session] : manager.workspaceSessions();
    if (sessions.length === 0) {
      await pickSession(placeHolder);
      return undefined;
    }
    const items: (vscode.QuickPickItem & { target: Target })[] = [];
    for (const session of sessions) {
      if ((await ensureReady(session)) === undefined) {
        continue;
      }
      if (session.snapshot.workspace === undefined) {
        await session.refresh();
      }
      for (const project of session.snapshot.workspace?.projects ?? []) {
        const check = session.snapshot.checks.get(project.id);
        items.push({
          label: project.name,
          description: sessions.length > 1 ? `${session.name}/${project.path}` : project.path,
          detail: check !== undefined ? findingsSummary(check.errors, check.warnings) : undefined,
          target: { session, uri: vscode.Uri.file(session.fileFor(project)), project },
        });
      }
    }
    if (items.length === 0) {
      if (sessions.some((session) => session.state.kind === 'ready')) {
        const choice = await vscode.window.showInformationMessage(
          'There are no ADK Studio projects in this workspace yet.',
          'New Project',
        );
        if (choice !== undefined) {
          void vscode.commands.executeCommand('adkStudio.newProject');
        }
      }
      return undefined;
    }
    if (items.length === 1) {
      return items[0]?.target;
    }
    return (await vscode.window.showQuickPick(items, { placeHolder, matchOnDescription: true }))?.target;
  };

  const newProject = async (arg: unknown): Promise<void> => {
    const session = isNode(arg) ? arg.session : await pickSession('Create the project in which folder?');
    if (session === undefined) {
      return;
    }
    const picked = await vscode.window.showQuickPick(
      START_OPTIONS.map((option): vscode.QuickPickItem & { option: StartOption } => ({
        label: option.label,
        description: option.note,
        detail: option.detail,
        option,
      })),
      { title: 'New ADK Studio Project', placeHolder: 'How do you want to start?', matchOnDetail: true },
    );
    if (picked === undefined) {
      return;
    }
    const { option } = picked;

    let template: LibraryTemplate | undefined;
    if (option.id === 'template') {
      if ((await ensureReady(session)) === undefined) {
        return;
      }
      template = await pickLibraryTemplate(session, 'New Project from the Agent Library');
      if (template === undefined) {
        return;
      }
    }

    const name = await vscode.window.showInputBox({
      title: `New Project: ${template?.name ?? option.label}`,
      prompt: 'Project name',
      placeHolder: template?.name ?? 'Support assistant',
      value: template?.name,
      validateInput: validateProjectName,
      ignoreFocusOut: true,
    });
    if (name === undefined) {
      return;
    }
    let brief: string | undefined;
    if (option.id === 'describe') {
      brief = await vscode.window.showInputBox({
        title: `New Project: ${option.label}`,
        prompt: 'Describe the result you need. Studio creates a plan, work, review flow from it.',
        placeHolder: 'Prepare and review a customer launch plan',
        validateInput: (value) => (value.trim() === '' ? 'Describe what the workflow should produce.' : undefined),
        ignoreFocusOut: true,
      });
      if (brief === undefined) {
        return;
      }
    }
    if ((await ensureReady(session)) === undefined) {
      return;
    }
    try {
      const id = await vscode.window.withProgress(
        { location: vscode.ProgressLocation.Notification, title: `Creating "${name.trim()}"...` },
        () => session.createProject(template !== undefined
          ? { name, template: 'library', library: template.id }
          : { name, template: option.id as Exclude<StartOption['id'], 'template'>, brief }),
      );
      let project = session.project(id);
      if (project === undefined) {
        // The listing can trail the write by a moment.
        await new Promise((resolve) => setTimeout(resolve, 500));
        await session.refresh();
        project = session.project(id);
      }
      if (project === undefined) {
        void vscode.window.showInformationMessage(
          `Created "${name.trim()}". It will appear in the ADK Studio view once Studio has listed it.`,
        );
        return;
      }
      await vscode.commands.executeCommand('vscode.openWith', vscode.Uri.file(session.fileFor(project)), CANVAS_VIEW_TYPE);
    } catch (error) {
      void vscode.window.showErrorMessage(`Could not create the project: ${messageOf(error)}`);
    }
  };

  /** Choose a template from the agent library: one searchable list,
   *  grouped by category. */
  const pickLibraryTemplate = async (session: StudioSession, title: string): Promise<LibraryTemplate | undefined> => {
    let listing;
    try {
      listing = await session.library();
    } catch (error) {
      void vscode.window.showErrorMessage(`Could not load the agent library: ${messageOf(error)}`);
      return undefined;
    }
    type Item = vscode.QuickPickItem & { template?: LibraryTemplate };
    const items: Item[] = libraryPicks(listing).map((row) => (row.kind === 'separator'
      ? { label: row.label, kind: vscode.QuickPickItemKind.Separator }
      : { label: row.label, description: row.description, detail: row.detail, template: row.template }));
    const picked = await vscode.window.showQuickPick(items, {
      title,
      placeHolder: `Search ${listing.templates.length} templates: support, blog post, research, code review...`,
      matchOnDescription: true,
      matchOnDetail: true,
    });
    return picked?.template;
  };

  /** Add a library template's agents to an existing project. */
  const addFromLibrary = async (arg: unknown): Promise<void> => {
    const target = await resolveTarget(arg, 'Add agents to which project?');
    if (target === undefined) {
      return;
    }
    if (target.project === undefined) {
      void vscode.window.showWarningMessage('Studio has not loaded this project file, so agents cannot be added to it.');
      return;
    }
    const { session, project, uri } = target;
    const template = await pickLibraryTemplate(session, `Add Agents to ${project.name}`);
    if (template === undefined) {
      return;
    }
    try {
      const added = await vscode.window.withProgress(
        { location: vscode.ProgressLocation.Notification, title: `Adding ${template.name} to ${project.name}...` },
        () => session.addLibraryTemplate(project.id, template.id),
      );
      const choice = await vscode.window.showInformationMessage(
        `Added ${template.name} (${added.agents} agent${added.agents === 1 ? '' : 's'}) to ${project.name}. Talk to them through "${added.entrypoint}".`,
        'Open Canvas',
        'Talk in Sidebar',
      );
      if (choice === 'Open Canvas') {
        await vscode.commands.executeCommand('vscode.openWith', uri, CANVAS_VIEW_TYPE);
      } else if (choice === 'Talk in Sidebar') {
        await room.show(session, project.id);
      }
    } catch (error) {
      void vscode.window.showErrorMessage(`Could not add ${template.name}: ${messageOf(error)}`);
    }
  };

  const openCanvas = async (arg: unknown): Promise<void> => {
    const target = await resolveTarget(arg, 'Open the canvas of which project?');
    if (target !== undefined) {
      await vscode.commands.executeCommand('vscode.openWith', target.uri, CANVAS_VIEW_TYPE);
    }
  };

  /** From an editor title, the Explorer or a Source Control change: the
   *  project's canvas showing what changed since the last commit. */
  const compareWithLastCommit = async (arg: unknown): Promise<void> => {
    // A Source Control entry passes its resource state; the git side of a
    // comparison passes a git: URI with the same path as the file on disk.
    const resource = arg !== null && typeof arg === 'object' && 'resourceUri' in arg
      ? (arg as { resourceUri: unknown }).resourceUri
      : arg;
    const uri = resource instanceof vscode.Uri && resource.scheme !== 'file' && isProjectFilePath(resource.fsPath)
      ? vscode.Uri.file(resource.fsPath)
      : resource;
    const target = await resolveTarget(uri, 'Compare which project with its last commit?');
    if (target !== undefined) {
      await openCompareCanvas(host, manager, target.uri);
    }
  };

  const openAsText = async (arg: unknown): Promise<void> => {
    const target = await resolveTarget(arg, 'Open which project as text?');
    if (target !== undefined) {
      await vscode.commands.executeCommand('vscode.openWith', target.uri, 'default');
    }
  };

  const revealFinding = async (arg: unknown): Promise<void> => {
    if (!isNode(arg) || arg.kind !== 'finding') {
      return;
    }
    const uri = vscode.Uri.file(arg.session.fileFor(arg.project));
    try {
      const document = await vscode.workspace.openTextDocument(uri);
      const { range } = locatePath(document.getText(), arg.finding.path);
      await vscode.window.showTextDocument(document, {
        selection: new vscode.Range(range.start.line, range.start.character, range.end.line, range.end.character),
        preview: true,
      });
    } catch (error) {
      void vscode.window.showErrorMessage(`Could not open ${uri.fsPath}: ${messageOf(error)}`);
    }
  };

  /** Quick fix on a finding: hand it to the builder, which edits the project file. */
  const fixWithBuilder = async (arg: unknown, code?: unknown, message?: unknown): Promise<void> => {
    const target = await resolveTarget(arg, 'Fix a finding in which project?');
    if (target === undefined) {
      return;
    }
    if (target.project === undefined) {
      void vscode.window.showWarningMessage('Studio has not loaded this project file, so the builder cannot edit it.');
      return;
    }
    const what = typeof code === 'string' && typeof message === 'string'
      ? `Fix this finding and nothing else: ${code}: ${message}`
      : 'Fix the findings in this project.';
    const { session, project, uri } = target;
    let sessionId: string;
    try {
      sessionId = await session.askBuilder(project.id, what);
    } catch (error) {
      void vscode.window.showErrorMessage(`The builder did not start: ${messageOf(error)}`);
      return;
    }
    // Stay with the builder until it is done: a fix that is started and never
    // heard of again leaves the person checking the file to find out.
    let progress = emptyProgress;
    await vscode.window.withProgress(
      {
        location: vscode.ProgressLocation.Notification,
        title: `Builder · ${project.name}`,
        cancellable: true,
      },
      async (report, token) => {
        const abort = new AbortController();
        token.onCancellationRequested(() => {
          void session.stopBuilder(sessionId);
          // Give the server a moment to report the stop, then let go.
          setTimeout(() => abort.abort(), 3000);
        });
        report.report({ message: progress.step });
        try {
          await session.followBuilder(sessionId, abort.signal, (data) => {
            const next = applyBuilderEvent(progress, data);
            if (next.step !== progress.step) {
              report.report({ message: next.step });
            }
            progress = next;
            return progress.end !== undefined;
          });
        } catch (error) {
          if (!abort.signal.aborted) {
            progress = { ...progress, end: 'failed', failure: messageOf(error) };
          }
        }
        if (progress.end === undefined) {
          progress = { ...progress, end: token.isCancellationRequested ? 'stopped' : 'failed', ...(token.isCancellationRequested ? {} : { failure: 'the connection to Studio closed before the builder finished' }) };
        }
      },
    );
    const outcome = builderOutcome(progress, project.name);
    if (outcome.kind === 'failed') {
      const choice = await vscode.window.showErrorMessage(outcome.message, 'Show Studio Log');
      if (choice !== undefined) {
        host.log.show();
      }
      return;
    }
    const choice = outcome.kind === 'changed'
      ? await vscode.window.showInformationMessage(outcome.message, 'Review on Canvas')
      : await vscode.window.showWarningMessage(outcome.message, 'Open Canvas');
    if (choice !== undefined) {
      await vscode.commands.executeCommand('vscode.openWith', uri, CANVAS_VIEW_TYPE);
    }
  };

  /** The agent sidebar, on the active project or the first one. */
  const openRoom = async (): Promise<void> => {
    const session = manager.workspaceSessions()[0];
    if (session === undefined) {
      await vscode.commands.executeCommand('adkStudio.room.focus');
      return;
    }
    await room.show(session, undefined);
  };

  /** The agent sidebar on one project, from its row or the Command Palette. */
  const talkInSidebar = async (arg: unknown): Promise<void> => {
    const target = await resolveTarget(arg, 'Talk to which project\'s agents?');
    if (target === undefined) {
      return;
    }
    await room.show(target.session, target.project?.id);
  };

  /** A conversation with the project's agent in an editor terminal: the same
   *  run as the canvas's Console, typed where a developer already is. */
  const talkToAgent = async (arg: unknown): Promise<void> => {
    if (!vscode.workspace.isTrusted) {
      void vscode.window.showWarningMessage('Talking to an agent runs it, so it needs a trusted workspace.');
      return;
    }
    const target = await resolveTarget(arg, 'Talk to which project\'s agent?');
    if (target === undefined) {
      return;
    }
    const { session, project } = target;
    if (project === undefined) {
      void vscode.window.showWarningMessage('Studio has not loaded this project file, so its agent cannot run yet.');
      return;
    }
    const binary = locateBinary(host, session.root);
    if (!binary.ok) {
      const choice = await vscode.window.showErrorMessage(binary.message, 'Select Studio Binary');
      if (choice !== undefined) {
        await vscode.commands.executeCommand('adkStudio.selectBinary');
      }
      return;
    }
    const env = { ...(await host.toolCredentials.environment()), ...(await host.keys.environment()) };
    const terminal = vscode.window.createTerminal({
      name: talkTerminalName(project.name),
      shellPath: binary.path,
      shellArgs: talkArgs(session.root, project.path),
      cwd: session.root,
      env,
      iconPath: new vscode.ThemeIcon('comment-discussion'),
      isTransient: true,
    });
    terminal.show();
  };

  const checkProject = async (arg: unknown): Promise<void> => {
    const target = await resolveTarget(arg, 'Check which project?');
    if (target === undefined) {
      return;
    }
    const { session, uri } = target;
    if ((await ensureReady(session)) === undefined) {
      return;
    }
    await vscode.window.withProgress(
      { location: vscode.ProgressLocation.Window, title: 'Checking the project...' },
      () => session.refresh(),
    );
    const project = session.projectAt(uri.fsPath) ?? (target.project !== undefined ? session.project(target.project.id) : undefined);
    if (project === undefined) {
      const refused = session.problemAt(uri.fsPath);
      const choice = await vscode.window.showErrorMessage(
        refused !== undefined
          ? `Studio could not load this file: ${refused.message}`
          : 'Studio does not list this file as a project. It must be a studio.project.json inside the workspace folder.',
        'Open as Text',
      );
      if (choice !== undefined) {
        await vscode.commands.executeCommand('vscode.openWith', uri, 'default');
      }
      return;
    }
    const check = session.snapshot.checks.get(project.id);
    if (check === undefined) {
      void vscode.window.showWarningMessage(
        session.snapshot.checkUnavailable
          ? 'This adk-studio build does not provide the project check. Update it with "cargo install adk-studio --force".'
          : `Studio could not check "${project.name}". The log has the details.`,
        'Show Studio Log',
      ).then((choice) => {
        if (choice !== undefined) {
          host.log.show();
        }
      });
      return;
    }
    if (check.findings.length === 0) {
      void vscode.window.showInformationMessage(`"${project.name}" (revision ${project.revision}) has no findings.`);
      return;
    }
    const show = check.errors > 0 ? vscode.window.showErrorMessage : vscode.window.showWarningMessage;
    const choice = await show(
      `"${project.name}" (revision ${project.revision}) has ${findingsSummary(check.errors, check.warnings)}.`,
      'Show Problems',
    );
    if (choice !== undefined) {
      void vscode.commands.executeCommand('workbench.actions.view.problems');
    }
  };

  const restartServer = async (): Promise<void> => {
    const sessions = manager.all();
    if (sessions.length === 0) {
      void vscode.window.showInformationMessage('There is no Studio server to restart: no folder is open.');
      return;
    }
    const results = await vscode.window.withProgress(
      { location: vscode.ProgressLocation.Notification, title: 'Restarting the Studio server...' },
      () => Promise.allSettled(sessions.map((session) => session.restart())),
    );
    const failure = results.find((result): result is PromiseRejectedResult => result.status === 'rejected');
    if (failure !== undefined) {
      await showStartError(failure.reason);
    } else {
      void vscode.window.setStatusBarMessage('ADK Studio: server restarted', 4000);
    }
  };

  const openInBrowser = async (arg: unknown): Promise<void> => {
    const session = await sessionOf(arg, 'Open the Studio of which folder?');
    if (session === undefined) {
      return;
    }
    const ready = await ensureReady(session);
    if (ready === undefined) {
      return;
    }
    let projectId: string | undefined;
    if (isNode(arg) && (arg.kind === 'project' || arg.kind === 'finding')) {
      projectId = arg.project.id;
    } else {
      const uri = arg instanceof vscode.Uri ? arg : activeProjectUri();
      projectId = uri !== undefined ? session.projectAt(uri.fsPath)?.id : undefined;
    }
    const opened = await vscode.env.openExternal(vscode.Uri.parse(browserUrl(ready.externalUrl, projectId), true));
    if (!opened) {
      void vscode.window.showWarningMessage(`Could not open a browser. The Studio address is ${ready.externalUrl}`);
    }
  };

  const setProviderKey = async (): Promise<void> => {
    const items = await Promise.all(
      PROVIDERS.map(async (provider) => {
        const stored = (await host.keys.get(provider.env)) !== undefined;
        const inherited = !stored && (process.env[provider.env] ?? '') !== '';
        return {
          label: provider.label,
          description: provider.env,
          detail: stored ? 'A key is stored' : inherited ? 'Set in the environment VS Code started from' : 'Not set',
          env: provider.env as ProviderEnv,
          stored,
        };
      }),
    );
    const picked = await vscode.window.showQuickPick(items, {
      title: 'Set Provider Key',
      placeHolder: 'Keys are kept in VS Code secret storage and passed to the Studio server as environment variables',
    });
    if (picked === undefined) {
      return;
    }
    if (picked.stored) {
      const action = await vscode.window.showQuickPick(
        [
          { label: 'Replace the key', remove: false },
          { label: 'Remove the key', remove: true },
        ],
        { title: `${picked.label} key` },
      );
      if (action === undefined) {
        return;
      }
      if (action.remove) {
        await host.keys.remove(picked.env);
        await manager.restartActive();
        void vscode.window.showInformationMessage(`Removed the ${picked.label} key.`);
        return;
      }
    }
    const value = await vscode.window.showInputBox({
      title: `${picked.label} key`,
      prompt: `Paste the key. It is passed to the Studio server as ${picked.env} and is never written to a file.`,
      password: true,
      ignoreFocusOut: true,
      validateInput: (input) => (input.trim() === '' ? 'Paste a key, or press Escape to cancel.' : undefined),
    });
    if (value === undefined) {
      return;
    }
    await host.keys.set(picked.env, value.trim());
    await manager.restartActive();
    void vscode.window.showInformationMessage(
      `Saved the ${picked.label} key. Running Studio servers were restarted so they use it.`,
    );
  };

  const selectBinary = async (): Promise<void> => {
    const picked = await vscode.window.showOpenDialog({
      title: 'Select the adk-studio binary',
      openLabel: 'Use This Binary',
      canSelectFiles: true,
      canSelectFolders: false,
      canSelectMany: false,
    });
    const file = picked?.[0];
    if (file === undefined) {
      return;
    }
    if (!nodePath.basename(file.fsPath).toLowerCase().startsWith(BINARY_NAME)) {
      const choice = await vscode.window.showWarningMessage(
        `"${nodePath.basename(file.fsPath)}" does not look like the adk-studio binary. Use it anyway?`,
        { modal: true },
        'Use It',
      );
      if (choice === undefined) {
        return;
      }
    }
    // The configuration listener restarts the servers with the new binary.
    await vscode.workspace
      .getConfiguration('adkStudio')
      .update('binaryPath', file.fsPath, vscode.ConfigurationTarget.Global);
    void vscode.window.showInformationMessage(`ADK Studio now uses ${file.fsPath}.`);
  };

  const setToolCredential = async (): Promise<void> => {
    const names = host.toolCredentials.names();
    type Pick = vscode.QuickPickItem & { name?: string };
    const picked = await vscode.window.showQuickPick<Pick>(
      [
        ...names.map((name) => ({ label: name, description: 'stored', name })),
        { label: '$(add) Add a credential...', detail: 'For a tool server that needs a token or key, such as GITHUB_TOKEN.' },
      ],
      {
        title: 'Set Tool Server Credential',
        placeHolder: 'Kept in VS Code secret storage and passed to tool servers as environment variables',
      },
    );
    if (picked === undefined) {
      return;
    }
    let name = picked.name;
    if (name !== undefined) {
      const action = await vscode.window.showQuickPick(
        [
          { label: 'Replace the value', remove: false },
          { label: 'Remove the credential', remove: true },
        ],
        { title: name },
      );
      if (action === undefined) {
        return;
      }
      if (action.remove) {
        await host.toolCredentials.remove(name);
        await manager.restartActive();
        void vscode.window.showInformationMessage(`Removed ${name}.`);
        return;
      }
    } else {
      const typed = await vscode.window.showInputBox({
        title: 'Credential name',
        prompt: 'The slot the tool server names in the project, or its environment variable. "github_token" and "GITHUB_TOKEN" are the same.',
        placeHolder: 'GITHUB_TOKEN',
        ignoreFocusOut: true,
        validateInput: credentialNameProblem,
      });
      if (typed === undefined) {
        return;
      }
      name = credentialVariable(typed);
    }
    const value = await vscode.window.showInputBox({
      title: name,
      prompt: `Paste the value. It reaches tool servers as ${name} and is never written to a file.`,
      password: true,
      ignoreFocusOut: true,
      validateInput: (input) => (input.trim() === '' ? 'Paste a value, or press Escape to cancel.' : undefined),
    });
    if (value === undefined) {
      return;
    }
    await host.toolCredentials.set(name, value.trim());
    await manager.restartActive();
    void vscode.window.showInformationMessage(
      `Saved ${name}. Running Studio servers were restarted so tool servers get it.`,
    );
  };

  const copyMcpConfig = async (): Promise<void> => {
    const folders = (vscode.workspace.workspaceFolders ?? []).filter((folder) => folder.uri.scheme === 'file');
    if (folders.length === 0) {
      void vscode.window.showInformationMessage(
        'Open the folder that holds your projects first: the MCP server is started for a specific folder.',
      );
      return;
    }
    const picked = await vscode.window.showQuickPick(
      [
        {
          label: 'VS Code',
          description: '.vscode/mcp.json',
          detail: 'A "servers" entry with type "stdio".',
          flavor: 'vscode' as McpConfigFlavor,
        },
        {
          label: 'Cursor, Windsurf, Kiro, Claude Code and others',
          description: 'mcpServers',
          detail: 'An "mcpServers" entry, for example for .cursor/mcp.json or .mcp.json.',
          flavor: 'mcpServers' as McpConfigFlavor,
        },
      ],
      { title: 'Copy MCP Configuration', placeHolder: 'Which format does your coding agent read?' },
    );
    if (picked === undefined) {
      return;
    }
    const binary = locateBinary(host, folders[0]?.uri.fsPath);
    const snippet = mcpConfigSnippet(
      picked.flavor,
      binary.ok ? binary.path : BINARY_NAME,
      folders.map((folder) => ({ name: folder.name, dir: folder.uri.fsPath })),
    );
    await vscode.env.clipboard.writeText(snippet);
    void vscode.window.showInformationMessage(
      binary.ok
        ? 'Copied the MCP configuration. Paste it into your coding agent\'s MCP settings file.'
        : 'Copied the MCP configuration. The adk-studio binary was not found, so it uses the bare command name; ' +
            'install adk-studio before the agent starts it.',
    );
  };

  const refresh = async (): Promise<void> => {
    await Promise.all(
      manager.all().map(async (session) => {
        if (session.state.kind === 'ready') {
          await session.refresh();
        } else if (session.state.kind !== 'starting' && vscode.workspace.isTrusted) {
          await session.restart().catch(() => undefined);
        }
      }),
    );
    await setup.refresh();
  };

  const commands: [string, (arg?: unknown) => unknown][] = [
    ['adkStudio.newProject', newProject],
    ['adkStudio.addFromLibrary', addFromLibrary],
    ['adkStudio.openCanvas', openCanvas],
    ['adkStudio.compareWithLastCommit', compareWithLastCommit],
    ['adkStudio.openAsText', openAsText],
    ['adkStudio.checkProject', checkProject],
    ['adkStudio.restartServer', restartServer],
    ['adkStudio.showLog', () => host.log.show()],
    ['adkStudio.setProviderKey', setProviderKey],
    ['adkStudio.talkToAgent', talkToAgent],
    ['adkStudio.openRoom', openRoom],
    ['adkStudio.talkInSidebar', talkInSidebar],
    ['adkStudio.setToolCredential', setToolCredential],
    ['adkStudio.openInBrowser', openInBrowser],
    ['adkStudio.selectBinary', selectBinary],
    ['adkStudio.copyMcpConfig', copyMcpConfig],
    ['adkStudio.checkSetup', () => setup.report()],
    ['adkStudio.refresh', refresh],
    ['adkStudio.getStarted', () => vscode.commands.executeCommand('workbench.action.openWalkthrough', WALKTHROUGH_ID, false)],
    ['adkStudio.revealFinding', revealFinding],
    ['adkStudio.fixWithBuilder', fixWithBuilder],
  ];
  return commands.map(([id, handler]) => vscode.commands.registerCommand(id, handler));
}
