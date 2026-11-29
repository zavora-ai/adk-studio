/** Four destinations, each with its prerequisites shown before the attempt.
 *  v2 had one dialog with a single URL field. */

import type { Destination } from './api';

interface Props {
  destinations: Destination[] | null;
  busy: boolean;
  onPublish: (key: string) => void;
  onClose: () => void;
}

export function Publish({ destinations, busy, onPublish, onClose }: Props) {
  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal" role="dialog" aria-modal="true" aria-label="Publish"
        onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h3>Publish</h3>
          <button className="btn" onClick={onClose}>Close</button>
        </div>
        <div className="modal-body">
          {destinations === null ? (
            <div className="empty">Checking what each destination needs…</div>
          ) : (
            destinations.map((d) => {
              const blocked = d.blockers.length > 0;
              return (
                <div key={d.key} className={`dest${blocked ? ' blocked' : ''}`}>
                  <div className="dest-head">
                    <b>{d.label}</b>
                    {blocked ? (
                      <span className="chip warn">{d.blockers.length} to fix</span>
                    ) : (
                      <button className="btn primary" disabled={busy}
                        onClick={() => onPublish(d.key)}>
                        {d.label}
                      </button>
                    )}
                  </div>
                  <p className="hint">{d.detail}</p>
                  {d.blockers.map((b, i) => (
                    <p key={i} className="hint warn">· {b}</p>
                  ))}
                </div>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}
