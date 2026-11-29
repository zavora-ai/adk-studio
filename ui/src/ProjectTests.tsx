import { useEffect, useState } from 'react';
import { Icon } from './Icon';
import type { AuthoringTestCase } from './generated/AuthoringTestCase';
import type { AuthoringTestSuite } from './generated/AuthoringTestSuite';
import {
  addCase, caseResult, expectation, parsePhrases, removeCase, showPhrases, summaryLine, updateCase,
  type Entrypoint, type TestReport,
} from './testsModel';

interface Props {
  suites: AuthoringTestSuite[];
  entrypoints: Entrypoint[];
  report: TestReport | null;
  /** The project changed after `report` was produced. */
  stale: boolean;
  running: boolean;
  /** Why the last run or baseline could not happen at all. */
  failure: string | null;
  baselineSet: boolean;
  onChange: (suites: AuthoringTestSuite[]) => void;
  onRun: () => void;
  onBaseline: () => void;
}

/** A text field that keeps what is being typed and commits a parsed list, so
 *  a trailing comma does not vanish under the caret. */
function Phrases({ label, hint, value, onCommit }: {
  label: string; hint: string; value: string[]; onCommit: (next: string[]) => void;
}) {
  const [text, setText] = useState(showPhrases(value));
  const shown = showPhrases(value);
  useEffect(() => {
    setText((current) => (showPhrases(parsePhrases(current)) === shown ? current : shown));
  }, [shown]);
  return (
    <div className="field">
      <label>{label}</label>
      <input
        value={text}
        placeholder={hint}
        onChange={(event) => {
          setText(event.target.value);
          onCommit(parsePhrases(event.target.value));
        }}
      />
    </div>
  );
}

function StatusMark({ outcome }: { outcome: 'passed' | 'failed' | 'not_run' | undefined }) {
  if (outcome === 'passed') return <span className="pt-mark pass" aria-label="Passed"><Icon name="check" size={11} /></span>;
  if (outcome === 'failed') return <span className="pt-mark fail" aria-label="Failed"><Icon name="close" size={11} /></span>;
  if (outcome === 'not_run') return <span className="pt-mark skip" aria-label="Not run"><Icon name="minus" size={11} /></span>;
  return <span className="pt-mark" aria-label="Not run yet" />;
}

export function ProjectTests({
  suites, entrypoints, report, stale, running, failure, baselineSet, onChange, onRun, onBaseline,
}: Props) {
  const cases = suites.flatMap((suite) => suite.cases);
  const [selected, setSelected] = useState<string | null>(null);
  const current = cases.find((candidate) => candidate.id === selected) ?? cases[0] ?? null;
  const name = (id: string) => entrypoints.find((entrypoint) => entrypoint.id === id)?.name ?? 'Removed entrypoint';
  const untested = entrypoints.filter((entrypoint) => !suites.some((suite) => suite.entrypoint_id === entrypoint.id));
  const add = (entrypoint: Entrypoint) => {
    const next = addCase(suites, entrypoint);
    onChange(next.suites);
    setSelected(next.caseId);
  };
  const change = (testCase: AuthoringTestCase, patch: Parameters<typeof updateCase>[2]) =>
    onChange(updateCase(suites, testCase.id, patch));
  const result = current ? caseResult(report, current.id) : undefined;
  const canBaseline = !!report && !stale && report.suites.some((suite) => suite.run_id) && report.totals.failed === 0
    && report.totals.not_run === 0;

  if (entrypoints.length === 0) {
    return (
      <div className="pt-empty">
        <b>Nothing to test yet</b>
        <p className="hint">A test sends a message to one of the project's entrypoints. Add a trigger and connect it to an agent first.</p>
      </div>
    );
  }

  return (
    <div className="pt">
      <div className="pt-bar">
        {running ? (
          <span className="pt-summary running" role="status">
            <span className="working-dot" /> Running the tests. The first run builds the project, which can take a minute.
          </span>
        ) : report ? (
          <span className={`pt-summary${report.totals.failed ? ' fail' : report.totals.not_run ? ' skip' : ' pass'}`} role="status">
            {summaryLine(report.totals)}
            {stale && <em> · edited since this run</em>}
            {report.from_history && !stale && <em> · from your last session</em>}
            {baselineSet && !stale && <em> · this run is the baseline</em>}
          </span>
        ) : (
          <span className="pt-summary">
            {cases.length === 0 ? 'No tests yet' : `${cases.length === 1 ? '1 test' : `${cases.length} tests`}, not run yet`}
            <em> · scripted replies, so no provider key and no cost</em>
          </span>
        )}
        <span className="pt-actions">
          <button
            className="btn"
            onClick={onBaseline}
            disabled={running || !canBaseline || baselineSet}
            title={canBaseline
              ? 'Later runs are compared with this one; a test that passes here and fails later is marked as a regression'
              : 'Available after a run in which every test passes'}
          >
            <Icon name="flag" size={12} /> Set as baseline
          </button>
          <button className="btn primary" onClick={onRun} disabled={running || cases.length === 0}>
            <Icon name="run" size={12} /> {running ? 'Running' : 'Run tests'}
          </button>
        </span>
      </div>
      {failure && <div className="pt-failure" role="alert">{failure}</div>}

      {cases.length === 0 ? (
        <div className="pt-empty">
          <b>Give the project its first test</b>
          <p className="hint">
            A test is something a person says, the reply a scripted model gives, and words the answer must contain.
            Add one here, ask the Builder ("add tests for the billing route"), or write it under
            <code> evaluation_suites </code> in the project file.
          </p>
          <div className="pt-add">
            {entrypoints.map((entrypoint) => (
              <button key={entrypoint.id} className="btn" onClick={() => add(entrypoint)}>
                <Icon name="plus" size={12} /> Add a test for {entrypoint.name}
              </button>
            ))}
          </div>
        </div>
      ) : (
        <div className="pt-body">
          <div className="pt-list">
            {suites.map((suite) => {
              const suiteReport = report?.suites.find((candidate) => candidate.id === suite.id);
              return (
                <div key={suite.id} className="pt-suite">
                  <div className="pt-suite-head">
                    <Icon name="trigger" size={12} />
                    <span>{name(suite.entrypoint_id)}</span>
                    <button
                      className="pt-icon"
                      title={`Add a test for ${name(suite.entrypoint_id)}`}
                      aria-label={`Add a test for ${name(suite.entrypoint_id)}`}
                      onClick={() => add({ id: suite.entrypoint_id, name: name(suite.entrypoint_id) })}
                    >
                      <Icon name="plus" size={12} />
                    </button>
                  </div>
                  {suiteReport?.error && !stale && <div className="pt-reason">{suiteReport.error}</div>}
                  {suite.cases.map((testCase) => {
                    const outcome = stale ? undefined : caseResult(report, testCase.id);
                    return (
                      <button
                        key={testCase.id}
                        className={`pt-case${current?.id === testCase.id ? ' on' : ''}`}
                        aria-pressed={current?.id === testCase.id}
                        onClick={() => setSelected(testCase.id)}
                      >
                        <StatusMark outcome={outcome?.outcome} />
                        <span className="pt-case-text">
                          <b>{testCase.name || 'Unnamed case'}</b>
                          {outcome?.regressed && <span className="pt-tag">regression</span>}
                          <span className="pt-in">{testCase.input || 'No message yet'}</span>
                          {outcome && outcome.outcome !== 'passed' && outcome.reasons[0] && (
                            <span className="pt-why">{outcome.reasons[0]}</span>
                          )}
                        </span>
                      </button>
                    );
                  })}
                </div>
              );
            })}
            {untested.map((entrypoint) => (
              <button key={entrypoint.id} className="pt-untested" onClick={() => add(entrypoint)}>
                <Icon name="plus" size={12} /> Add a test for {entrypoint.name}
                <span>not tested yet</span>
              </button>
            ))}
          </div>

          {current && (
            <div className="pt-detail" key={current.id}>
              <div className="pt-detail-head">
                <input
                  className="pt-name"
                  aria-label="Test name"
                  value={current.name}
                  onChange={(event) => change(current, { name: event.target.value })}
                />
                <button
                  className="pt-icon"
                  title="Delete this test"
                  aria-label="Delete this test"
                  onClick={() => { onChange(removeCase(suites, current.id)); setSelected(null); }}
                >
                  <Icon name="trash" size={13} />
                </button>
              </div>
              {result && !stale && result.outcome !== 'passed' && (
                <div className={`pt-verdict ${result.outcome === 'failed' ? 'fail' : 'skip'}`}>
                  <b>{result.outcome === 'failed' ? (result.regressed ? 'Failed, and it passed in the baseline' : 'Failed') : 'Not run'}</b>
                  {result.reasons.map((reason) => <span key={reason}>{reason}</span>)}
                  {result.outcome === 'failed' && result.output && <span className="pt-out">The reply was: {result.output}</span>}
                </div>
              )}
              {result && !stale && result.outcome === 'passed' && (
                <div className="pt-verdict pass"><b>Passed</b><span className="pt-out">The reply was: {result.output}</span></div>
              )}
              <div className="pt-fields">
                <div className="field">
                  <label>The person says</label>
                  <textarea
                    value={current.input}
                    placeholder="I was charged twice on my last invoice."
                    onChange={(event) => change(current, { input: event.target.value })}
                  />
                </div>
                <div className="field">
                  <label>Scripted model reply</label>
                  <textarea
                    value={current.reply ?? ''}
                    placeholder="What the model is scripted to answer, so the test needs no provider key."
                    onChange={(event) => change(current, { reply: event.target.value })}
                  />
                </div>
                <Phrases
                  label="Reply must contain"
                  hint="invoice, refund"
                  value={current.contains}
                  onCommit={(contains) => change(current, { contains })}
                />
                <Phrases
                  label="Reply must not contain"
                  hint="password"
                  value={current.excludes}
                  onCommit={(excludes) => change(current, { excludes })}
                />
              </div>
              <p className="hint">{expectation(current)}</p>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
