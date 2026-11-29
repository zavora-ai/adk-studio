/** Tool calls an agent is waiting to be allowed to make, as the Console shows them. */

export type ApprovalState = 'waiting' | 'allowed' | 'denied' | 'expired';

export interface ToolApproval {
  callId: string;
  name: string;
  arguments: unknown;
  state: ApprovalState;
  /** Why it was denied, or why the decision was never used. */
  reason?: string | undefined;
}

export interface ArgumentRow {
  name: string;
  value: string;
}

const MAX_VALUE = 600;

function show(value: unknown): string {
  const text = typeof value === 'string' ? value : JSON.stringify(value, null, 2) ?? String(value);
  return text.length > MAX_VALUE ? `${text.slice(0, MAX_VALUE - 1)}…` : text;
}

/** A tool call's arguments as rows a person can read before deciding: one row
 *  per named argument, strings as they are and anything else as JSON. */
export function argumentRows(args: unknown): ArgumentRow[] {
  if (args === null || args === undefined) return [];
  if (typeof args !== 'object' || Array.isArray(args)) return [{ name: 'input', value: show(args) }];
  return Object.entries(args as Record<string, unknown>).map(([name, value]) => ({ name, value: show(value) }));
}

/** The line a decided card carries. */
export function approvalOutcome(approval: ToolApproval): string {
  switch (approval.state) {
    case 'waiting': return 'Waiting for you';
    case 'allowed': return 'You allowed this';
    case 'denied': return approval.reason ? `You did not allow this: ${approval.reason}` : 'You did not allow this';
    case 'expired': return approval.reason ?? 'Nobody answered in time, so it was not run';
  }
}
