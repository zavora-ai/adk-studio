import * as nodePath from 'node:path';
import * as vscode from 'vscode';
import { DEFAULT_PROJECT_FILE } from './core/api';
import { answerInChat } from './core/studioChat';
import { messageOf, type Host } from './host';
import type { SessionManager, StudioSession } from './session';

export const PARTICIPANT_ID = 'adk-studio.studio';

interface Target {
  session: StudioSession;
  id: string;
  name: string;
  /** Let go of a server started for a file outside the workspace folders. */
  release(): void;
}

/** The project the request is about: the one in the active editor, else the
 *  workspace's only one. */
async function projectFor(manager: SessionManager): Promise<Target | string> {
  const input = vscode.window.tabGroups.activeTabGroup.activeTab?.input;
  const uri = (input instanceof vscode.TabInputCustom || input instanceof vscode.TabInputText) ? input.uri : vscode.window.activeTextEditor?.document.uri;
  if (uri !== undefined && uri.scheme === 'file' && nodePath.basename(uri.fsPath) === DEFAULT_PROJECT_FILE) {
    const held = manager.acquire(uri);
    try {
      await held.session.start();
      await held.session.refresh();
    } catch (error) {
      held.release();
      throw error;
    }
    const project = held.session.projectAt(uri.fsPath);
    if (project !== undefined) return { session: held.session, id: project.id, name: project.name, release: held.release };
    held.release();
  }
  const found: Target[] = [];
  for (const session of manager.workspaceSessions()) {
    try {
      await session.start();
      await session.refresh();
    } catch {
      continue;
    }
    for (const project of session.snapshot.workspace?.projects ?? []) {
      found.push({ session, id: project.id, name: project.name, release: () => undefined });
    }
  }
  if (found.length === 1) return found[0]!;
  return found.length === 0
    ? 'There is no ADK Studio project in this workspace yet. Create one with **ADK Studio: New Project**, then ask again.'
    : `This workspace has ${found.length} projects. Open the \`studio.project.json\` you mean, then ask again.`;
}

/**
 * `@studio` in the editor's chat: the Builder from ADK Studio, which edits the
 * project's agents through the same tools as the canvas and the agent
 * sidebar. The answer comes back here; the change lands in the project file,
 * where the canvas shows it for review.
 */
export function registerParticipant(host: Host, manager: SessionManager): vscode.Disposable {
  if (typeof vscode.chat?.createChatParticipant !== 'function') {
    return new vscode.Disposable(() => undefined);
  }
  const participant = vscode.chat.createChatParticipant(PARTICIPANT_ID, async (request, _context, stream, token) => {
    if (!vscode.workspace.isTrusted) {
      stream.markdown('ADK Studio runs a server over this folder, so it needs a trusted workspace.');
      return;
    }
    const prompt = request.prompt.trim();
    if (prompt === '') {
      stream.markdown('Tell me what to change in your agents, for example: *add an agent that handles refunds and asks before issuing one*.');
      return;
    }
    let target;
    try {
      target = await projectFor(manager);
    } catch (error) {
      stream.markdown(`Studio did not start: ${messageOf(error)}`);
      return;
    }
    if (typeof target === 'string') {
      stream.markdown(target);
      return;
    }
    const abort = new AbortController();
    token.onCancellationRequested(() => abort.abort());
    let progress;
    try {
      progress = await answerInChat(target.session, { id: target.id, name: target.name }, prompt, stream, abort.signal);
    } finally {
      target.release();
    }
    if (abort.signal.aborted) {
      return;
    }
    if (progress.end === 'failed') {
      host.log.warn(`[@studio] ${progress.failure ?? 'the Builder failed'}`);
    }
    stream.button({ command: 'adkStudio.openRoom', title: 'Open the agent sidebar' });
    return { metadata: { changed: progress.savedRevision !== undefined } };
  });
  participant.iconPath = vscode.Uri.joinPath(host.context.extensionUri, 'media', 'studio.svg');
  // After a change, the natural next step is the project's own tests.
  participant.followupProvider = {
    provideFollowups(result) {
      return (result.metadata as { changed?: unknown } | undefined)?.changed === true
        ? [{ prompt: 'Run the project\'s tests and tell me what failed, if anything.', label: 'Run the project\'s tests' }]
        : [];
    },
  };
  return participant;
}
