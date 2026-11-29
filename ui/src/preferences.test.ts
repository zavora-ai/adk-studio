import { describe, expect, it } from 'vitest';
import {
  UI_PREFERENCE_KEYS, readLastProject, readOnboardingSeen, readScope,
  writeLastProject, writeOnboardingSeen, writeScope,
} from './preferences';
import { TEAM, wf } from './scope';

class RecordingStorage {
  readonly values = new Map<string, string>();
  getItem(key: string): string | null { return this.values.get(key) ?? null; }
  setItem(key: string, value: string): void { this.values.set(key, value); }
}

describe('browser preferences', () => {
  it('stores only scope and last project identity, never a project body or credential', () => {
    const storage = new RecordingStorage();
    writeScope(storage, wf('main'));
    writeLastProject(storage, '00000000-0000-7000-8000-000000000001');
    writeOnboardingSeen(storage);

    expect([...storage.values.keys()].sort()).toEqual(Object.values(UI_PREFERENCE_KEYS).sort());
    expect([...storage.values.values()].join(' ')).not.toMatch(/instruction|provider_key|password|bearer|cookie/i);
    expect(readScope(storage)).toEqual(wf('main'));
    expect(readLastProject(storage)).toBe('00000000-0000-7000-8000-000000000001');
    expect(readOnboardingSeen(storage)).toBe(true);
  });

  it('falls back safely when stored scope is malformed', () => {
    const storage = new RecordingStorage();
    storage.setItem(UI_PREFERENCE_KEYS.scope, '{broken');
    expect(readScope(storage)).toEqual(TEAM);
  });

  it('shows onboarding until the versioned preference is acknowledged', () => {
    const storage = new RecordingStorage();
    expect(readOnboardingSeen(storage)).toBe(false);
    writeOnboardingSeen(storage);
    expect(readOnboardingSeen(storage)).toBe(true);
  });
});
