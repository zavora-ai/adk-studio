/** The ways to start a project, in the order and wording of Studio's own start screen. */
export type StartId = 'agent' | 'workflow' | 'describe' | 'template' | 'blank_team' | 'blank';

export interface StartOption {
  id: StartId;
  label: string;
  /** Short note shown beside the label. */
  note: string;
  detail: string;
}

export const START_OPTIONS: readonly StartOption[] = [
  {
    id: 'agent',
    label: 'One agent with tools',
    note: 'runs anywhere',
    detail: 'It answers, and reaches for a tool when it needs one. No branching, no second agent.',
  },
  {
    id: 'workflow',
    label: 'A multi-step workflow',
    note: '3 agents',
    detail: 'Start with a runnable research to writing sequence, then change or add steps.',
  },
  {
    id: 'describe',
    label: 'Describe your workflow',
    note: 'fastest',
    detail: 'Describe the result you need. Studio creates a runnable plan, work, review flow for you to refine.',
  },
  {
    id: 'template',
    label: 'From the agent library',
    note: 'ready-made',
    detail: 'Ready-made agents for marketing, sales, support, writing, research, engineering and more. Tested, and yours to change.',
  },
  {
    id: 'blank_team',
    label: 'Starter agent team',
    note: '5 agents',
    detail: 'Begin with a coordinator and billing, technical, account, and general support specialists.',
  },
  {
    id: 'blank',
    label: 'Blank project',
    note: '',
    detail: 'An empty project to build up on the canvas or by editing studio.project.json.',
  },
];

export interface NewProjectRequest {
  name: string;
  /** A start, or `library` with the template's id in `library`. */
  template: Exclude<StartId, 'template'> | 'library';
  brief?: string;
  library?: string;
}

/** Body of `POST projects/new`. `brief` is only sent for `describe`, `library` only for a library template. */
export function newProjectBody(request: NewProjectRequest): Record<string, string> {
  const body: Record<string, string> = { name: request.name.trim(), template: request.template };
  if (request.template === 'describe') {
    body.brief = (request.brief ?? '').trim();
  }
  if (request.template === 'library') {
    body.library = request.library ?? '';
  }
  return body;
}

export function validateProjectName(value: string): string | undefined {
  const name = value.trim();
  if (name === '') {
    return 'Enter a name for the project.';
  }
  if (name.length > 120) {
    return 'Use a name of 120 characters or fewer.';
  }
  return undefined;
}
