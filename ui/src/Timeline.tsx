/** Recorded execution timeline with state scrubbing and a planned-order fallback. */

import { useEffect, useMemo, useState } from 'react';
import { plannedOrder } from './order';
import type { ExecutionModel } from './execution';
import type { Project } from './types';

interface Props {
  project: Project;
  workflow: string | null;
  execution: ExecutionModel;
}

export function Timeline({ project, workflow, execution }: Props) {
  const [selectedSequence, setSelectedSequence] = useState<number | null>(null);
  const key = workflow ?? project.team.members[0]?.workflow ?? 'main';
  const wf = project.workflows[key];
  const selected = useMemo(() => {
    if (execution.snapshots.length === 0) return null;
    if (selectedSequence === null) return execution.snapshots.at(-1) ?? null;
    return [...execution.snapshots].reverse().find((snapshot) => snapshot.sequence <= selectedSequence) ?? execution.snapshots[0] ?? null;
  }, [execution.snapshots, selectedSequence]);

  useEffect(() => {
    if (execution.snapshots.length) setSelectedSequence(execution.snapshots.at(-1)!.sequence);
  }, [execution.snapshots.length]);

  if (!wf) return <div className="empty">No workflow in scope.</div>;

  if (execution.visits.length || execution.snapshots.length) {
    return <div className="recorded-timeline">
      <div className="timeline-head">
        <div><b>Execution timeline</b><span>{execution.visits.length} node visits · {execution.snapshots.length} state snapshots</span></div>
        <span className={`run-state ${execution.status}`}>{execution.status}</span>
      </div>
      <div className="timeline-track" role="list" aria-label="Recorded execution">
        {execution.visits.map((visit, index) => (
          <button key={visit.id} role="listitem"
            className={`timeline-visit${selectedSequence === visit.endSequence || selectedSequence === visit.startSequence ? ' selected' : ''}`}
            onClick={() => setSelectedSequence(visit.endSequence ?? visit.startSequence)}>
            <span className="step">{index + 1}</span><b>{visit.label}</b>
            <span>{visit.passedThrough ? 'passed through' : visit.endSequence === undefined ? 'running' : visit.durationMs === undefined ? 'completed' : `${visit.durationMs} ms`}</span>
          </button>
        ))}
      </div>
      {execution.snapshots.length > 0 && <div className="timeline-scrubber">
        <label htmlFor="timeline-position">State history</label>
        <input id="timeline-position" type="range" min={0} max={execution.snapshots.length - 1}
          value={Math.max(0, execution.snapshots.findIndex((snapshot) => snapshot.id === selected?.id))}
          onChange={(event) => setSelectedSequence(execution.snapshots[Number(event.target.value)]?.sequence ?? null)} />
        <span className="mono">{selected?.label}</span>
      </div>}
      <div className="timeline-state-grid">
        <div><h4>Changed values</h4><pre>{selected ? JSON.stringify(selected.delta, null, 2) : 'No state changes recorded.'}</pre></div>
        <div><h4>State at this point</h4><pre>{selected ? JSON.stringify(selected.state, null, 2) : JSON.stringify(execution.state, null, 2)}</pre></div>
      </div>
    </div>;
  }

  const steps = plannedOrder(wf);
  if (steps === null) return <p className="hint warn">This workflow has a cycle. Run it to record the actual route and loop iterations.</p>;
  return <>
    <p className="hint">No run has been recorded yet. This is the planned graph order; Run will replace it with the nodes and state actually observed.</p>
    <ol className="order planned">
      {steps.map((step) => <li key={step.node} className={step.parallel ? 'par' : ''}>
        <span className="ord-label">{step.label}</span><span className="ord-kind">{step.kind}</span>
        {step.consumes.length > 0 && <span className="tag">← {step.consumes.join(', ')}</span>}
        {step.produces.length > 0 && <span className="tag">→ {step.produces.join(', ')}</span>}
        {step.parallel && <span className="tag">independent</span>}
      </li>)}
    </ol>
  </>;
}
