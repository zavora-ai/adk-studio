/** `@studio` in the editor's chat, without the editor: what to show while the
 *  Builder works and what to answer once it stops. Pure, so it is tested with
 *  a fake Builder instead of a signed-in chat. */

import { applyBuilderEvent, builderOutcome, emptyProgress, type BuilderProgress } from './builderProgress';

/** What the chat response stream offers, narrowed to what `@studio` uses. */
export interface ChatOut {
  progress(step: string): void;
  markdown(text: string): void;
}

/** The project's Builder, as the extension's session reaches it. */
export interface ChatBuilder {
  /** Send the message to the project's latest Builder conversation, or start one. */
  continueBuilder(projectId: string, message: string): Promise<{ id: string; after: number }>;
  /** Read the session's events after `after` until `onEvent` returns true. */
  followBuilder(id: string, signal: AbortSignal, onEvent: (data: string) => boolean, after: number): Promise<void>;
  stopBuilder(id: string): Promise<void>;
}

export interface ChatProject {
  id: string;
  name: string;
}

/** Fenced so the chat shows it with a copy button, and so nothing in the
 *  task can close the fence early. */
export function fenced(text: string): string {
  const longest = Math.max(2, ...[...text.matchAll(/`+/g)].map((run) => run[0].length));
  const fence = '`'.repeat(longest + 1);
  return `${fence}text\n${text}\n${fence}`;
}

/** The answer once the turn is over: the Builder's words, what it saved, and
 *  any code it handed to a coding agent. */
export function chatAnswer(progress: BuilderProgress, projectName: string): string {
  const outcome = builderOutcome(progress, projectName);
  const said = progress.text.trim();
  const parts: string[] = [];
  if (outcome.kind === 'failed') {
    if (said !== '') parts.push(said);
    parts.push(outcome.message);
  } else {
    parts.push(said !== '' ? said : outcome.message);
  }
  if (progress.savedRevision !== undefined) {
    parts.push(`*Saved revision ${progress.savedRevision} of ${projectName}. The canvas shows the change for review.*`);
  }
  for (const handoff of progress.handoffs) {
    const files = handoff.files.length > 0 ? ` It touches ${handoff.files.map((file) => `\`${file}\``).join(', ')}.` : '';
    parts.push(`**Code for a coding agent.** The project file cannot hold this; ask the editor's agent mode to build it.${files}\n\n${fenced(handoff.task)}`);
  }
  return parts.join('\n\n');
}

/**
 * Ask the Builder and answer in the chat. Returns the progress it ended with.
 * A cancelled request asks the Builder to stop and says nothing more.
 */
export async function answerInChat(
  builder: ChatBuilder,
  project: ChatProject,
  prompt: string,
  out: ChatOut,
  signal: AbortSignal,
): Promise<BuilderProgress> {
  out.progress(`Asking the Builder about ${project.name}…`);
  let progress = emptyProgress;
  let id: string | undefined;
  const stop = () => {
    if (id !== undefined) void builder.stopBuilder(id).catch(() => undefined);
  };
  signal.addEventListener('abort', stop, { once: true });
  try {
    const started = await builder.continueBuilder(project.id, prompt);
    id = started.id;
    if (signal.aborted) {
      stop();
      return progress;
    }
    await builder.followBuilder(started.id, signal, (data) => {
      const next = applyBuilderEvent(progress, data);
      if (next.step !== progress.step) out.progress(next.step);
      progress = next;
      return progress.end !== undefined;
    }, started.after);
  } catch (error) {
    if (signal.aborted) return progress;
    progress = { ...progress, end: 'failed', failure: error instanceof Error ? error.message : String(error) };
  } finally {
    signal.removeEventListener('abort', stop);
  }
  if (signal.aborted) return progress;
  if (progress.end === undefined) {
    progress = { ...progress, end: 'failed', failure: 'the connection to Studio closed before the Builder finished' };
  }
  out.markdown(chatAnswer(progress, project.name));
  return progress;
}
