import { describe, expect, it } from 'vitest';
import {
  addCase, caseResult, expectation, parsePhrases, removeCase, summaryLine, tabCount, updateCase,
  type TestReport,
} from './testsModel';

const ids = () => {
  let next = 0;
  return () => `id-${(next += 1)}`;
};
const chat = { id: 'entry-1', name: 'Chat' };

describe('editing tests', () => {
  it('creates a suite for the first case of an entrypoint and reuses it after', () => {
    const id = ids();
    const first = addCase([], chat, id);
    expect(first.suites).toEqual([{
      id: 'id-2', name: 'Chat tests', entrypoint_id: 'entry-1',
      cases: [{ id: 'id-1', name: 'New case', input: '', reply: '', contains: [], excludes: [], more_in_file: false }],
    }]);
    const second = addCase(first.suites, chat, id);
    expect(second.suites).toHaveLength(1);
    expect(second.suites[0]!.cases.map((c) => c.id)).toEqual(['id-1', 'id-3']);
    expect(second.caseId).toBe('id-3');
  });

  it('changes one case and leaves the others as they were', () => {
    const id = ids();
    const { suites } = addCase(addCase([], chat, id).suites, chat, id);
    const changed = updateCase(suites, 'id-3', { input: 'Where is my refund?', contains: ['refund'] });
    expect(changed[0]!.cases[0]).toBe(suites[0]!.cases[0]);
    expect(changed[0]!.cases[1]).toMatchObject({ input: 'Where is my refund?', contains: ['refund'] });
  });

  it('removes a suite with its last case', () => {
    const id = ids();
    const { suites } = addCase(addCase([], chat, id).suites, chat, id);
    const one = removeCase(suites, 'id-1');
    expect(one[0]!.cases.map((c) => c.id)).toEqual(['id-3']);
    expect(removeCase(one, 'id-3')).toEqual([]);
  });

  it('reads phrases typed with commas or line breaks, once each', () => {
    expect(parsePhrases(' refund, invoice\nrefund ,, ')).toEqual(['refund', 'invoice']);
    expect(parsePhrases('')).toEqual([]);
  });
});

describe('describing tests', () => {
  const base = { id: 'c', name: 'n', input: '', reply: '', contains: [], excludes: [], more_in_file: false };

  it('says what a case checks', () => {
    expect(expectation({ ...base, contains: ['refund'], excludes: ['password'] }))
      .toBe('Passes when the reply contains "refund" and does not contain "password".');
    expect(expectation(base)).toBe('Checks nothing yet: it passes whatever the reply is.');
    expect(expectation({ ...base, more_in_file: true })).toBe('Checks criteria written in the project file.');
    expect(expectation({ ...base, contains: ['a'], more_in_file: true }))
      .toBe('Passes when the reply contains "a", plus criteria written in the project file.');
  });

  it('summarises a run', () => {
    expect(summaryLine({ passed: 3, failed: 0, not_run: 0, regressed: 0 })).toBe('3 passed');
    expect(summaryLine({ passed: 2, failed: 1, not_run: 1, regressed: 1 }))
      .toBe('2 passed, 1 failed, 1 not run (1 regression)');
    expect(summaryLine({ passed: 0, failed: 0, not_run: 0, regressed: 0 })).toBe('No tests ran');
  });

  it('finds a case in a report and counts for the tab', () => {
    const report: TestReport = {
      project: { id: 'p', name: 'Desk', revision: 2 },
      totals: { passed: 1, failed: 1, not_run: 0, regressed: 0 },
      suites: [{
        id: 's', name: 'Chat tests', entrypoint_id: 'entry-1', entrypoint: 'Chat', run_id: 'r', error: null,
        cases: [
          { id: 'a', name: 'A', outcome: 'passed', reasons: [], output: 'hi', regressed: false, latency_ms: 4 },
          { id: 'b', name: 'B', outcome: 'failed', reasons: ['The reply does not contain "x".'], output: 'hi', regressed: false, latency_ms: 4 },
        ],
      }],
    };
    expect(caseResult(report, 'b')?.reasons).toEqual(['The reply does not contain "x".']);
    expect(caseResult(report, 'zz')).toBeUndefined();
    expect(caseResult(null, 'a')).toBeUndefined();
    expect(tabCount(report)).toBe('1/2');
    expect(tabCount(null)).toBeUndefined();
  });
});
