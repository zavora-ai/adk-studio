import { describe, expect, it } from 'vitest';
import { diffProjects, isEmpty, summarize } from './projectDiff';
import { toCanvasFinding } from './workspace';
import type { NodeSchema, Project } from './types';

const agent = (id: string, label: string, instruction = 'help', position: [number, number] = [0, 0]): NodeSchema => ({
  id,
  label,
  kind: 'agent',
  model: 'gemini-2.5-flash',
  instruction,
  tools: [],
  ports: [],
  position,
});

function project(nodes: NodeSchema[], edges: { from: string; to: string; channel: string }[] = []): Project {
  return {
    id: 'p',
    version: '3.0',
    name: 'Support Desk',
    description: '',
    runtime: 'managed',
    provider: 'gemini',
    team: {
      label: 'Support Desk', coordinator: null, members: [], edges: [], swarms: [],
      execution: 'sequential', max_depth: 2, shared_guardrails: false,
    },
    workflows: {
      main: {
        label: 'workflow',
        description: '',
        nodes: [
          { id: 'start', label: 'START', kind: 'start', ports: [], position: [0, 0] },
          ...nodes,
          { id: 'end', label: 'END', kind: 'end', ports: [], position: [0, 0] },
        ],
        edges,
        channels: [],
      },
    },
    services: { artifact: 'none', rag: null, memory: 'none', telemetry: null },
    cases: [],
  } as Project;
}

describe('diffProjects', () => {
  it('reports nothing for the same project', () => {
    const p = project([agent('a', 'Triage')]);
    expect(isEmpty(diffProjects(p, p))).toBe(true);
  });

  it('ignores a node that only moved', () => {
    const before = project([agent('a', 'Triage', 'help', [0, 0])]);
    const after = project([agent('a', 'Triage', 'help', [300, 120])]);
    const diff = diffProjects(before, after);
    expect(isEmpty(diff)).toBe(true);
    expect(summarize(diff, after)).toBe('layout only');
  });

  it('names what an agent added and changed', () => {
    const before = project([agent('a', 'Triage')]);
    const after = project(
      [agent('a', 'Triage', 'classify the ticket'), agent('b', 'Refunds'), agent('c', 'Approve')],
      [{ from: 'a', to: 'b', channel: '' }],
    );
    const diff = diffProjects(before, after);
    expect(diff.added).toEqual(['b', 'c']);
    expect(diff.changed).toEqual(['a']);
    expect(diff.edgesAdded).toBe(1);
    expect(summarize(diff, after)).toBe('2 steps added (Refunds, Approve), 1 changed');
  });

  it('names removed steps by label, since their ids are gone', () => {
    const before = project([agent('a', 'Triage'), agent('b', 'Refunds')]);
    const after = project([agent('a', 'Triage')]);
    const diff = diffProjects(before, after);
    expect(diff.removed).toEqual(['Refunds']);
    expect(summarize(diff, after)).toBe('1 removed (Refunds)');
  });

  it('reports a rewiring on its own', () => {
    const before = project([agent('a', 'Triage'), agent('b', 'Refunds')], [{ from: 'a', to: 'b', channel: '' }]);
    const after = project([agent('a', 'Triage'), agent('b', 'Refunds')], [{ from: 'b', to: 'a', channel: '' }]);
    expect(summarize(diffProjects(before, after), after)).toBe('2 connections changed');
  });
});

describe('tool servers in a change made outside the canvas', () => {
  const server = (command: string) => ({
    id: 's1', key: 'files', name: 'Files', command, arguments: [], credentials: [],
  });
  const withServer = (command: string, attached: boolean): Project => {
    const node = agent('a', 'Triage');
    if (node.kind === 'agent' && attached) node.toolServers = ['s1'];
    return { ...project([node]), toolServers: [server(command)] };
  };

  it('marks the agents holding a server whose definition changed', () => {
    const diff = diffProjects(withServer('npx', true), withServer('uvx', true));
    expect(diff.changed).toEqual(['a']);
    expect(isEmpty(diffProjects(withServer('npx', true), withServer('npx', true)))).toBe(true);
  });

  it('marks an agent that was given a server', () => {
    expect(diffProjects(withServer('npx', false), withServer('npx', true)).changed).toEqual(['a']);
  });

  it('still reports a change to a server no agent holds', () => {
    const diff = diffProjects(withServer('npx', false), withServer('uvx', false));
    expect(diff.changed).toEqual([]);
    expect(isEmpty(diff)).toBe(false);
  });
});

describe('toCanvasFinding', () => {
  const id = '070eba49-809b-935c-ae5a-7f63b439481d';
  const finding = (path: string) => ({ code: 'agent.instruction_empty', severity: 'warning' as const, path, message: 'm' });

  it('anchors an agent finding to the node drawn for that agent', () => {
    const placed = toCanvasFinding(finding(`agents.${id}.spec.instruction`), new Set([id]));
    expect(placed.node).toBe(id);
    expect(placed.workflow).toBe('main');
  });

  it('keeps a finding project-level when the canvas draws no such node', () => {
    expect(toCanvasFinding(finding(`agents.${id}.spec`), new Set()).node).toBeNull();
    expect(toCanvasFinding(finding('evaluation_suites'), new Set([id])).node).toBeNull();
    expect(toCanvasFinding(finding(''), new Set([id])).node).toBeNull();
  });

  it('anchors a workflow step finding to the node drawn for the step', () => {
    const flow = '0190b7c0-0000-7000-8000-000000000001';
    const step = '0190b7c0-0000-7000-8000-000000000002';
    const steps = new Map([[step, id], [flow, id]]);
    const placed = toCanvasFinding(finding(`workflows.${flow}.spec.nodes.${step}`), new Set([id]), steps);
    expect(placed.node).toBe(id);
    expect(placed.workflow).toBe('main');
    // A finding about the whole workflow goes on its first step.
    expect(toCanvasFinding(finding(`workflows.${flow}.spec.edges`), new Set([id]), steps).node).toBe(id);
    expect(toCanvasFinding(finding(`workflows.${flow}.spec.nodes.${step}`), new Set(), steps).node).toBeNull();
  });

  it('anchors a team finding to its box, and a member finding to the member\'s agent', () => {
    const team = '0190b7c0-0000-7000-8000-0000000000a1';
    const member = '0190b7c0-0000-7000-8000-0000000000a2';
    const steps = new Map([[member, id]]);
    expect(toCanvasFinding(finding(`teams.${team}.topology`), new Set([team]), steps).node).toBe(team);
    expect(toCanvasFinding(finding(`teams.${team}.members.${member}.runnable`), new Set([id]), steps).node).toBe(id);
  });

  it('names the tool server a finding is about', () => {
    const placed = toCanvasFinding(finding(`toolsets.${id}.spec.command`), new Set());
    expect(placed.node).toBeNull();
    expect(placed.toolServer).toBe(id);
    expect(toCanvasFinding(finding(`agents.${id}.spec`), new Set([id])).toolServer).toBeNull();
  });
});
