import { describe, expect, it } from 'vitest';
import { explainInvalidDocument } from './documentProblems';
import type { CanonicalAuthoringProject } from './generated/CanonicalAuthoringProject';

const flow = '0190b7c0-0000-7000-8000-0000000000f1';
const route = '0190b7c0-0000-7000-8000-0000000000f2';
const support = '0190b7c0-0000-7000-8000-0000000000f3';

const sent = {
  schema_version: '1.0', project_id: 'p', name: 'Desk', description: '', agents: [], entrypoints: [],
  toolsets: [], tests: null,
  workflows: [{
    id: flow, name: 'Support triage', description: '', channels: [],
    nodes: [
      { id: route, key: 'route', name: 'Router', kind: 'passthrough', agent_id: null, values: {}, fan_in: null, x: 0, y: 0 },
      { id: support, key: 'support', name: 'Support', kind: 'agent', agent_id: 'a', values: {}, fan_in: null, x: 0, y: 0 },
    ],
    edges: [{ kind: 'conditional', source: route, router: { kind: 'state_field', field: '' }, routes: [] }],
  }],
} satisfies CanonicalAuthoringProject;

describe('a save refused because the workflow is not complete yet', () => {
  it('says what is missing, by name, once each', () => {
    const message = 'canonical document is invalid: '
      + `workflow.conditional_routes_empty at workflows.${flow}.spec.edges.0; `
      + `workflow.entry_missing at workflows.${flow}.spec.edges; `
      + `workflow.node_unreachable at workflows.${flow}.spec.nodes.${support}; `
      + `workflow.router_channel_missing at workflows.${flow}.spec.edges.0.router; `
      + `workflow.terminal_missing at workflows.${flow}.spec.edges; `
      + `workflow.terminal_missing at workflows.${flow}.spec.edges`;
    expect(explainInvalidDocument(message, sent)).toBe(
      'Not saved yet. The step “Router” routes nowhere yet: connect it to each step it chooses between. '
      + 'The workflow “Support triage” has no start yet: connect START or a trigger to its first step. '
      + 'Nothing leads to the step “Support” yet: connect the step before it to it. '
      + 'The step “Router” has nothing to read yet: choose, in its inspector, the step whose reply it routes on. '
      + 'The workflow “Support triage” never reaches END yet: connect its last step to END.',
    );
  });

  it('keeps a problem it has no words for as it came, and leaves other errors alone', () => {
    expect(explainInvalidDocument(`canonical document is invalid: agent.something_new at agents.x`, sent))
      .toBe('Not saved yet. agent.something_new at agents.x.');
    expect(explainInvalidDocument('instruction is required', sent)).toBe('instruction is required');
  });
});
