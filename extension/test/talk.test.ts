import { describe, expect, it } from 'vitest';
import { talkArgs, talkTerminalName } from '../src/core/talk';

describe('talking to an agent in a terminal', () => {
  it('runs the project by its folder in its workspace', () => {
    expect(talkArgs('/work/space', 'front-desk')).toEqual(['--dir', '/work/space', 'run', 'front-desk']);
  });

  it('names the terminal after the project, briefly', () => {
    expect(talkTerminalName('Front desk')).toBe('Talk: Front desk');
    expect(talkTerminalName('  ')).toBe('Talk: agent');
    expect(talkTerminalName('A very long project name that keeps going on')).toBe('Talk: A very long project name that k…');
  });
});
