/** The project's tests as the Tests panel shows and edits them.
 *
 *  The cases themselves live in the project file (`evaluation_suites`) and
 *  travel with the rest of the authoring contract, so an edit here is saved,
 *  undone and reviewed exactly like an edit on the canvas. */

import type { AuthoringTestCase } from './generated/AuthoringTestCase';
import type { AuthoringTestSuite } from './generated/AuthoringTestSuite';

export type TestOutcome = 'passed' | 'failed' | 'not_run';

export interface CaseReport {
  id: string;
  name: string;
  outcome: TestOutcome;
  reasons: string[];
  output: string;
  regressed: boolean;
  latency_ms: number;
}

export interface SuiteReport {
  id: string;
  name: string;
  entrypoint_id: string;
  entrypoint: string;
  run_id: string | null;
  error: string | null;
  cases: CaseReport[];
}

export interface TestTotals {
  passed: number;
  failed: number;
  not_run: number;
  regressed: number;
}

export interface TestReport {
  project: { id: string; name: string; revision: number };
  totals: TestTotals;
  suites: SuiteReport[];
  /** The project revision these results are for. */
  tested_revision?: number;
  /** Read back from the workspace's saved results, not run just now. */
  from_history?: boolean;
}

export interface Entrypoint {
  id: string;
  name: string;
}

type IdFactory = () => string;

const newCase = (id: IdFactory): AuthoringTestCase => ({
  id: id(),
  name: 'New case',
  input: '',
  reply: '',
  contains: [],
  excludes: [],
  more_in_file: false,
});

/** Add a case for an entrypoint, creating its suite if this is the first. */
export function addCase(
  suites: AuthoringTestSuite[],
  entrypoint: Entrypoint,
  id: IdFactory = () => crypto.randomUUID(),
): { suites: AuthoringTestSuite[]; caseId: string } {
  const added = newCase(id);
  const existing = suites.find((suite) => suite.entrypoint_id === entrypoint.id);
  if (!existing) {
    return {
      caseId: added.id,
      suites: [...suites, { id: id(), name: `${entrypoint.name} tests`, entrypoint_id: entrypoint.id, cases: [added] }],
    };
  }
  return {
    caseId: added.id,
    suites: suites.map((suite) => (suite === existing ? { ...suite, cases: [...suite.cases, added] } : suite)),
  };
}

export function updateCase(
  suites: AuthoringTestSuite[],
  caseId: string,
  change: Partial<Omit<AuthoringTestCase, 'id' | 'more_in_file'>>,
): AuthoringTestSuite[] {
  return suites.map((suite) =>
    suite.cases.some((candidate) => candidate.id === caseId)
      ? { ...suite, cases: suite.cases.map((candidate) => (candidate.id === caseId ? { ...candidate, ...change } : candidate)) }
      : suite);
}

/** Remove a case. A suite left with none goes too: an empty suite cannot run
 *  and only earns a finding. */
export function removeCase(suites: AuthoringTestSuite[], caseId: string): AuthoringTestSuite[] {
  return suites
    .map((suite) => ({ ...suite, cases: suite.cases.filter((candidate) => candidate.id !== caseId) }))
    .filter((suite, index) => suite.cases.length > 0 || suites[index]!.cases.length === 0);
}

/** "refund, invoice" or one per line, to the list the file stores. */
export function parsePhrases(text: string): string[] {
  const seen = new Set<string>();
  return text
    .split(/[\n,]/)
    .map((phrase) => phrase.trim())
    .filter((phrase) => phrase !== '' && !seen.has(phrase) && seen.add(phrase));
}

export const showPhrases = (phrases: string[]): string => phrases.join(', ');

/** What a case checks, as a sentence. */
export function expectation(testCase: AuthoringTestCase): string {
  const quote = (phrases: string[]) => phrases.map((phrase) => `"${phrase}"`).join(', ');
  const parts: string[] = [];
  if (testCase.contains.length) parts.push(`contains ${quote(testCase.contains)}`);
  if (testCase.excludes.length) parts.push(`does not contain ${quote(testCase.excludes)}`);
  if (parts.length === 0) {
    return testCase.more_in_file
      ? 'Checks criteria written in the project file.'
      : 'Checks nothing yet: it passes whatever the reply is.';
  }
  return `Passes when the reply ${parts.join(' and ')}${testCase.more_in_file ? ', plus criteria written in the project file' : ''}.`;
}

/** "3 passed", "2 passed, 1 failed (1 regression)". */
export function summaryLine(totals: TestTotals): string {
  if (totals.passed + totals.failed + totals.not_run === 0) return 'No tests ran';
  const parts: string[] = [];
  if (totals.passed) parts.push(`${totals.passed} passed`);
  if (totals.failed) parts.push(`${totals.failed} failed`);
  if (totals.not_run) parts.push(`${totals.not_run} not run`);
  const regressions = totals.regressed
    ? ` (${totals.regressed} regression${totals.regressed === 1 ? '' : 's'})`
    : '';
  return parts.join(', ') + regressions;
}

/** The dock tab's count: "3/3", or nothing before a run. */
export function tabCount(report: TestReport | null): string | undefined {
  if (!report) return undefined;
  const total = report.totals.passed + report.totals.failed + report.totals.not_run;
  return total === 0 ? undefined : `${report.totals.passed}/${total}`;
}

export function caseResult(report: TestReport | null, caseId: string): CaseReport | undefined {
  for (const suite of report?.suites ?? []) {
    const found = suite.cases.find((candidate) => candidate.id === caseId);
    if (found) return found;
  }
  return undefined;
}

const BASE = '/api/v1/studio';

async function post<T>(path: string, body?: unknown): Promise<T> {
  const response = await fetch(BASE + path, {
    method: 'POST',
    credentials: 'include',
    headers: { 'content-type': 'application/json' },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
  const text = await response.text();
  if (!response.ok) {
    let reason = `request failed (${response.status})`;
    try {
      const parsed = JSON.parse(text) as { error?: unknown; message?: unknown };
      if (typeof parsed.message === 'string') reason = parsed.message;
      else if (typeof parsed.error === 'string') reason = parsed.error;
    } catch { /* keep the status */ }
    throw new Error(reason);
  }
  return JSON.parse(text) as T;
}

async function get<T>(path: string): Promise<T> {
  const response = await fetch(BASE + path, { credentials: 'include' });
  if (!response.ok) throw new Error(`request failed (${response.status})`);
  return response.json() as Promise<T>;
}

export const testsApi = {
  /** The newest saved results, or null when the tests never ran. Runs nothing. */
  latest: (projectId: string) => get<TestReport | null>(`/projects/${projectId}/test-runs/latest`),
  /** Run every suite with its scripted replies. Builds the project first if needed. */
  run: (projectId: string) => post<TestReport>(`/projects/${projectId}/test-runs`),
  /** Make one suite's run the baseline later runs are compared with. */
  setBaseline: (projectId: string, suiteId: string, runId: string) =>
    post<unknown>(`/projects/${projectId}/evaluation-suites/${suiteId}/baseline`, { run_id: runId }),
};
