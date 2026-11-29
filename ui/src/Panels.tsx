/** The right-hand panes: findings, project services, and verification. */

import type { CaseRun, Finding, Project, ProjectServices } from './types';

/* ---------- Findings ---------- */

export function Findings({ findings }: { findings: Finding[] }) {
  if (findings.length === 0) {
    return <div className="empty">Nothing outstanding. Errors and warnings appear here as you build.</div>;
  }
  return (
    <div>
      {findings.map((f, i) => (
        <div key={i} className={`finding ${f.severity}`}>
          <span className="code">
            {f.code}
            {f.node ? ` · ${f.workflow}/${f.node}` : f.member ? ` · ${f.member}` : ''}
          </span>
          {f.message}
        </div>
      ))}
    </div>
  );
}

/* ---------- Project services ---------- */

interface ServiceOption {
  value: string;
  title: string;
  body: string;
}

const ARTIFACT: ServiceOption[] = [
  { value: 'none', title: 'Not configured', body: 'Any artifact tool errors on its first call.' },
  { value: 'in_memory', title: 'In-memory', body: 'Lives for the process. Fine for a preview run.' },
  { value: 'file', title: 'Local directory', body: 'FileArtifactService over ./artifacts. Works offline; never sees platform artifacts.' },
  { value: 'platform', title: 'Platform store', body: 'The workspace S3 store. Needs an ArtifactService the crate does not ship.' },
];

const MEMORY: ServiceOption[] = [
  { value: 'none', title: 'Not configured', body: 'No cross-session recall.' },
  { value: 'in_memory', title: 'In-memory', body: 'Per-process and non-durable — the managed runtime default.' },
  { value: 'postgres', title: 'Postgres', body: 'Durable recall across sessions.' },
];

const RAG: ServiceOption[] = [
  { value: 'none', title: 'Not configured', body: 'A retriever would query an index nothing populated.' },
  { value: 'in_memory', title: 'In-memory', body: 'InMemoryVectorStore. No infrastructure; reindexed every run.' },
  { value: 'pg_vector', title: 'pgvector', body: 'Shares the platform Postgres — but no migration runs CREATE EXTENSION vector yet.' },
];

interface ServicesProps {
  project: Project;
  findings: Finding[];
  onChange: (s: ProjectServices) => void;
}

export function Services({ project, findings, onChange }: ServicesProps) {
  const s = project.services;
  const unmet = findings.filter((f) => f.code === 'service_unmet');

  const group = (
    label: string,
    emit: string,
    options: ServiceOption[],
    current: string,
    apply: (v: string) => ProjectServices,
    need: string,
  ) => {
    const asked = unmet.filter((f) => f.message.includes(need));
    return (
      <div className="section" key={label}>
        <h4>
          {label}
          <span className="emit">{emit}</span>
        </h4>
        {asked.length > 0 && (
          <p className="hint warn">
            {asked.length} node(s) need this:{' '}
            {[...new Set(asked.map((f) => f.node ?? '—'))].join(', ')}
          </p>
        )}
        <div className="opts">
          {options.map((o) => (
            <button
              key={o.value}
              className="opt"
              aria-pressed={current === o.value}
              onClick={() => onChange(apply(o.value))}
            >
              <b>{o.title}</b>
              <span>{o.body}</span>
            </button>
          ))}
        </div>
      </div>
    );
  };

  return (
    <div>
      {group('Artifact store', '.artifact_service(…)', ARTIFACT, s.artifact,
        (v) => ({ ...s, artifact: v as ProjectServices['artifact'] }), 'artifact store')}

      {group('Retrieval index', 'RagPipeline + RagTool', RAG, s.rag?.store ?? 'none',
        (v) => v === 'none'
          ? { ...s, rag: null }
          : {
              ...s,
              rag: {
                store: v as 'in_memory' | 'pg_vector',
                config: s.rag?.config ?? { chunk_size: 512, chunk_overlap: 100, top_k: 10, similarity_threshold: 0 },
                embedder: s.rag?.embedder ?? 'gemini',
              },
            },
        'retrieval index')}

      {s.rag && (
        <div className="section">
          <h4>Retrieval config<span className="emit">RagConfig</span></h4>
          <div className="opts">
            {([
              ['chunk_size', 'Chunk size'],
              ['chunk_overlap', 'Overlap'],
              ['top_k', 'Top K'],
              ['similarity_threshold', 'Min score'],
            ] as const).map(([field, label]) => (
              <div className="field" key={field}>
                <label htmlFor={`rag-${field}`}>{label}</label>
                <input
                  id={`rag-${field}`}
                  type="number"
                  step={field === 'similarity_threshold' ? 0.05 : 1}
                  value={s.rag!.config[field]}
                  onChange={(e) =>
                    onChange({
                      ...s,
                      rag: { ...s.rag!, config: { ...s.rag!.config, [field]: Number(e.target.value) } },
                    })
                  }
                />
              </div>
            ))}
          </div>
          <p className="hint">
            Ingestion is a project resource, not a canvas node — a retriever node alone would
            query an index nothing populated. RagTool on an agent is the query half.
          </p>
        </div>
      )}

      {group('Memory service', '.memory(…)', MEMORY, s.memory,
        (v) => ({ ...s, memory: v as ProjectServices['memory'] }), 'memory service')}
    </div>
  );
}

/* ---------- Verification ---------- */

interface TestsProps {
  project: Project;
  run: CaseRun | null;
  busy: boolean;
  onRun: () => void;
  onBaseline: () => void;
}

const pct = (v: number) => `${Math.round(v * 100)}%`;

export function Tests({ project, run, busy, onRun, onBaseline }: TestsProps) {
  const outcome = (id: string) => run?.outcomes.find((o) => o.id === id);
  return (
    <div>
      {!run ? (
        <p className="hint">
          {project.cases.length === 1 ? '1 case' : `${project.cases.length} cases`}, not yet run.
          A case replays a scripted reply, so running it needs no provider key and costs nothing.
        </p>
      ) : (
        <>
          <div className="row">
            <span>Passing</span>
            <b style={{ color: run.passed === run.total ? 'var(--accent-success)' : 'var(--accent-warning)' }}>
              {run.passed} of {run.total}
            </b>
          </div>
          {run.unrunnable.length > 0 && (
            <div className="row">
              <span>Unrunnable</span>
              <b style={{ color: 'var(--accent-warning)' }}>{run.unrunnable.length} — cannot be judged</b>
            </div>
          )}
          <p className="hint">{run.summary}</p>
          {run.regressions.map((r, i) => (
            <div key={i} className="finding">
              <span className="code">{r.case_id} · {r.metric_name}</span>
              {pct(r.baseline_value)} → {pct(r.current_value)} (−{pct(r.delta)})
            </div>
          ))}
        </>
      )}

      <div style={{ marginTop: 12 }}>
        {project.cases.map((c) => {
          const o = outcome(c.id);
          return (
            <div key={c.id} className={`case${o ? (o.passed ? ' pass' : ' fail') : ''}`}>
              <div className="id">
                {o ? (o.passed ? '✓ ' : '✕ ') : '○ '}
                {c.id}
              </div>
              <p className="hint">{c.description}</p>
              <p className="hint">
                scripted: {c.scripted_response}
                {c.scripted_calls.length > 0 && <> · calls {c.scripted_calls.join(', ')}</>}
              </p>
              {o && o.unreachable_tools.length > 0 && (
                <div className="blocked">
                  Unrunnable — no agent can reach {o.unreachable_tools.join(', ')}, so this case
                  cannot be judged. Attach it or drop the expectation.
                </div>
              )}
              <div className="metrics">
                <span className={`metric${o ? (o.trajectory >= c.criteria.tool_trajectory ? ' g' : ' r') : ''}`}>
                  tool trajectory {o ? pct(o.trajectory) : '—'} ≥ {pct(c.criteria.tool_trajectory)}
                </span>
                <span className={`metric${o ? (o.similarity >= c.criteria.response_similarity ? ' g' : ' r') : ''}`}>
                  response similarity {o ? pct(o.similarity) : '—'} ≥ {pct(c.criteria.response_similarity)}
                </span>
                <span className="metric na">semantic match · needs a model</span>
                <span className="metric na">rubric quality · needs a model</span>
              </div>
            </div>
          );
        })}
        {project.cases.length === 0 && (
          <div className="empty">No cases yet. A case is an input, a scripted reply, and what you expect.</div>
        )}
      </div>

      <div className="actions">
        <button className="btn" onClick={onBaseline} disabled={busy || project.cases.length === 0}>
          Set baseline
        </button>
        <button className="btn primary" onClick={onRun} disabled={busy || project.cases.length === 0}>
          Run cases
        </button>
      </div>
    </div>
  );
}
