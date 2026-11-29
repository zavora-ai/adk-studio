/** Whether Run or Build may start once the pending save has been flushed.
 *
 *  Both build the last saved revision. Starting after a failed or conflicting
 *  save would run something other than what is on the canvas, so they stop and
 *  say why instead. */

import type { ErrorPresentation } from './friendlyError';

export type SaveStatus = 'saved' | 'dirty' | 'saving' | 'conflict' | 'error';

export interface SaveOutcome {
  status: SaveStatus;
  /** The banner the conflict raised. It explains how to recover, so it stays up. */
  conflict: ErrorPresentation | null;
  /** The server's reason the last save failed. */
  failure: string | null;
}

export type SaveGate =
  | { start: true }
  /** `banner: null` keeps whatever banner is already shown. */
  | { start: false; banner: ErrorPresentation | null };

function withFailure(banner: ErrorPresentation, failure: string | null): ErrorPresentation {
  return failure ? { ...banner, technical: failure } : banner;
}

export function gateOnSave(outcome: SaveOutcome, action: 'run' | 'build'): SaveGate {
  switch (outcome.status) {
    case 'saved':
      return { start: true };
    case 'conflict':
      return { start: false, banner: outcome.conflict };
    case 'error':
      return {
        start: false,
        banner: action === 'run'
          ? withFailure({ message: 'Save failed, so the run was not started. Resolve the save error and try again.' }, outcome.failure)
          : withFailure({ message: 'Save failed, so the build was not started. Resolve the save error and try again.' }, outcome.failure),
      };
    case 'dirty':
    case 'saving':
      return {
        start: false,
        banner: action === 'run'
          ? { message: 'Your latest edits are still being saved, so the run was not started. Try again in a moment.' }
          : { message: 'Your latest edits are still being saved, so the build was not started. Try again in a moment.' },
      };
  }
}
