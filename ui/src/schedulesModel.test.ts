import { describe, expect, it } from 'vitest';
import { cronFor } from './schedulesModel';

describe('a schedule from a preset', () => {
  it('turns a preset and a time into five cron fields', () => {
    expect(cronFor('weekdays', '09:00', 1, '')).toBe('0 9 * * 1-5');
    expect(cronFor('daily', '7:30', 1, '')).toBe('30 7 * * *');
    expect(cronFor('weekly', '08:15', 0, '')).toBe('15 8 * * 0');
    expect(cronFor('hourly', '', 1, '')).toBe('0 * * * *');
  });

  it('refuses what is not a time or not five fields', () => {
    expect(cronFor('daily', '25:00', 1, '')).toBeNull();
    expect(cronFor('daily', 'noon', 1, '')).toBeNull();
    expect(cronFor('custom', '', 1, '0 9 * *')).toBeNull();
    expect(cronFor('custom', '', 1, ' 0 9 * * 1-5 ')).toBe('0 9 * * 1-5');
  });
});
