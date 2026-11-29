import { describe, expect, it } from 'vitest';
import { applyBuilderEvent, builderOutcome, closingWords, emptyProgress, type BuilderProgress } from '../src/core/builderProgress';

const run = (events: object[]) =>
  events.reduce<BuilderProgress>((progress, event) => applyBuilderEvent(progress, JSON.stringify(event)), emptyProgress);

describe('following the builder', () => {
  it('reports the step, the saved revision and what it said', () => {
    const progress = run([
      { type: 'status', state: 'running', message: null },
      { type: 'tool', name: 'studio_read_project', summary: 'Reading the project' },
      { type: 'tool_result', name: 'studio_read_project', ok: true, summary: 'Revision 1' },
      { type: 'tool', name: 'studio_edit_project', summary: 'Editing the tests' },
      { type: 'tool_result', name: 'studio_edit_project', ok: true, summary: 'Saved revision 2 · no findings' },
      { type: 'usage', tokens: 18390, budget: 400000 },
      { type: 'text', text: 'I added a test suite ' },
      { type: 'text', text: 'for the Chat entrypoint.' },
      { type: 'status', state: 'idle', message: null },
    ]);
    expect(progress.step).toBe('Saved revision 2 · no findings');
    expect(progress.savedRevision).toBe(2);
    expect(progress.tokens).toBe(18390);
    expect(progress.end).toBe('idle');
    expect(builderOutcome(progress, 'Desk')).toEqual({
      kind: 'changed',
      message: 'I added a test suite for the Chat entrypoint.',
    });
  });

  it('does not count a read as a save, and clears a refusal once a write lands', () => {
    const refused = run([
      { type: 'tool_result', name: 'studio_read_project', ok: true, summary: 'Revision 4' },
      { type: 'tool_result', name: 'studio_edit_project', ok: false, summary: 'edit 1 at `/x`: nothing named `x`' },
    ]);
    expect(refused.savedRevision).toBeUndefined();
    expect(refused.refused).toContain('nothing named');
    expect(builderOutcome({ ...refused, end: 'idle' }, 'Desk').message)
      .toBe('The builder did not change Desk. Its last edit was refused: edit 1 at `/x`: nothing named `x`');
    const landed = applyBuilderEvent(refused, JSON.stringify(
      { type: 'tool_result', name: 'studio_edit_project', ok: true, summary: 'Saved revision 5 · no findings' },
    ));
    expect(landed.refused).toBeUndefined();
    expect(landed.savedRevision).toBe(5);
  });

  it('says plainly when it failed, was stopped or ran out of budget', () => {
    expect(builderOutcome(run([{ type: 'status', state: 'failed', message: 'the key was rejected' }]), 'Desk'))
      .toEqual({ kind: 'failed', message: 'The builder stopped with an error: the key was rejected' });
    expect(builderOutcome(run([{ type: 'status', state: 'stopped', message: null }]), 'Desk'))
      .toEqual({ kind: 'unchanged', message: 'The builder was stopped before it changed Desk.' });
    expect(builderOutcome(run([{ type: 'status', state: 'budget_spent', message: null }]), 'Desk').kind).toBe('failed');
    expect(builderOutcome(run([
      { type: 'tool_result', name: 'studio_write_project', ok: true, summary: 'Saved revision 3 · 1 error(s), 0 warning(s)' },
      { type: 'status', state: 'budget_spent', message: null },
    ]), 'Desk')).toEqual({
      kind: 'changed',
      message: 'The builder reached its token budget after saving revision 3 of Desk. Check the change on the canvas.',
    });
  });

  it('ignores what it does not understand', () => {
    expect(applyBuilderEvent(emptyProgress, 'not json')).toBe(emptyProgress);
    expect(applyBuilderEvent(emptyProgress, '"text"')).toBe(emptyProgress);
    expect(applyBuilderEvent(emptyProgress, JSON.stringify({ type: 'plan', steps: [] }))).toBe(emptyProgress);
  });

  it('keeps closing words to a notification length', () => {
    expect(closingWords('  One.\n\nTwo.  ')).toBe('One. Two.');
    const long = `${'a'.repeat(200)}\n\n${'b'.repeat(200)}`;
    expect(closingWords(long)).toBe('a'.repeat(200));
    expect(closingWords('c'.repeat(400)).length).toBe(320);
  });
});
