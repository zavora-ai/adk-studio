import { useEffect, useMemo, useState } from 'react';
import {
  ApiError, canonicalApi, type EnterpriseEnvironment, type PipelineBuildRecord,
  type PreviewSessionRecord, type TargetEvent,
} from './api';
import { followEventStream } from './eventStream';
import { useDocumentLocale } from './useDocumentLocale';

/** Every event a Preview session streams. */
const PREVIEW_EVENT_KINDS = ['runtime_event', 'output_chunk', 'thinking', 'response', 'interrupt', 'completed', 'cancelled', 'failure'];
/** Statuses after which a Preview session sends nothing more. */
const PREVIEW_ENDED: readonly string[] = ['cancelled', 'failed', 'stopped', 'expired'];

interface Props {
  projectId: string;
  onClose: () => void;
}

export function EnterprisePreview({ projectId, onClose }: Props) {
  const [candidates, setCandidates] = useState<PipelineBuildRecord[]>([]);
  const [environments, setEnvironments] = useState<EnterpriseEnvironment[]>([]);
  const [buildId, setBuildId] = useState('');
  const [environmentId, setEnvironmentId] = useState('');
  const [session, setSession] = useState<PreviewSessionRecord | null>(null);
  const [events, setEvents] = useState<TargetEvent[]>([]);
  const [runtimeState, setRuntimeState] = useState<Record<string, unknown> | null>(null);
  const [input, setInput] = useState('');
  const [interruptResponse, setInterruptResponse] = useState('');
  const [answeredInterrupts, setAnsweredInterrupts] = useState<string[]>([]);
  const [responding, setResponding] = useState(false);
  const [busy, setBusy] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const locale = useDocumentLocale();

  useEffect(() => {
    let live = true;
    Promise.all([
      canonicalApi.previewCandidates(projectId),
      canonicalApi.environments().catch(() => [] as EnterpriseEnvironment[]),
    ]).then(([builds, envs]) => {
      if (!live) return;
      setCandidates(builds);
      setBuildId(builds[0]?.id ?? '');
      setEnvironments(envs.filter((environment) => environment.status === 'active'));
    }).catch((reason) => {
      if (live) setError(reason instanceof Error ? reason.message : String(reason));
    }).finally(() => { if (live) setBusy(false); });
    return () => { live = false; };
  }, [projectId]);

  useEffect(() => {
    if (!session || PREVIEW_ENDED.includes(session.status)) return;
    const sessionId = session.id;
    // A dropped connection is followed by a reconnect; only an ended session,
    // or closing this dialog, ends the stream.
    return followEventStream({
      open: (after) => new EventSource(canonicalApi.previewEventsUrl(sessionId, after), { withCredentials: true }),
      kinds: PREVIEW_EVENT_KINDS,
      after: events.reduce((maximum, event) => Math.max(maximum, event.sequence), 0),
      onEvent: (event: TargetEvent) => {
        setEvents((current) => current.some((candidate) =>
          candidate.session_id === event.session_id && candidate.sequence === event.sequence,
        ) ? current : [...current, event]);
      },
      ended: async () => {
        try {
          const record = await canonicalApi.preview(sessionId);
          if (!PREVIEW_ENDED.includes(record.status)) return false;
          setSession((current) => (current?.id === record.id ? record : current));
          return true;
        } catch (reason) {
          // A session the server no longer has will never send anything again.
          return reason instanceof ApiError && reason.status === 404;
        }
      },
    });
    // The follower owns the replay cursor.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session?.id, session?.status]);

  const selected = useMemo(
    () => candidates.find((candidate) => candidate.id === buildId),
    [buildId, candidates],
  );
  const pendingInterrupt = useMemo(() => [...events].reverse().find((event) =>
    event.event === 'interrupt'
      && typeof event.payload?.interrupt_id === 'string'
      && !answeredInterrupts.includes(event.payload.interrupt_id),
  ), [answeredInterrupts, events]);

  const perform = async (operation: () => Promise<PreviewSessionRecord>) => {
    setBusy(true);
    setError(null);
    try { setSession(await operation()); }
    catch (reason) {
      setError(reason instanceof ApiError ? reason.message : reason instanceof Error ? reason.message : String(reason));
    } finally { setBusy(false); }
  };

  const start = async () => {
    setBusy(true);
    setError(null);
    try {
      setSession(await canonicalApi.startPreview(buildId, environmentId || null));
    } catch (reason) {
      if (reason instanceof ApiError && reason.details.status === 'failed') {
        const failed = reason.details as unknown as PreviewSessionRecord;
        setSession(failed);
        setError(failed.failure ?? 'Preview worker failed to start.');
      } else {
        setError(reason instanceof Error ? reason.message : String(reason));
      }
    } finally {
      setBusy(false);
    }
  };
  const send = () => {
    const text = input.trim();
    if (!session || !text) return;
    setInput('');
    void perform(() => canonicalApi.previewTurn(session.id, text));
  };
  const answerInterrupt = async () => {
    const interruptId = pendingInterrupt?.payload?.interrupt_id;
    if (!session || typeof interruptId !== 'string' || !interruptResponse.trim()) return;
    setResponding(true);
    setError(null);
    try {
      setSession(await canonicalApi.answerPreviewInterrupt(
        session.id,
        interruptId,
        { text: interruptResponse.trim() },
      ));
      setAnsweredInterrupts((current) => [...current, interruptId]);
      setInterruptResponse('');
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setResponding(false);
    }
  };
  const inspectState = async () => {
    if (!session) return;
    try { setRuntimeState(await canonicalApi.previewState(session.id)); }
    catch (reason) { setError(reason instanceof Error ? reason.message : String(reason)); }
  };

  return (
    <div className="modal-backdrop" onMouseDown={onClose}>
      <div className="modal preview-modal" role="dialog" aria-modal="true"
        aria-label="Enterprise Preview" onMouseDown={(event) => event.stopPropagation()}>
        <div className="modal-head">
          <div>
            <h3>Enterprise Preview</h3>
            <p className="hint">Run a verified snapshot with platform bindings. No release or deployment is created.</p>
          </div>
          <button className="iconbtn" onClick={onClose} aria-label="Close">×</button>
        </div>
        <div className="modal-body preview-body">
          {!session && <>
            <label>Successful build
              <select value={buildId} onChange={(event) => setBuildId(event.target.value)} disabled={busy}>
                {candidates.map((build) => <option key={build.id} value={build.id}>
                  {build.snapshot_checksum.slice(0, 12)} · {build.id.slice(0, 8)} · {new Date(build.created_at).toLocaleString(locale)}
                </option>)}
              </select>
            </label>
            <label>Environment profile
              <select value={environmentId} onChange={(event) => setEnvironmentId(event.target.value)} disabled={busy}>
                <option value="">Workspace defaults</option>
                {environments.map((environment) => <option key={environment.id} value={environment.id}>{environment.name}</option>)}
              </select>
            </label>
            {selected && <div className="preview-identity mono">
              <span>Snapshot {selected.snapshot_checksum.slice(0, 16)}</span>
              <span>Artifact {selected.evidence?.output.checksum_sha256.slice(0, 16)}</span>
            </div>}
            {!busy && candidates.length === 0 && <p className="empty">No successful conformant build yet. Create a snapshot and complete Sprint 15 Build first.</p>}
          </>}
          {session && <>
            <div className="preview-status">
              <span className={`status ${session.status}`}>{session.status}</span>
              <span>{session.target} · {session.turn_count}/{session.limits.max_turns} turns</span>
              <span className="mono">snapshot {session.snapshot_checksum.slice(0, 12)}</span>
              <span className="mono">artifact {session.build_artifact_checksum.slice(0, 12)}</span>
            </div>
            <div className="preview-events" aria-live="polite">
              {events.length === 0 && <p className="hint">The worker is ready. Send a turn to begin.</p>}
              {events.map((event) => <pre key={`${event.session_id}-${event.sequence}`}>
                <b>{event.sequence} · {event.event}</b>{' '}{JSON.stringify(event.payload ?? {})}
              </pre>)}
            </div>
            {pendingInterrupt && <div className="preview-input">
              <input value={interruptResponse} onChange={(event) => setInterruptResponse(event.target.value)}
                placeholder="Respond to the pending tool request…" disabled={responding} />
              <button className="btn primary" onClick={() => void answerInterrupt()}
                disabled={responding || !interruptResponse.trim()}>Respond</button>
            </div>}
            {runtimeState && <pre className="preview-state mono">{JSON.stringify(runtimeState, null, 2)}</pre>}
            <div className="preview-input">
              <input value={input} onChange={(event) => setInput(event.target.value)}
                onKeyDown={(event) => { if (event.key === 'Enter') send(); }}
                placeholder="Send a real Preview turn…" disabled={busy || PREVIEW_ENDED.includes(session.status)} />
              <button className="btn primary" onClick={send} disabled={busy || !input.trim()}>Send</button>
            </div>
          </>}
          {error && <div className="error-banner">{error}</div>}
        </div>
        <div className="modal-actions">
          {session && !PREVIEW_ENDED.includes(session.status) && <>
            <button className="btn" onClick={() => void inspectState()}>Inspect state</button>
            <button className="btn" disabled={busy} onClick={() => void perform(() => canonicalApi.resumePreview(session.id))}>Resume latest</button>
            <button className="btn" disabled={busy} onClick={() => void perform(() => canonicalApi.cancelPreview(session.id, 'cancelled from Studio'))}>Cancel Preview</button>
            <button className="btn" disabled={busy} onClick={() => void perform(() => canonicalApi.stopPreview(session.id))}>Stop Preview</button>
          </>}
          <button className="btn" onClick={onClose}>Close</button>
          {!session && <button className="btn primary" disabled={busy || !buildId} onClick={() => void start()}>
            {busy ? 'Starting…' : 'Start Preview'}
          </button>}
        </div>
      </div>
    </div>
  );
}
