/** Following one builder session from the editor: what to show while it works
 *  and what to say when it stops. Pure, so it is tested without an editor. */

export type BuilderEnd = 'idle' | 'stopped' | 'failed' | 'budget_spent';

export interface BuilderProgress {
  /** The latest step, for the progress line ("Editing the tests"). */
  step: string;
  /** Everything the builder has said in this turn. */
  text: string;
  /** Revision of the last successful write, if there was one. */
  savedRevision?: number;
  /** A write that was refused and not yet followed by a successful one. */
  refused?: string;
  tokens: number;
  /** Set once the turn is over. */
  end?: BuilderEnd;
  /** The server's own words for a failure. */
  failure?: string;
  /** Code the builder handed to a coding agent: work no project edit can do. */
  handoffs: { task: string; files: string[] }[];
}

export const emptyProgress: BuilderProgress = { step: 'Starting the builder', text: '', tokens: 0, handoffs: [] };

const WRITES = new Set(['studio_edit_project', 'studio_write_project', 'studio_add_template']);

/** Fold one event from the builder's stream into the progress. Unknown events are ignored. */
export function applyBuilderEvent(progress: BuilderProgress, data: string): BuilderProgress {
  let event: Record<string, unknown>;
  try {
    const parsed: unknown = JSON.parse(data);
    if (parsed === null || typeof parsed !== 'object') {
      return progress;
    }
    event = parsed as Record<string, unknown>;
  } catch {
    return progress;
  }
  const text = (key: string): string => (typeof event[key] === 'string' ? (event[key] as string) : '');
  switch (event.type) {
    case 'text':
      return { ...progress, text: progress.text + text('text') };
    case 'tool':
      return { ...progress, step: text('summary') || progress.step };
    case 'tool_result': {
      if (!WRITES.has(text('name'))) {
        return progress;
      }
      if (event.ok === true) {
        const revision = /revision (\d+)/i.exec(text('summary'));
        const { refused: _cleared, ...rest } = progress;
        return {
          ...rest,
          step: text('summary') || progress.step,
          ...(revision ? { savedRevision: Number(revision[1]) } : {}),
        };
      }
      return { ...progress, refused: text('summary'), step: 'Correcting a refused edit' };
    }
    case 'handoff': {
      const task = text('task').trim();
      if (task === '') {
        return progress;
      }
      const files = Array.isArray(event.files) ? event.files.filter((file): file is string => typeof file === 'string') : [];
      return { ...progress, handoffs: [...progress.handoffs, { task, files }] };
    }
    case 'usage':
      return { ...progress, tokens: typeof event.tokens === 'number' ? event.tokens : progress.tokens };
    case 'status': {
      const state = text('state');
      if (state === 'running' || state === '') {
        return progress;
      }
      const message = text('message');
      return {
        ...progress,
        end: (['idle', 'stopped', 'failed', 'budget_spent'].includes(state) ? state : 'failed') as BuilderEnd,
        ...(message !== '' ? { failure: message } : {}),
      };
    }
    default:
      return progress;
  }
}

/** The last paragraphs of what the builder said, short enough for a notification. */
export function closingWords(text: string, limit = 320): string {
  const trimmed = text.trim().replace(/\s*\n\s*\n\s*/g, '\n\n');
  if (trimmed.length <= limit) {
    return trimmed.replace(/\n\n/g, ' ');
  }
  const first = trimmed.split('\n\n')[0] ?? trimmed;
  const base = first.length <= limit ? first : `${first.slice(0, limit - 1).trimEnd()}…`;
  return base;
}

export interface BuilderOutcome {
  kind: 'changed' | 'unchanged' | 'failed';
  message: string;
}

/** What to tell the person once the turn is over. */
export function builderOutcome(progress: BuilderProgress, projectName: string): BuilderOutcome {
  const said = closingWords(progress.text);
  if (progress.end === 'failed') {
    return { kind: 'failed', message: `The builder stopped with an error: ${progress.failure ?? 'no reason was given'}` };
  }
  if (progress.end === 'budget_spent') {
    return {
      kind: progress.savedRevision !== undefined ? 'changed' : 'failed',
      message: progress.savedRevision !== undefined
        ? `The builder reached its token budget after saving revision ${progress.savedRevision} of ${projectName}. Check the change on the canvas.`
        : `The builder reached its token budget before it changed ${projectName}.`,
    };
  }
  if (progress.savedRevision !== undefined) {
    return {
      kind: 'changed',
      message: said !== '' ? said : `The builder saved revision ${progress.savedRevision} of ${projectName}.`,
    };
  }
  if (progress.end === 'stopped') {
    return { kind: 'unchanged', message: `The builder was stopped before it changed ${projectName}.` };
  }
  return {
    kind: 'unchanged',
    message: said !== ''
      ? said
      : progress.refused !== undefined
        ? `The builder did not change ${projectName}. Its last edit was refused: ${progress.refused}`
        : `The builder finished without changing ${projectName}.`,
  };
}
