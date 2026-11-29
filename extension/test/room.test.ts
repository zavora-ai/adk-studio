import { describe, expect, it } from 'vitest';
import { readRoomMessage, roomBadge } from '../src/core/room';

describe('messages from the agent sidebar', () => {
  it('reads the waiting count and an action, and nothing else', () => {
    expect(readRoomMessage({ type: 'room', waiting: 2 })).toEqual({ waiting: 2 });
    expect(readRoomMessage({ type: 'room', action: 'openCanvas', project: 'p1' })).toEqual({ action: 'openCanvas', project: 'p1' });
    expect(readRoomMessage({ type: 'room', action: 'handoff', task: 'Create tools/orders.' }))
      .toEqual({ action: 'handoff', task: 'Create tools/orders.' });
    expect(readRoomMessage({ type: 'room', action: 'handoff', task: '   ' })).toEqual({ action: 'handoff' });
    expect(readRoomMessage({ type: 'room', action: 'handoff', task: 'x'.repeat(9000) })?.task?.length).toBe(8000);
    expect(readRoomMessage({ type: 'room', waiting: -1, action: 4 })).toEqual({});
    expect(readRoomMessage({ type: 'room', waiting: 2.7 })).toEqual({ waiting: 2 });
    expect(readRoomMessage({ type: 'action', id: 'retry' })).toBeUndefined();
    expect(readRoomMessage(null)).toBeUndefined();
    expect(readRoomMessage('room')).toBeUndefined();
  });

  it('badges the view only when something waits', () => {
    expect(roomBadge(undefined)).toBeUndefined();
    expect(roomBadge(0)).toBeUndefined();
    expect(roomBadge(1)).toEqual({ value: 1, tooltip: '1 thing is waiting for you' });
    expect(roomBadge(3)).toEqual({ value: 3, tooltip: '3 things are waiting for you' });
  });
});
