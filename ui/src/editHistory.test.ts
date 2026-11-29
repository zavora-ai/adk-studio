import { describe, expect, it } from 'vitest';
import { EditHistory } from './editHistory';

describe('project edit history', () => {
  it('undoes and redoes edits without browser persistence', () => {
    const history = new EditHistory<string>();
    history.record('created');
    history.record('edited');
    expect(history.undo('duplicated')).toBe('edited');
    expect(history.undo('edited')).toBe('created');
    expect(history.redo('created')).toBe('edited');
    expect(history.redo('edited')).toBe('duplicated');
  });

  it('drops the redo branch after a new edit and clears between projects', () => {
    const history = new EditHistory<string>();
    history.record('created');
    expect(history.undo('edited')).toBe('created');
    history.record('created-again');
    expect(history.redo('new edit')).toBeNull();
    history.clear();
    expect(history.undo('new edit')).toBeNull();
  });
});
