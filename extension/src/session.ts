import { spawn, type ChildProcess } from 'node:child_process';
import * as nodePath from 'node:path';
import * as vscode from 'vscode';
import {
  projectFileRelativePath,
  readChange,
  readCheck,
  readCreatedProjectId,
  readErrorMessage,
  readWorkspace,
  type CheckResult,
  type ProjectRef,
  type WorkspaceListing,
  type WorkspaceProblem,
} from './core/api';
import { isLegacyStudioLine, LineSplitter, parseReadyLine, stripAnsi, versionAtLeast, type ReadyInfo } from './core/readyLine';
import { backoffDelay, SseParser } from './core/sse';
import { newProjectBody, type NewProjectRequest } from './core/starts';
import { readLibrary, type LibraryListing } from './core/library';
import { apiUrl, hostnameOf, isLoopbackHost, mergeAllowedHosts, projectCheckRoute } from './core/urls';
import { locateBinary, messageOf, startupTimeoutMs, type Host } from './host';

export type StudioErrorCode = 'untrusted' | 'binary-missing' | 'start-failed' | 'cancelled' | 'request-failed';

export class StudioError extends Error {
  constructor(
    readonly code: StudioErrorCode,
    message: string,
    /** Extra text for the log or an error page, such as the last stderr lines. */
    readonly detail?: string,
  ) {
    super(message);
    this.name = 'StudioError';
  }
}

export interface ReadyState {
  kind: 'ready';
  info: ReadyInfo;
  /** The server URL as the user's browser (and so a webview) reaches it. */
  externalUrl: string;
  binary: string;
}

export type SessionState =
  | { kind: 'idle' }
  | { kind: 'untrusted' }
  | { kind: 'starting'; message: string }
  | ReadyState
  | { kind: 'failed'; error: StudioError };

/** What the server last told us about the workspace. */
export interface Snapshot {
  workspace: WorkspaceListing | undefined;
  /** Check results by project id; a project is absent when its check could not be read. */
  checks: ReadonlyMap<string, CheckResult>;
  /** True when the server has projects but no check route (an older binary). */
  checkUnavailable: boolean;
}

const EMPTY: Snapshot = { workspace: undefined, checks: new Map(), checkUnavailable: false };
const UNTRUSTED_MESSAGE =
  'This workspace is in Restricted Mode. ADK Studio does not start its server until you trust the workspace.';
const MAX_CRASH_RESTARTS = 5;
const STABLE_AFTER_MS = 60_000;
const REQUIRED_MAJOR = 3;
/** How to get ADK Studio 3 in place of an older binary. */
const INSTALL_ADVICE =
  'Update it with "cargo install adk-studio", or set adkStudio.binaryPath to a 3.x binary.';

interface Launched {
  child: ChildProcess;
  info: ReadyInfo;
  exited: Promise<string>;
}

function describeExit(code: number | null, signal: NodeJS.Signals | null): string {
  if (signal !== null) {
    return `was stopped by signal ${signal}`;
  }
  return `exited with code ${code ?? 'unknown'}`;
}

function terminate(child: ChildProcess): Promise<void> {
  return new Promise((resolve) => {
    if (child.exitCode !== null || child.signalCode !== null) {
      resolve();
      return;
    }
    const force = setTimeout(() => {
      child.kill('SIGKILL');
    }, 2500);
    force.unref();
    child.once('exit', () => {
      clearTimeout(force);
      resolve();
    });
    child.kill();
  });
}

/** One Studio server over one folder, plus what it reports about that folder. */
export class StudioSession implements vscode.Disposable {
  private current: SessionState = { kind: 'idle' };
  private data: Snapshot = EMPTY;
  private generation = 0;
  private startPromise: Promise<ReadyState> | undefined;
  private child: ChildProcess | undefined;
  private readonly children = new Set<ChildProcess>();
  private readonly extraHosts = new Set<string>();
  private pinnedPort: number | undefined;
  private crashCount = 0;
  private readySince = 0;
  private restartTimer: NodeJS.Timeout | undefined;
  private refreshTimer: NodeJS.Timeout | undefined;
  private refreshChain: Promise<void> = Promise.resolve();
  private events: AbortController | undefined;
  private disposed = false;
  private loggedCheckUnavailable = false;

  private readonly stateEmitter = new vscode.EventEmitter<SessionState>();
  private readonly snapshotEmitter = new vscode.EventEmitter<Snapshot>();
  readonly onDidChangeState = this.stateEmitter.event;
  readonly onDidChangeSnapshot = this.snapshotEmitter.event;

  constructor(
    private readonly host: Host,
    /** Absolute path of the folder the server runs over. */
    readonly root: string,
    readonly name: string,
    /** False for a folder opened only because a project file outside the workspace was opened. */
    readonly isWorkspaceFolder: boolean,
  ) {}

  get state(): SessionState {
    return this.current;
  }

  get snapshot(): Snapshot {
    return this.data;
  }

  private setState(state: SessionState): void {
    this.current = state;
    this.stateEmitter.fire(state);
  }

  private setSnapshot(snapshot: Snapshot): void {
    this.data = snapshot;
    this.snapshotEmitter.fire(snapshot);
  }

  private tag(message: string): string {
    return `[${this.name}] ${message}`;
  }

  // ---- lifecycle ---------------------------------------------------------

  /** Starts the server if it is not running. Concurrent callers share one start. */
  start(): Promise<ReadyState> {
    if (this.current.kind === 'ready') {
      return Promise.resolve(this.current);
    }
    if (this.startPromise !== undefined) {
      return this.startPromise;
    }
    if (this.disposed) {
      return Promise.reject(new StudioError('cancelled', 'ADK Studio is shutting down.'));
    }
    if (this.restartTimer !== undefined) {
      clearTimeout(this.restartTimer);
      this.restartTimer = undefined;
    }
    const generation = ++this.generation;
    const promise: Promise<ReadyState> = this.doStart(generation)
      .catch((error: unknown) => {
        const failure =
          error instanceof StudioError ? error : new StudioError('start-failed', messageOf(error));
        if (generation === this.generation && failure.code !== 'cancelled') {
          if (failure.code === 'untrusted') {
            this.setState({ kind: 'untrusted' });
          } else {
            this.host.log.error(this.tag(failure.message));
            if (failure.detail !== undefined && failure.detail !== '') {
              this.host.log.error(this.tag(`Last output:\n${failure.detail}`));
            }
            this.setState({ kind: 'failed', error: failure });
          }
        }
        throw failure;
      })
      .finally(() => {
        if (this.startPromise === promise) {
          this.startPromise = undefined;
        }
      });
    this.startPromise = promise;
    return promise;
  }

  /** Stops the server and forgets its data. */
  async stop(): Promise<void> {
    this.generation++;
    this.startPromise = undefined;
    if (this.restartTimer !== undefined) {
      clearTimeout(this.restartTimer);
      this.restartTimer = undefined;
    }
    if (this.refreshTimer !== undefined) {
      clearTimeout(this.refreshTimer);
      this.refreshTimer = undefined;
    }
    this.events?.abort();
    this.events = undefined;
    this.child = undefined;
    const running = [...this.children];
    this.children.clear();
    if (!this.disposed) {
      this.setState({ kind: 'idle' });
    }
    await Promise.all(running.map(terminate));
  }

  /** Stops and starts again; used by the Restart command and when settings or keys change. */
  async restart(): Promise<ReadyState> {
    this.crashCount = 0;
    await this.stop();
    return this.start();
  }

  dispose(): void {
    this.disposed = true;
    void this.stop();
    this.stateEmitter.dispose();
    this.snapshotEmitter.dispose();
  }

  private check(generation: number): void {
    if (generation !== this.generation || this.disposed) {
      throw new StudioError('cancelled', 'The Studio server start was cancelled.');
    }
  }

  private async doStart(generation: number): Promise<ReadyState> {
    if (!vscode.workspace.isTrusted) {
      throw new StudioError('untrusted', UNTRUSTED_MESSAGE);
    }
    const resolution = locateBinary(this.host, this.root);
    if (!resolution.ok) {
      throw new StudioError('binary-missing', resolution.message, `Looked in: ${resolution.tried.join(', ')}`);
    }
    const binary = resolution.path;
    this.setState({ kind: 'starting', message: 'Starting the Studio server...' });
    this.host.log.info(this.tag(`Using ${binary} (${resolution.source}).`));

    let launched: Launched;
    try {
      launched = await this.launch(binary, this.pinnedPort ?? 0, generation);
    } catch (error) {
      if (this.pinnedPort === undefined || (error instanceof StudioError && error.code === 'cancelled')) {
        throw error;
      }
      // The port we kept for a forwarded host is no longer free; start over on a free one.
      this.host.log.warn(this.tag(`Port ${this.pinnedPort} is not available any more; picking a free port.`));
      this.pinnedPort = undefined;
      launched = await this.launch(binary, 0, generation);
    }

    let externalUrl = await this.externalUrl(launched.info.url);
    this.check(generation);
    const forwardedHost = hostnameOf(externalUrl);
    if (forwardedHost !== undefined && !isLoopbackHost(forwardedHost) && !this.isAllowed(forwardedHost)) {
      // The editor reaches the server through a forwarded host name that is only
      // known once the port exists. The server refuses unknown Host headers, so
      // restart it on the same port with that host allowed.
      this.host.log.info(
        this.tag(`The editor forwards the server as ${forwardedHost}; restarting it with that host allowed.`),
      );
      this.extraHosts.add(forwardedHost);
      this.pinnedPort = launched.info.port;
      this.children.delete(launched.child);
      await terminate(launched.child);
      this.check(generation);
      try {
        launched = await this.launch(binary, this.pinnedPort, generation);
      } catch (error) {
        if (error instanceof StudioError && error.code === 'cancelled') {
          throw error;
        }
        this.pinnedPort = undefined;
        launched = await this.launch(binary, 0, generation);
      }
      externalUrl = await this.externalUrl(launched.info.url);
      this.check(generation);
      const finalHost = hostnameOf(externalUrl);
      if (finalHost !== undefined && !isLoopbackHost(finalHost) && !this.isAllowed(finalHost)) {
        this.extraHosts.add(finalHost);
        this.host.log.warn(
          this.tag(
            `The forwarded host changed to ${finalHost} after the restart, so the canvas may be refused. ` +
              `Set ADK_STUDIO_ALLOWED_HOSTS=${finalHost} in the environment VS Code starts from, ` +
              'or run "ADK Studio: Restart Studio Server".',
          ),
        );
      }
    }

    const { child, info } = launched;
    if (!versionAtLeast(info.version, REQUIRED_MAJOR)) {
      this.host.log.warn(
        this.tag(
          `adk-studio ${info.version} is older than this extension expects (${REQUIRED_MAJOR}.x). ` +
            'Update it with "cargo install adk-studio --force" if something does not work.',
        ),
      );
    }
    this.child = child;
    this.readySince = Date.now();
    void launched.exited.then((how) => this.onExit(child, how));
    const state: ReadyState = { kind: 'ready', info, externalUrl, binary };
    this.host.log.info(
      this.tag(`Studio ${info.version || '(unknown version)'} is ready at ${info.url} with ${info.projects} project(s).`),
    );
    this.setState(state);
    this.watchEvents(generation, info.url);
    void this.refresh();
    return state;
  }

  private isAllowed(host: string): boolean {
    const merged = mergeAllowedHosts(process.env.ADK_STUDIO_ALLOWED_HOSTS, this.extraHosts) ?? '';
    return merged.split(',').includes(host.toLowerCase());
  }

  private async externalUrl(localUrl: string): Promise<string> {
    try {
      const external = await vscode.env.asExternalUri(vscode.Uri.parse(localUrl, true));
      return external.toString(true);
    } catch (error) {
      this.host.log.warn(this.tag(`Could not resolve an external address for ${localUrl}: ${messageOf(error)}`));
      return localUrl;
    }
  }

  private async environment(): Promise<NodeJS.ProcessEnv> {
    const env: NodeJS.ProcessEnv = {
      ...process.env,
      ...(await this.host.toolCredentials.environment()),
      ...(await this.host.keys.environment()),
    };
    const allowed = mergeAllowedHosts(process.env.ADK_STUDIO_ALLOWED_HOSTS, this.extraHosts);
    if (allowed !== undefined) {
      env.ADK_STUDIO_ALLOWED_HOSTS = allowed;
    }
    env.NO_COLOR = '1';
    return env;
  }

  /** Spawns the server and resolves once it prints its ready line. */
  private async launch(binary: string, port: number, generation: number): Promise<Launched> {
    const env = await this.environment();
    this.check(generation);
    const timeoutMs = startupTimeoutMs(this.root);
    const args = ['--dir', this.root, 'serve', '--port', String(port), '--json'];
    this.host.log.info(this.tag(`Running: ${binary} ${args.join(' ')}`));

    return new Promise<Launched>((resolve, reject) => {
      let child: ChildProcess;
      try {
        child = spawn(binary, args, {
          cwd: this.root,
          env,
          shell: false,
          windowsHide: true,
          stdio: ['ignore', 'pipe', 'pipe'],
        });
      } catch (error) {
        reject(new StudioError('start-failed', `Could not run ${binary}: ${messageOf(error)}`));
        return;
      }
      this.children.add(child);

      const tail: string[] = [];
      let settled = false;
      let resolveExit: (how: string) => void = () => undefined;
      const exited = new Promise<string>((done) => {
        resolveExit = done;
      });

      const fail = (message: string): void => {
        if (settled) {
          return;
        }
        settled = true;
        clearTimeout(timer);
        this.children.delete(child);
        void terminate(child);
        reject(
          generation !== this.generation
            ? new StudioError('cancelled', 'The Studio server start was cancelled.')
            : new StudioError('start-failed', message, tail.join('\n')),
        );
      };

      const timer = setTimeout(() => {
        fail(
          `${binary} did not report that it is ready within ${Math.round(timeoutMs / 1000)} seconds. ` +
            `This extension needs ADK Studio ${REQUIRED_MAJOR}; an older binary does not understand ` +
            `"serve --json". ${INSTALL_ADVICE} Or raise adkStudio.startupTimeoutSeconds if the machine is slow.`,
        );
      }, timeoutMs);

      /** ADK Studio 1.x at its first words: stop it rather than wait. */
      const refuseLegacy = (line: string): boolean => {
        if (settled || !isLegacyStudioLine(line)) {
          return false;
        }
        fail(
          `${binary} is ADK Studio 1, which this extension cannot drive: it ignores "serve --json" and ` +
            `starts its own server on port 3000. ${INSTALL_ADVICE}`,
        );
        return true;
      };

      const remember = (line: string): void => {
        tail.push(line);
        if (tail.length > 15) {
          tail.shift();
        }
      };

      const stdout = new LineSplitter();
      const onStdoutLine = (line: string): void => {
        if (!settled) {
          const info = parseReadyLine(line);
          if (info !== undefined) {
            settled = true;
            clearTimeout(timer);
            resolve({ child, info, exited });
            return;
          }
        }
        const clean = stripAnsi(line);
        if (clean.trim() !== '') {
          remember(clean);
          this.host.log.info(this.tag(clean));
        }
        refuseLegacy(clean);
      };
      child.stdout?.setEncoding('utf8');
      child.stdout?.on('data', (chunk: string) => stdout.push(chunk).forEach(onStdoutLine));
      child.stdout?.on('end', () => {
        const rest = stdout.flush();
        if (rest !== undefined) {
          onStdoutLine(rest);
        }
      });

      const stderr = new LineSplitter();
      const onStderrLine = (line: string): void => {
        const clean = stripAnsi(line);
        if (clean.trim() !== '') {
          remember(clean);
          this.host.log.info(this.tag(clean));
        }
        refuseLegacy(clean);
      };
      child.stderr?.setEncoding('utf8');
      child.stderr?.on('data', (chunk: string) => stderr.push(chunk).forEach(onStderrLine));
      child.stderr?.on('end', () => {
        const rest = stderr.flush();
        if (rest !== undefined) {
          onStderrLine(rest);
        }
      });

      child.once('error', (error: NodeJS.ErrnoException) => {
        const reason =
          error.code === 'EACCES'
            ? 'it is not executable. On macOS and Linux run "chmod +x" on it'
            : error.code === 'ENOENT'
              ? 'the file does not exist'
              : messageOf(error);
        fail(`Could not run ${binary}: ${reason}.`);
        resolveExit(`could not run: ${messageOf(error)}`);
      });
      child.once('exit', (code, signal) => {
        const how = describeExit(code, signal);
        this.children.delete(child);
        fail(
          `${binary} ${how} before it reported that it is ready. ` +
            `Check the log for its output; this extension needs adk-studio ${REQUIRED_MAJOR}.0 or newer.`,
        );
        resolveExit(how);
      });
    });
  }

  private onExit(child: ChildProcess, how: string): void {
    if (this.child !== child || this.disposed) {
      return;
    }
    this.child = undefined;
    this.events?.abort();
    this.events = undefined;
    this.generation++;
    this.host.log.error(this.tag(`The Studio server ${how} unexpectedly.`));
    if (Date.now() - this.readySince > STABLE_AFTER_MS) {
      this.crashCount = 0;
    }
    this.scheduleRestart();
  }

  private scheduleRestart(): void {
    this.crashCount++;
    if (this.crashCount > MAX_CRASH_RESTARTS) {
      const error = new StudioError(
        'start-failed',
        `The Studio server stopped ${MAX_CRASH_RESTARTS} times in a row, so it was not restarted again. ` +
          'Open the log to see why, then run "ADK Studio: Restart Studio Server".',
      );
      this.host.log.error(this.tag(error.message));
      this.setState({ kind: 'failed', error });
      return;
    }
    const delay = backoffDelay(this.crashCount, 1000, 30_000);
    this.host.log.info(
      this.tag(`Restarting in ${Math.round(delay / 1000)} s (attempt ${this.crashCount} of ${MAX_CRASH_RESTARTS}).`),
    );
    this.setState({ kind: 'starting', message: 'The Studio server stopped. Restarting it...' });
    this.restartTimer = setTimeout(() => {
      this.restartTimer = undefined;
      this.start().catch((error: unknown) => {
        if (error instanceof StudioError && error.code === 'start-failed' && !this.disposed) {
          this.scheduleRestart();
        }
      });
    }, delay);
  }

  // ---- change events -----------------------------------------------------

  private watchEvents(generation: number, serverUrl: string): void {
    this.events?.abort();
    const controller = new AbortController();
    this.events = controller;
    void this.runEvents(generation, serverUrl, controller.signal);
  }

  private async runEvents(generation: number, serverUrl: string, signal: AbortSignal): Promise<void> {
    const url = apiUrl(serverUrl, 'workspace/events');
    let attempt = 0;
    while (!signal.aborted && generation === this.generation) {
      try {
        const response = await fetch(url, { headers: { accept: 'text/event-stream' }, signal });
        if (!response.ok || response.body === null) {
          throw new Error(`HTTP ${response.status}`);
        }
        if (attempt > 0) {
          // Changes may have been missed while disconnected.
          this.scheduleRefresh();
        }
        attempt = 0;
        const parser = new SseParser();
        const decoder = new TextDecoder();
        for await (const chunk of response.body as unknown as AsyncIterable<Uint8Array>) {
          for (const event of parser.feed(decoder.decode(chunk, { stream: true }))) {
            this.onServerEvent(event.event, event.data);
          }
        }
      } catch (error) {
        if (signal.aborted) {
          return;
        }
        if (attempt === 0) {
          this.host.log.warn(this.tag(`Lost the change stream (${messageOf(error)}); reconnecting.`));
        }
      }
      if (signal.aborted) {
        return;
      }
      attempt++;
      await new Promise<void>((resolve) => {
        const timer = setTimeout(resolve, backoffDelay(attempt));
        signal.addEventListener(
          'abort',
          () => {
            clearTimeout(timer);
            resolve();
          },
          { once: true },
        );
      });
    }
  }

  private onServerEvent(event: string, data: string): void {
    if (event === 'change') {
      const change = readChange(data);
      if (change !== undefined) {
        const what = change.path !== '' ? change.path : (change.projectId ?? 'a project');
        const note = change.message !== '' ? `: ${change.message}` : '';
        this.host.log.info(this.tag(`Changed on disk (${change.kind || 'change'}) ${what}${note}`));
      }
      this.scheduleRefresh();
    } else if (event === 'resync') {
      this.scheduleRefresh();
    }
  }

  // ---- data --------------------------------------------------------------

  /** Refreshes soon; several calls in a row become one request. */
  scheduleRefresh(delayMs = 200): void {
    if (this.refreshTimer !== undefined) {
      clearTimeout(this.refreshTimer);
    }
    this.refreshTimer = setTimeout(() => {
      this.refreshTimer = undefined;
      void this.refresh();
    }, delayMs);
  }

  /** Re-reads the workspace listing and every project's findings. Never rejects. */
  refresh(): Promise<void> {
    this.refreshChain = this.refreshChain.then(() => this.doRefresh());
    return this.refreshChain;
  }

  private async doRefresh(): Promise<void> {
    const state = this.current;
    if (state.kind !== 'ready') {
      return;
    }
    const generation = this.generation;
    try {
      const workspace = readWorkspace(await this.getJson(state, 'workspace'));
      const checks = new Map<string, CheckResult>();
      let missing = 0;
      await Promise.all(
        workspace.projects.map(async (project) => {
          const response = await this.fetchApi(state, projectCheckRoute(project.id));
          if (response.status === 404) {
            missing++;
            await response.body?.cancel();
            return;
          }
          if (!response.ok) {
            const message = readErrorMessage(await response.text(), response.status);
            this.host.log.warn(this.tag(`Could not check ${project.name}: ${message}`));
            return;
          }
          checks.set(project.id, readCheck(await response.json()));
        }),
      );
      if (generation !== this.generation) {
        return;
      }
      const checkUnavailable = workspace.projects.length > 0 && missing === workspace.projects.length;
      if (checkUnavailable && !this.loggedCheckUnavailable) {
        this.loggedCheckUnavailable = true;
        this.host.log.warn(
          this.tag(
            'This adk-studio build has no project check route, so findings and diagnostics are not shown. ' +
              'Update adk-studio to get them.',
          ),
        );
      }
      this.setSnapshot({ workspace, checks, checkUnavailable });
    } catch (error) {
      if (generation === this.generation) {
        this.host.log.warn(this.tag(`Could not read the workspace from the Studio server: ${messageOf(error)}`));
      }
    }
  }

  private fetchApi(state: ReadyState, route: string, init?: RequestInit, timeoutMs = 15_000): Promise<Response> {
    return fetch(apiUrl(state.info.url, route), { ...init, signal: AbortSignal.timeout(timeoutMs) });
  }

  private async getJson(state: ReadyState, route: string): Promise<unknown> {
    const response = await this.fetchApi(state, route);
    if (!response.ok) {
      throw new StudioError('request-failed', readErrorMessage(await response.text(), response.status));
    }
    return response.json();
  }

  /** The agent library: every template, by category. */
  async library(): Promise<LibraryListing> {
    const state = await this.start();
    const listing = readLibrary(await this.getJson(state, 'library'));
    if (listing === undefined) {
      throw new StudioError('request-failed', 'The Studio server did not send the agent library.');
    }
    return listing;
  }

  /** Add a library template's agents to a project, as a new revision.
   *  Returns the name of the entrypoint added to talk to them. */
  async addLibraryTemplate(projectId: string, templateId: string): Promise<{ entrypoint: string; agents: number }> {
    const state = await this.start();
    const loaded = await this.getJson(state, `projects/${encodeURIComponent(projectId)}/authoring`) as {
      metadata?: { current_revision?: unknown };
    };
    const revision = loaded.metadata?.current_revision;
    if (typeof revision !== 'number') {
      throw new StudioError('request-failed', 'The Studio server did not say which revision the project is at.');
    }
    const response = await this.fetchApi(state, `projects/${encodeURIComponent(projectId)}/library/${encodeURIComponent(templateId)}`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ expected_revision: revision }),
    }, 30_000);
    if (!response.ok) {
      throw new StudioError('request-failed', readErrorMessage(await response.text(), response.status));
    }
    const body = (await response.json()) as { added?: { entrypoint_name?: unknown; agents?: unknown } };
    await this.refresh();
    return {
      entrypoint: typeof body.added?.entrypoint_name === 'string' ? body.added.entrypoint_name : templateId,
      agents: typeof body.added?.agents === 'number' ? body.added.agents : 0,
    };
  }

  /** Creates a project through the server and returns its id. */
  async createProject(request: NewProjectRequest): Promise<string> {
    const state = await this.start();
    let response: Response;
    try {
      response = await this.fetchApi(
        state,
        'projects/new',
        {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify(newProjectBody(request)),
        },
        // "Describe your workflow" may call a model before it answers.
        180_000,
      );
    } catch (error) {
      throw new StudioError('request-failed', `The Studio server did not answer: ${messageOf(error)}`);
    }
    if (!response.ok) {
      throw new StudioError('request-failed', readErrorMessage(await response.text(), response.status));
    }
    const id = readCreatedProjectId(await response.json());
    if (id === undefined) {
      throw new StudioError('request-failed', 'The Studio server created the project but did not return its id.');
    }
    await this.refresh();
    return id;
  }

  /** Asks the builder inside Studio to change a project. Returns once it has started. */
  /** Run a project's tests with their scripted replies and return the server's report. */
  async runTests(projectId: string): Promise<unknown> {
    const state = await this.start();
    // The first run compiles the project, which can take minutes on a cold cache.
    const response = await this.fetchApi(
      state,
      `projects/${encodeURIComponent(projectId)}/test-runs`,
      { method: 'POST', headers: { 'content-type': 'application/json' }, body: '{}' },
      600_000,
    );
    if (!response.ok) {
      throw new StudioError('request-failed', readErrorMessage(await response.text(), response.status));
    }
    return response.json();
  }

  /**
   * Continue the project's latest builder conversation with a message, or start
   * one. Returns the session id and the newest event sequence before the
   * message, so a follower reads only what this message causes.
   */
  async continueBuilder(projectId: string, message: string): Promise<{ id: string; after: number }> {
    const state = await this.start();
    const latest = await this.getJson(state, `builder/sessions/latest?project_id=${encodeURIComponent(projectId)}`)
      .catch(() => null) as { id?: unknown; sequence?: unknown; spent?: unknown } | null;
    // No session yet, or one that has used its budget: start a new one.
    if (latest === null || typeof latest.id !== 'string' || latest.spent === true) {
      return { id: await this.askBuilder(projectId, message), after: 0 };
    }
    const id = latest.id;
    const after = typeof latest.sequence === 'number' ? latest.sequence : 0;
    const response = await this.fetchApi(state, `builder/sessions/${encodeURIComponent(id)}/messages`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ message }),
    }, 30_000);
    if (!response.ok) {
      throw new StudioError('request-failed', readErrorMessage(await response.text(), response.status));
    }
    return { id, after };
  }

  /** Start a builder turn and return its session id. */
  async askBuilder(projectId: string, message: string): Promise<string> {
    const state = await this.start();
    let response: Response;
    try {
      response = await this.fetchApi(
        state,
        'builder/sessions',
        {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify({ project_id: projectId, message }),
        },
        30_000,
      );
    } catch (error) {
      throw new StudioError('request-failed', `The Studio server did not answer: ${messageOf(error)}`);
    }
    if (!response.ok) {
      throw new StudioError('request-failed', readErrorMessage(await response.text(), response.status));
    }
    const body = (await response.json()) as { id?: unknown };
    if (typeof body.id !== 'string') {
      throw new StudioError('request-failed', 'The Studio server did not name the builder session.');
    }
    return body.id;
  }

  /**
   * Follow a builder session until its turn ends, the stream closes or `signal` aborts.
   * `onEvent` gets each event's JSON and returns true once it has seen the end.
   */
  async followBuilder(sessionId: string, signal: AbortSignal, onEvent: (data: string) => boolean, after = 0): Promise<void> {
    const state = await this.start();
    // The server ends a stream that falls behind and expects the client to
    // come back from the last event it saw: follow on until the turn ends.
    let last = after;
    for (let attempt = 0; attempt < 6 && !signal.aborted; attempt += 1) {
      const url = apiUrl(state.info.url, `builder/sessions/${encodeURIComponent(sessionId)}/events?after=${last}`);
      const response = await fetch(url, { headers: { accept: 'text/event-stream' }, signal });
      if (!response.ok || response.body === null) {
        throw new StudioError('request-failed', `The builder's progress could not be followed (HTTP ${response.status}).`);
      }
      const parser = new SseParser();
      const decoder = new TextDecoder();
      for await (const chunk of response.body as unknown as AsyncIterable<Uint8Array>) {
        for (const event of parser.feed(decoder.decode(chunk, { stream: true }))) {
          if (event.event !== 'builder') continue;
          try {
            const sequence = Number((JSON.parse(event.data) as { sequence?: unknown }).sequence);
            if (Number.isFinite(sequence)) last = Math.max(last, sequence);
          } catch {
            // Not ours to judge: the caller reads it.
          }
          if (onEvent(event.data)) {
            return;
          }
        }
      }
    }
  }

  /** Ask a builder session to stop. Best effort: a session that already ended is fine. */
  async stopBuilder(sessionId: string): Promise<void> {
    const state = await this.start();
    await this.fetchApi(state, `builder/sessions/${encodeURIComponent(sessionId)}/stop`, { method: 'POST' }).catch(() => undefined);
  }

  // ---- lookups -----------------------------------------------------------

  /** Absolute path of a project's (or refused entry's) studio.project.json. */
  fileFor(entry: Pick<ProjectRef, 'path'> | Pick<WorkspaceProblem, 'path'>): string {
    const relative = projectFileRelativePath(entry.path, this.data.workspace?.projectFile);
    return nodePath.join(this.root, ...relative.split('/'));
  }

  project(id: string): ProjectRef | undefined {
    return this.data.workspace?.projects.find((project) => project.id === id);
  }

  /** The project whose file is at `fsPath`, if the server lists it. */
  projectAt(fsPath: string): ProjectRef | undefined {
    return this.data.workspace?.projects.find((project) => samePath(this.fileFor(project), fsPath));
  }

  problemAt(fsPath: string): WorkspaceProblem | undefined {
    return this.data.workspace?.problems.find((problem) => samePath(this.fileFor(problem), fsPath));
  }

  totals(): { projects: number; errors: number; warnings: number; refused: number } {
    let errors = 0;
    let warnings = 0;
    for (const check of this.data.checks.values()) {
      errors += check.errors;
      warnings += check.warnings;
    }
    return {
      projects: this.data.workspace?.projects.length ?? 0,
      errors,
      warnings,
      refused: this.data.workspace?.problems.length ?? 0,
    };
  }
}

export function pathKey(fsPath: string): string {
  const normal = nodePath.normalize(fsPath).replace(/[\\/]+$/, '');
  return process.platform === 'win32' || process.platform === 'darwin' ? normal.toLowerCase() : normal;
}

export function samePath(a: string, b: string): boolean {
  return pathKey(a) === pathKey(b);
}

/** All sessions: one per workspace folder, plus any opened for a stray project file. */
export class SessionManager implements vscode.Disposable {
  private readonly sessions = new Map<string, { session: StudioSession; listeners: vscode.Disposable[]; holds: number }>();
  private readonly changeEmitter = new vscode.EventEmitter<void>();
  private readonly disposables: vscode.Disposable[] = [];
  private pending: NodeJS.Timeout | undefined;
  /** Fires (coalesced) when any session's state or data changes, or sessions come and go. */
  readonly onDidChange = this.changeEmitter.event;

  constructor(private readonly host: Host) {
    this.disposables.push(
      vscode.workspace.onDidChangeWorkspaceFolders((event) => {
        for (const folder of event.removed) {
          this.drop(pathKey(folder.uri.fsPath));
        }
        this.fire();
      }),
      vscode.workspace.onDidChangeConfiguration((event) => {
        if (event.affectsConfiguration('adkStudio.binaryPath')) {
          this.host.log.info('adkStudio.binaryPath changed; restarting Studio servers.');
          void this.restartActive();
        }
      }),
      vscode.workspace.onDidGrantWorkspaceTrust(() => {
        for (const { session } of this.sessions.values()) {
          if (session.state.kind === 'untrusted') {
            session.start().catch(() => undefined);
          }
        }
        this.fire();
      }),
    );
  }

  private fire(): void {
    if (this.pending !== undefined) {
      return;
    }
    this.pending = setTimeout(() => {
      this.pending = undefined;
      this.changeEmitter.fire();
    }, 50);
  }

  private create(root: string, name: string, isWorkspaceFolder: boolean): StudioSession {
    const key = pathKey(root);
    const existing = this.sessions.get(key);
    if (existing !== undefined) {
      return existing.session;
    }
    const session = new StudioSession(this.host, root, name, isWorkspaceFolder);
    const listeners = [session.onDidChangeState(() => this.fire()), session.onDidChangeSnapshot(() => this.fire())];
    this.sessions.set(key, { session, listeners, holds: 0 });
    this.fire();
    return session;
  }

  private drop(key: string): void {
    const entry = this.sessions.get(key);
    if (entry === undefined) {
      return;
    }
    this.sessions.delete(key);
    entry.listeners.forEach((listener) => listener.dispose());
    entry.session.dispose();
  }

  /** Sessions for the workspace folders on disk, in folder order. Does not start servers. */
  workspaceSessions(): StudioSession[] {
    return (vscode.workspace.workspaceFolders ?? [])
      .filter((folder) => folder.uri.scheme === 'file')
      .map((folder) => this.create(folder.uri.fsPath, folder.name, true));
  }

  /** Every session, workspace folders first. */
  all(): StudioSession[] {
    const folders = this.workspaceSessions();
    const others = [...this.sessions.values()].map((entry) => entry.session).filter((session) => !folders.includes(session));
    return [...folders, ...others];
  }

  /** The session of the workspace folder that contains `uri`, if any. */
  forUri(uri: vscode.Uri): StudioSession | undefined {
    if (uri.scheme !== 'file') {
      return undefined;
    }
    const folder = vscode.workspace.getWorkspaceFolder(uri);
    if (folder !== undefined && folder.uri.scheme === 'file') {
      return this.create(folder.uri.fsPath, folder.name, true);
    }
    return this.sessions.get(pathKey(nodePath.dirname(uri.fsPath)))?.session;
  }

  /**
   * The session to show a project file with. A file outside every workspace
   * folder gets a server over its own folder for as long as an editor holds it.
   */
  acquire(uri: vscode.Uri): { session: StudioSession; release(): void } {
    const folder = vscode.workspace.getWorkspaceFolder(uri);
    if (folder !== undefined && folder.uri.scheme === 'file') {
      return { session: this.create(folder.uri.fsPath, folder.name, true), release: () => undefined };
    }
    const dir = nodePath.dirname(uri.fsPath);
    const key = pathKey(dir);
    const session = this.create(dir, nodePath.basename(dir), false);
    const entry = this.sessions.get(key);
    if (entry !== undefined) {
      entry.holds++;
    }
    let released = false;
    return {
      session,
      release: () => {
        if (released) {
          return;
        }
        released = true;
        const current = this.sessions.get(key);
        if (current !== undefined && current.session === session && --current.holds <= 0) {
          this.drop(key);
          this.fire();
        }
      },
    };
  }

  /** Starts every workspace folder's server; failures are reflected in each session's state. */
  startAll(): void {
    for (const session of this.workspaceSessions()) {
      session.start().catch(() => undefined);
    }
  }

  /** Restarts servers that are running or failed; idle ones stay lazy. */
  async restartActive(): Promise<void> {
    await Promise.all(
      this.all()
        .filter((session) => session.state.kind !== 'idle')
        .map((session) => session.restart().catch(() => undefined)),
    );
  }

  dispose(): void {
    if (this.pending !== undefined) {
      clearTimeout(this.pending);
    }
    for (const key of [...this.sessions.keys()]) {
      this.drop(key);
    }
    this.disposables.forEach((disposable) => disposable.dispose());
    this.changeEmitter.dispose();
  }
}
