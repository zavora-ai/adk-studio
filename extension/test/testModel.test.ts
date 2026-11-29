import { describe, expect, it } from 'vitest';
import { failureText, readReport, readSuites } from '../src/core/testModel';

describe('tests in a project file', () => {
  it('lists suites and cases with where they are', () => {
    const text = JSON.stringify({
      evaluation_suites: [
        { id: 's1', name: 'Chat first test', cases: [{ id: 'c1', name: 'Answers a greeting' }, { id: 'c2', name: ' ' }] },
        { name: 'no id' },
        { id: 's3', cases: 'oops' },
      ],
    });
    expect(readSuites(text)).toEqual([
      {
        id: 's1', name: 'Chat first test', path: 'evaluation_suites[0]',
        cases: [
          { id: 'c1', name: 'Answers a greeting', path: 'evaluation_suites[0].cases[0]' },
          { id: 'c2', name: 'Case 2', path: 'evaluation_suites[0].cases[1]' },
        ],
      },
      { id: 's3', name: 'Suite 3', path: 'evaluation_suites[2]', cases: [] },
    ]);
  });

  it('has none in a file that does not parse or has no suites', () => {
    expect(readSuites('{')).toEqual([]);
    expect(readSuites('{"evaluation_suites": {}}')).toEqual([]);
    expect(readSuites('[]')).toEqual([]);
  });
});

describe('a test run report', () => {
  const report = {
    suites: [
      {
        id: 's1', error: null,
        cases: [
          { id: 'c1', outcome: 'passed', reasons: [], output: 'Hello!', regressed: false, latency_ms: 12 },
          { id: 'c2', outcome: 'failed', reasons: ['The reply does not contain "refund".'], output: ' Hi \n', regressed: true, latency_ms: 9 },
          { id: 'c3', outcome: 'not_run', reasons: ['This case has no scripted reply.'], output: '' },
          { outcome: 'passed' },
        ],
      },
      { id: 's2', error: 'The project could not be built.', cases: [] },
    ],
  };

  it('is read by case and by suite', () => {
    const results = readReport(report);
    expect(results.cases.get('c1')).toEqual({ outcome: 'passed', reasons: [], output: 'Hello!', regressed: false, durationMs: 12 });
    expect(results.cases.get('c3')?.outcome).toBe('not_run');
    expect(results.cases.size).toBe(3);
    expect(results.suiteErrors).toEqual(new Map([['s2', 'The project could not be built.']]));
    expect(readReport('nope').cases.size).toBe(0);
  });

  it('explains a failure with the reason, the regression and the reply', () => {
    expect(failureText(readReport(report).cases.get('c2')!)).toBe(
      'Regression: this passed in the baseline run.\nThe reply does not contain "refund".\n\nThe reply was:\nHi',
    );
    expect(failureText({ outcome: 'failed', reasons: [], output: '', regressed: false, durationMs: undefined }))
      .toBe('The case failed.');
  });
});
