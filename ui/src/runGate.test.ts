import { describe, expect, it } from 'vitest';
import { gateOnSave, type SaveOutcome } from './runGate';

const conflictText = 'project revision conflict. Your local edit is preserved; reopen the project to load revision 7.';
const outcome = (status: SaveOutcome['status'], failure: string | null = null): SaveOutcome => ({
  status,
  conflict: status === 'conflict' ? { message: conflictText } : null,
  failure,
});

describe('gateOnSave', () => {
  it('starts once every edit is saved', () => {
    expect(gateOnSave(outcome('saved'), 'run')).toEqual({ start: true });
    expect(gateOnSave(outcome('saved'), 'build')).toEqual({ start: true });
  });

  it('refuses after a failed save and keeps the reason as technical detail', () => {
    const failure = 'request failed (500)';
    expect(gateOnSave(outcome('error', failure), 'run')).toEqual({
      start: false,
      banner: {
        message: 'Save failed, so the run was not started. Resolve the save error and try again.',
        technical: failure,
      },
    });
    expect(gateOnSave(outcome('error'), 'build')).toEqual({
      start: false,
      banner: { message: 'Save failed, so the build was not started. Resolve the save error and try again.' },
    });
  });

  it('refuses after a conflict and keeps the conflict banner rather than clearing it', () => {
    const gate = gateOnSave(outcome('conflict'), 'run');
    expect(gate).toEqual({ start: false, banner: { message: conflictText } });
    expect(gateOnSave({ status: 'conflict', conflict: null, failure: null }, 'build'))
      .toEqual({ start: false, banner: null });
  });

  it('refuses while an edit is still unsaved', () => {
    const dirty = gateOnSave(outcome('dirty'), 'run');
    const saving = gateOnSave(outcome('saving'), 'run');
    expect(dirty).toEqual(saving);
    expect(dirty.start === false && dirty.banner?.message).toContain('the run was not started');
    const build = gateOnSave(outcome('dirty'), 'build');
    expect(build.start === false && build.banner?.message).toContain('the build was not started');
  });
});
