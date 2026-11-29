/** A tool call the agent is waiting to be allowed to make, in the conversation. */

import { useEffect, useRef, useState } from 'react';
import { Icon } from './Icon';
import { approvalOutcome, argumentRows, type ToolApproval } from './approvals';

interface Props {
  approval: ToolApproval;
  /** Who is asking: the agent's name. */
  agent: string;
  onDecide: (callId: string, allow: boolean, reason: string) => Promise<void>;
}

export function ApprovalCard({ approval, agent, onDecide }: Props) {
  const [reason, setReason] = useState('');
  const [sending, setSending] = useState(false);
  // A question nobody sees is never answered: bring the card, buttons and
  // all, into view when it appears.
  const card = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    if (approval.state === 'waiting') card.current?.scrollIntoView?.({ block: 'nearest' });
  }, [approval.state]);
  const rows = argumentRows(approval.arguments);
  const waiting = approval.state === 'waiting';
  const decide = async (allow: boolean) => {
    setSending(true);
    try {
      await onDecide(approval.callId, allow, allow ? '' : reason.trim());
    } finally {
      setSending(false);
    }
  };
  return (
    <div ref={card} className={`approval ${approval.state}`} role={waiting ? 'group' : undefined}
      aria-label={waiting ? `${agent} asks to use ${approval.name}` : undefined}>
      <div className="ap-head">
        <Icon name="tool" size={13} />
        <span>
          {waiting ? `${agent} wants to use ` : `${agent} asked to use `}
          <code>{approval.name}</code>
        </span>
      </div>
      {rows.length > 0 ? (
        <dl className="ap-args">
          {rows.map((row) => (
            <div key={row.name}>
              <dt>{row.name}</dt>
              <dd>{row.value}</dd>
            </div>
          ))}
        </dl>
      ) : (
        <p className="ap-none">No arguments.</p>
      )}
      {waiting ? (
        <div className="ap-actions">
          <input value={reason} aria-label="Why not (optional)" disabled={sending}
            placeholder="If not, why? The agent is told."
            onChange={(event) => setReason(event.target.value)}
            onKeyDown={(event) => { if (event.key === 'Enter' && reason.trim()) { event.preventDefault(); void decide(false); } }} />
          <button className="btn" disabled={sending} onClick={() => void decide(false)}>Deny</button>
          <button className="deploy" autoFocus disabled={sending} onClick={() => void decide(true)}>Allow</button>
        </div>
      ) : (
        <p className={`ap-outcome ${approval.state}`}>
          <Icon name={approval.state === 'allowed' ? 'check' : 'close'} size={11} /> {approvalOutcome(approval)}
        </p>
      )}
    </div>
  );
}
