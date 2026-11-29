import { TEAM, type Scope } from './scope';

type ReadStorage = Pick<Storage, 'getItem'>;
type WriteStorage = Pick<Storage, 'setItem'>;

export const UI_PREFERENCE_KEYS = {
  scope: 'studio-next.scope',
  project: 'studio-next.project',
  onboarding: 'studio-next.onboarding.v1',
} as const;

export function readScope(storage: ReadStorage | undefined): Scope {
  try {
    const raw = storage?.getItem(UI_PREFERENCE_KEYS.scope);
    if (!raw) return TEAM;
    const parsed = JSON.parse(raw) as Scope;
    if (parsed?.plane === 'team') return TEAM;
    if (parsed?.plane === 'workflow' && typeof parsed.workflow === 'string') return parsed;
  } catch {
    // Storage is only a convenience; malformed or unavailable preferences are ignored.
  }
  return TEAM;
}

export function readLastProject(storage: ReadStorage | undefined): string | null {
  try {
    return storage?.getItem(UI_PREFERENCE_KEYS.project) ?? null;
  } catch {
    return null;
  }
}

export function readOnboardingSeen(storage: ReadStorage | undefined): boolean {
  try {
    return storage?.getItem(UI_PREFERENCE_KEYS.onboarding) === 'seen';
  } catch {
    return false;
  }
}

export function writeScope(storage: WriteStorage | undefined, scope: Scope): void {
  try {
    storage?.setItem(UI_PREFERENCE_KEYS.scope, JSON.stringify(scope));
  } catch {
    // A sandboxed frame may refuse storage; losing navigation state is harmless.
  }
}

export function writeLastProject(storage: WriteStorage | undefined, projectId: string): void {
  try {
    storage?.setItem(UI_PREFERENCE_KEYS.project, projectId);
  } catch {
    // The project itself is server-owned; this preference only marks a recent entry.
  }
}

export function writeOnboardingSeen(storage: WriteStorage | undefined): void {
  try {
    storage?.setItem(UI_PREFERENCE_KEYS.onboarding, 'seen');
  } catch {
    // The tutorial remains dismissible in memory when storage is unavailable.
  }
}
