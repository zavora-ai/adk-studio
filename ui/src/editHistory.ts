/** In-memory project edit history. Project bodies never enter browser storage. */
export class EditHistory<T> {
  private past: T[] = [];
  private future: T[] = [];

  clear(): void {
    this.past = [];
    this.future = [];
  }

  record(previous: T): void {
    this.past.push(previous);
    this.future = [];
  }

  undo(current: T): T | null {
    const previous = this.past.pop();
    if (previous === undefined) return null;
    this.future.push(current);
    return previous;
  }

  redo(current: T): T | null {
    const next = this.future.pop();
    if (next === undefined) return null;
    this.past.push(current);
    return next;
  }
}
