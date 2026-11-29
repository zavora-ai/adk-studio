import { describe, expect, it } from 'vitest';
import { belongsToHost, type KeyPress } from './embedKeys';

const press = (key: string, mods: Partial<KeyPress> = {}): KeyPress => ({
  key, code: '', keyCode: 0, altKey: false, ctrlKey: false, metaKey: false, shiftKey: false, repeat: false, ...mods,
});

describe('keys handed back to the host editor', () => {
  it('sends function keys and editor chords', () => {
    expect(belongsToHost(press('F1'), false)).toBe(true);
    expect(belongsToHost(press('p', { metaKey: true }), false)).toBe(true);
    expect(belongsToHost(press('P', { ctrlKey: true, shiftKey: true }), false)).toBe(true);
    expect(belongsToHost(press('b', { metaKey: true }), false)).toBe(true);
    expect(belongsToHost(press('`', { ctrlKey: true }), false)).toBe(true);
  });

  it('keeps typing and the chords the canvas owns', () => {
    expect(belongsToHost(press('a'), false)).toBe(false);
    expect(belongsToHost(press('Enter'), false)).toBe(false);
    expect(belongsToHost(press('F13'), false)).toBe(false);
    for (const key of ['z', 'Z', 'y', 's', 'c', 'v', 'x', 'a']) {
      expect(belongsToHost(press(key, { metaKey: true }), false)).toBe(false);
      expect(belongsToHost(press(key, { ctrlKey: true }), false)).toBe(false);
    }
  });

  it('keeps anything the page already acted on, and bare modifiers', () => {
    expect(belongsToHost(press('k', { metaKey: true }), true)).toBe(false);
    expect(belongsToHost(press('F1'), true)).toBe(false);
    expect(belongsToHost(press('Meta', { metaKey: true }), false)).toBe(false);
    expect(belongsToHost(press('Control', { ctrlKey: true }), false)).toBe(false);
  });
});
