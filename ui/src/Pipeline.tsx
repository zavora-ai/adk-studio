import type {
  PipelineGate, PipelinePreset, PipelineStrategy, PipelineStrategyState,
} from './api';

interface Props {
  state: PipelineStrategyState;
  busy: boolean;
  onChange: (strategy: PipelineStrategy) => void;
  onSave: () => void;
  onClose: () => void;
}

const GATES: { value: PipelineGate; label: string }[] = [
  { value: 'validate', label: 'Validation' },
  { value: 'tests', label: 'Tests' },
  { value: 'evaluation', label: 'Evaluation' },
  { value: 'approval', label: 'Approval' },
  { value: 'provenance', label: 'Provenance' },
  { value: 'protocol_smoke', label: 'Protocol smoke' },
];

const PRESETS: Record<PipelinePreset, PipelineStrategy> = {
  simple: {
    schema_version: 1, preset: 'simple', snapshot: 'on_run', emitter: 'automatic',
    build_executor: 'local', run_location: 'local', deployment_controller: 'none',
    gates: ['validate'],
  },
  platform: {
    schema_version: 1, preset: 'platform', snapshot: 'on_run', emitter: 'automatic',
    build_executor: 'enterprise', run_location: 'enterprise_preview',
    deployment_controller: 'enterprise', gates: ['validate', 'tests', 'protocol_smoke'],
  },
  governed: {
    schema_version: 1, preset: 'governed', snapshot: 'on_release', emitter: 'automatic',
    build_executor: 'enterprise', run_location: 'enterprise_preview',
    deployment_controller: 'enterprise',
    gates: ['validate', 'tests', 'evaluation', 'approval', 'provenance', 'protocol_smoke'],
  },
  external: {
    schema_version: 1, preset: 'external', snapshot: 'manual', emitter: 'automatic',
    build_executor: 'external', run_location: 'external', deployment_controller: 'external',
    gates: ['validate', 'provenance', 'protocol_smoke'],
  },
};

export function Pipeline({ state, busy, onChange, onSave, onClose }: Props) {
  const strategy = state.strategy;
  const field = <K extends keyof PipelineStrategy>(key: K, value: PipelineStrategy[K]) =>
    onChange({ ...strategy, [key]: value });
  const toggleGate = (gate: PipelineGate) => field(
    'gates',
    strategy.gates.includes(gate)
      ? strategy.gates.filter((candidate) => candidate !== gate)
      : [...strategy.gates, gate],
  );

  return (
    <div className="modal-backdrop" onMouseDown={onClose}>
      <div className="modal pipeline-modal" role="dialog" aria-modal="true"
        aria-label="Advanced pipeline" onMouseDown={(event) => event.stopPropagation()}>
        <div className="modal-head">
          <div>
            <h3>Advanced pipeline</h3>
            <p className="hint">Editable defaults. Save → Run remains available with Simple.</p>
          </div>
          <button className="iconbtn" onClick={onClose} aria-label="Close">×</button>
        </div>
        <div className="modal-body pipeline-body">
          <label>
            Starting preset
            <select value={strategy.preset} onChange={(event) => {
              const preset = event.target.value as PipelinePreset;
              onChange({ ...PRESETS[preset] });
            }}>
              <option value="simple">Simple</option>
              <option value="platform">Platform</option>
              <option value="governed">Governed</option>
              <option value="external">External CI/CD</option>
            </select>
          </label>
          <div className="pipeline-grid">
            <label>Snapshot
              <select value={strategy.snapshot} onChange={(event) => field('snapshot', event.target.value as PipelineStrategy['snapshot'])}>
                <option value="on_run">On run</option><option value="on_release">On release</option><option value="manual">Manual</option>
              </select>
            </label>
            <label>Emitter
              <select value={strategy.emitter} onChange={(event) => field('emitter', event.target.value as PipelineStrategy['emitter'])}>
                <option value="automatic">Automatic</option><option value="managed_definition">Managed definition</option><option value="native_rust">Native Rust</option>
              </select>
            </label>
            <label>Build executor
              <select value={strategy.build_executor} onChange={(event) => field('build_executor', event.target.value as PipelineStrategy['build_executor'])}>
                <option value="local">Local</option><option value="enterprise">Enterprise worker</option><option value="external">External CI/CD</option>
              </select>
            </label>
            <label>Run location
              <select value={strategy.run_location} onChange={(event) => field('run_location', event.target.value as PipelineStrategy['run_location'])}>
                <option value="local">Local</option><option value="enterprise_preview">Enterprise Preview</option><option value="external">External</option>
              </select>
            </label>
            <label>Deployment controller
              <select value={strategy.deployment_controller} onChange={(event) => field('deployment_controller', event.target.value as PipelineStrategy['deployment_controller'])}>
                <option value="none">None</option><option value="enterprise">Enterprise</option><option value="external">External</option>
              </select>
            </label>
          </div>
          <fieldset className="pipeline-gates">
            <legend>Required gates</legend>
            {GATES.map((gate) => <label key={gate.value}>
              <input type="checkbox" checked={strategy.gates.includes(gate.value)}
                onChange={() => toggleGate(gate.value)} /> {gate.label}
            </label>)}
          </fieldset>
          <p className="hint mono">Pipeline revision {state.revision}. These choices do not change the executable snapshot checksum.</p>
        </div>
        <div className="modal-actions">
          <button className="btn" onClick={onClose}>Cancel</button>
          <button className="btn primary" disabled={busy} onClick={onSave}>Save pipeline</button>
        </div>
      </div>
    </div>
  );
}
