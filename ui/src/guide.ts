/** The guide.
 *
 *  Every step is a predicate over project state. The inherited
 *  `WalkthroughModal` gave each step a `duration` and filled an animated bar on
 *  a timer, so it completed whether anything had been built or not. Progress
 *  here moves because the thing is true.
 */

import type { CaseRun, Finding, Project } from './types';

export interface GuideStep {
  id: string;
  title: string;
  detail: string;
  /** Excluded from the count. */
  optional?: boolean;
  /** Which surface this step is done on. */
  opens?: 'services' | 'tests' | 'publish' | 'team';
  done: (ctx: GuideContext) => boolean;
}

export interface GuideContext {
  project: Project | null;
  findings: Finding[];
  run: CaseRun | null;
  /** A generation has succeeded. Not the same as having run the agent. */
  generated: boolean;
  /** The project file's tests all passed on the project as it is now. */
  testsPassed?: boolean;
}

const nodes = (p: Project) => Object.values(p.workflows).flatMap((w) => w.nodes);

export const STEPS: GuideStep[] = [
  {
    id: 'name',
    title: 'Name the project',
    detail: 'A project is a team. Name it for what the team does, not for one of its workflows.',
    done: ({ project }) => !!project && project.name.trim() !== '' && project.name !== 'untitled',
  },
  {
    id: 'entry',
    title: 'Give it a way in',
    detail:
      'A trigger, a webhook or a schedule. A new workflow arrives with one already placed, so this is usually done for you.',
    done: ({ project }) => !!project && nodes(project).some((n) => n.kind === 'trigger'),
  },
  {
    id: 'agent',
    title: 'Add an agent',
    detail: 'At least one node that calls a model. Everything else is plumbing around it.',
    done: ({ project }) => !!project && nodes(project).some((n) => n.kind === 'agent'),
  },
  {
    id: 'clean',
    title: 'Resolve the errors',
    detail:
      'Anything that would fail at run time but is decidable now — an unconfigured service, a channel mismatch, a delegation that never returns.',
    done: ({ findings }) => findings.every((f) => f.severity !== 'error'),
    opens: 'services',
  },
  {
    id: 'verify',
    title: 'Write a test and run it',
    detail:
      'A test replays a scripted reply, so it needs no provider key and costs nothing. Set a baseline and the next run says whether a change helped, not just whether it passes.',
    done: ({ run, testsPassed }) => !!testsPassed
      || (!!run && run.total > 0 && run.passed === run.total && run.unrunnable.length === 0),
    opens: 'tests',
  },
  {
    // Deliberately not called "preview a run": what a successful generation
    // proves is that the project builds, and claiming more than that would be
    // the same overreach as a progress bar filling on a timer. A live run needs
    // a model and a runtime, which this surface does not have.
    id: 'builds',
    title: 'Confirm it builds',
    detail:
      'Generate the project. For the graph runtime that means it compiles; for managed it means the definition is one the runtime accepts. Neither is a live run.',
    // Passing tests ran the built target, so they show it builds too.
    done: ({ generated, testsPassed }) => generated || !!testsPassed,
    opens: 'publish',
  },
  {
    id: 'team',
    title: 'Promote to a team',
    detail:
      'Only once you have a second thing worth coordinating. A team of one is just a workflow.',
    optional: true,
    opens: 'team',
    done: ({ project }) => !!project && project.team.members.length > 1,
  },
  {
    id: 'ship',
    title: 'Publish',
    detail:
      'Export the code, publish a reusable node, save a template, or deploy to an environment.',
    opens: 'publish',
    done: () => false,
  },
];

export interface GuideState {
  steps: (GuideStep & { ok: boolean; current: boolean })[];
  done: number;
  required: number;
}

export function evaluate(ctx: GuideContext): GuideState {
  const scored = STEPS.map((s) => ({ ...s, ok: s.done(ctx), current: false }));
  const firstOpen = scored.find((s) => !s.ok && !s.optional);
  if (firstOpen) firstOpen.current = true;
  const required = scored.filter((s) => !s.optional);
  return {
    steps: scored,
    done: required.filter((s) => s.ok).length,
    required: required.length,
  };
}
