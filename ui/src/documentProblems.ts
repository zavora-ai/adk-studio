/** A save the host refused because the project is not complete yet, said in
 *  plain words: what is missing, on which workflow and step, and what to
 *  connect. The host lists the problems as `code at path`; the ids in a path
 *  are the ones in the project that was sent, so the names come from it. */

import type { CanonicalAuthoringProject } from './generated/CanonicalAuthoringProject';

const REFUSAL = 'canonical document is invalid:';

export function explainInvalidDocument(message: string, sent: CanonicalAuthoringProject): string {
  const at = message.indexOf(REFUSAL);
  if (at < 0) return message;
  const sentences: string[] = [];
  for (const problem of message.slice(at + REFUSAL.length).split(';')) {
    const [code = '', path = ''] = problem.trim().split(' at ');
    if (!code) continue;
    const sentence = explain(code.trim(), path.trim(), sent) ?? `${code.trim()} at ${path.trim()}.`;
    if (!sentences.includes(sentence)) sentences.push(sentence);
  }
  return sentences.length ? `Not saved yet. ${sentences.join(' ')}` : message;
}

function explain(code: string, path: string, sent: CanonicalAuthoringProject): string | null {
  const [collection, workflowId, , part, index] = path.split('.');
  if (collection !== 'workflows') return null;
  const workflow = (sent.workflows ?? []).find((candidate) => candidate.id === workflowId);
  const flow = workflow ? `the workflow “${workflow.name}”` : 'a workflow';
  const stepName = (id: string | undefined) => {
    const node = workflow?.nodes.find((candidate) => candidate.id === id);
    return node ? `the step “${node.name}”` : 'a step';
  };
  const step = part === 'nodes' ? stepName(index) : 'a step';
  const edge = part === 'edges' && index !== undefined ? workflow?.edges[Number(index)] : undefined;
  const source = edge && edge.kind !== 'entry' ? stepName(edge.source) : 'a router';
  const Flow = capital(flow);
  switch (code) {
    case 'workflow.nodes_empty': return `${Flow} has no steps yet.`;
    case 'workflow.entry_missing':
      return `${Flow} has no start yet: connect START or a trigger to its first step.`;
    case 'workflow.entry_empty': return `${Flow} has a start that leads nowhere: connect it to a step.`;
    case 'workflow.terminal_missing':
      return `${Flow} never reaches END yet: connect its last step to END.`;
    case 'workflow.node_unreachable':
      return `Nothing leads to ${step} yet: connect the step before it to it.`;
    case 'workflow.conditional_routes_empty':
      return `${capital(source)} routes nowhere yet: connect it to each step it chooses between.`;
    case 'workflow.router_channel_missing':
      return `${capital(source)} has nothing to read yet: choose, in its inspector, the step whose reply it routes on.`;
    case 'workflow.router_routes_mismatch':
      return `${capital(source)} needs one connection for each answer it can give: label them in its inspector.`;
    case 'workflow.router_maximum_invalid':
      return `${capital(source)} must allow at least one round.`;
    case 'workflow.fan_in_ambiguous':
      return `Several steps lead to ${step}: choose in its inspector how it takes what they send.`;
    default: return null;
  }
}

function capital(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}
