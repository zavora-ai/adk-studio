/** A project's tests as the editor's Testing view shows them, and the reading
 *  of a test run's report. Pure, so it is tested without an editor. */

export interface CaseEntry {
  id: string;
  name: string;
  /** Where the case is in the project file, for locatePath. */
  path: string;
}

export interface SuiteEntry {
  id: string;
  name: string;
  path: string;
  cases: CaseEntry[];
}

function record(value: unknown): Record<string, unknown> | undefined {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : undefined;
}

const text = (value: unknown, fallback: string): string =>
  typeof value === 'string' && value.trim() !== '' ? value : fallback;

/** The suites and cases written in a project file. A file that does not parse has none. */
export function readSuites(projectText: string): SuiteEntry[] {
  let document: unknown;
  try {
    document = JSON.parse(projectText);
  } catch {
    return [];
  }
  const suites = record(document)?.evaluation_suites;
  if (!Array.isArray(suites)) {
    return [];
  }
  const entries: SuiteEntry[] = [];
  suites.forEach((raw, suiteIndex) => {
    const suite = record(raw);
    if (suite === undefined || typeof suite.id !== 'string') {
      return;
    }
    const path = `evaluation_suites[${suiteIndex}]`;
    const cases: CaseEntry[] = [];
    (Array.isArray(suite.cases) ? suite.cases : []).forEach((rawCase, caseIndex) => {
      const entry = record(rawCase);
      if (entry !== undefined && typeof entry.id === 'string') {
        cases.push({
          id: entry.id,
          name: text(entry.name, `Case ${caseIndex + 1}`),
          path: `${path}.cases[${caseIndex}]`,
        });
      }
    });
    entries.push({ id: suite.id, name: text(suite.name, `Suite ${suiteIndex + 1}`), path, cases });
  });
  return entries;
}

export type CaseOutcome = 'passed' | 'failed' | 'not_run';

export interface CaseResult {
  outcome: CaseOutcome;
  reasons: string[];
  output: string;
  regressed: boolean;
  durationMs: number | undefined;
}

export interface RunResults {
  /** By case id. */
  cases: Map<string, CaseResult>;
  /** By suite id: why the suite could not be started. */
  suiteErrors: Map<string, string>;
}

/** Read the server's test report. Anything it does not recognise is left out. */
export function readReport(body: unknown): RunResults {
  const results: RunResults = { cases: new Map(), suiteErrors: new Map() };
  const suites = record(body)?.suites;
  for (const rawSuite of Array.isArray(suites) ? suites : []) {
    const suite = record(rawSuite);
    if (suite === undefined) {
      continue;
    }
    if (typeof suite.id === 'string' && typeof suite.error === 'string' && suite.error !== '') {
      results.suiteErrors.set(suite.id, suite.error);
    }
    for (const rawCase of Array.isArray(suite.cases) ? suite.cases : []) {
      const entry = record(rawCase);
      if (entry === undefined || typeof entry.id !== 'string') {
        continue;
      }
      const outcome: CaseOutcome =
        entry.outcome === 'passed' ? 'passed' : entry.outcome === 'failed' ? 'failed' : 'not_run';
      results.cases.set(entry.id, {
        outcome,
        reasons: Array.isArray(entry.reasons)
          ? entry.reasons.filter((reason): reason is string => typeof reason === 'string')
          : [],
        output: typeof entry.output === 'string' ? entry.output : '',
        regressed: entry.regressed === true,
        durationMs: typeof entry.latency_ms === 'number' ? entry.latency_ms : undefined,
      });
    }
  }
  return results;
}

/** What to show for a case that failed. */
export function failureText(result: CaseResult): string {
  const reasons = result.reasons.length > 0 ? result.reasons.join('\n') : 'The case failed.';
  const lead = result.regressed ? `Regression: this passed in the baseline run.\n${reasons}` : reasons;
  return result.output.trim() === '' ? lead : `${lead}\n\nThe reply was:\n${result.output.trim()}`;
}
