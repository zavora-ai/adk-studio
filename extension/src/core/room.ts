/** The agent sidebar's messages to the editor, read without the editor. */

/** What the room's frame says to the editor, relayed by the wrapper page. */
export interface RoomMessage {
  waiting?: number;
  action?: string;
  project?: string;
  /** For `action: 'handoff'`: the task the Builder wrote for a coding agent. */
  task?: string;
}

/** Read a message from the wrapper page; anything else is ignored. */
export function readRoomMessage(message: unknown): RoomMessage | undefined {
  if (typeof message !== 'object' || message === null || (message as { type?: unknown }).type !== 'room') {
    return undefined;
  }
  const { waiting, action, project, task } = message as Record<string, unknown>;
  return {
    ...(typeof task === 'string' && task.trim() !== '' ? { task: task.slice(0, 8000) } : {}),
    ...(typeof waiting === 'number' && Number.isFinite(waiting) && waiting >= 0 ? { waiting: Math.floor(waiting) } : {}),
    ...(typeof action === 'string' ? { action } : {}),
    ...(typeof project === 'string' ? { project } : {}),
  };
}

/** The badge the view shows for things waiting on the person. */
export function roomBadge(waiting: number | undefined): { value: number; tooltip: string } | undefined {
  if (waiting === undefined || waiting <= 0) {
    return undefined;
  }
  return { value: waiting, tooltip: waiting === 1 ? '1 thing is waiting for you' : `${waiting} things are waiting for you` };
}
