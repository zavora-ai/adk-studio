import { describe, expect, it } from 'vitest';
import {
  findingsSummary,
  isProjectFilePath,
  plural,
  projectFileRelativePath,
  readChange,
  readCheck,
  readCreatedProjectId,
  readErrorMessage,
  readWorkspace,
} from '../src/core/api';
import { newProjectBody, START_OPTIONS, validateProjectName } from '../src/core/starts';

describe('readWorkspace', () => {
  it('reads the documented listing', () => {
    const listing = readWorkspace({
      root: '/abs',
      version: '3.0.0',
      project_file: 'studio.project.json',
      layout_file: 'studio.layout.json',
      projects: [{ id: 'p1', name: 'One', revision: 4, path: 'one' }],
      problems: [{ path: 'bad', project_id: null, message: 'not JSON' }],
    });
    expect(listing.projects).toEqual([{ id: 'p1', name: 'One', revision: 4, path: 'one' }]);
    expect(listing.problems).toEqual([{ path: 'bad', projectId: undefined, message: 'not JSON' }]);
    expect(listing.projectFile).toBe('studio.project.json');
  });

  it('fills defaults and drops entries without an id', () => {
    const listing = readWorkspace({ projects: [{ name: 'no id' }, { id: 'p2' }, 'junk'], problems: 'nope' });
    expect(listing.projects).toEqual([{ id: 'p2', name: 'p2', revision: 0, path: '.' }]);
    expect(listing.problems).toEqual([]);
    expect(listing.projectFile).toBe('studio.project.json');
    expect(listing.layoutFile).toBe('studio.layout.json');
  });

  it('rejects a body that is not an object', () => {
    expect(() => readWorkspace([])).toThrow(/workspace listing/);
    expect(() => readWorkspace(null)).toThrow();
  });
});

describe('readCheck', () => {
  it('reads findings and the summary', () => {
    const check = readCheck({
      project: { id: 'p1', name: 'One', revision: 4, path: '.' },
      summary: { errors: 1, warnings: 1 },
      findings: [
        { code: 'E001', severity: 'error', path: 'agents.a.spec.instruction', message: 'Instruction is empty' },
        { code: 'W002', severity: 'warning', path: '', message: 'No entrypoint' },
      ],
    });
    expect(check.errors).toBe(1);
    expect(check.warnings).toBe(1);
    expect(check.findings[1]).toEqual({ code: 'W002', severity: 'warning', path: '', message: 'No entrypoint' });
    expect(check.project?.id).toBe('p1');
  });

  it('counts findings itself when the summary is missing and treats unknown severities as errors', () => {
    const check = readCheck({ findings: [{ code: 'X', severity: 'fatal', message: 'm' }, { severity: 'warning' }] });
    expect(check.errors).toBe(1);
    expect(check.warnings).toBe(1);
    expect(check.findings[0]?.severity).toBe('error');
    expect(check.findings[1]?.message).toBe('Studio reported a finding.');
  });
});

describe('events and responses', () => {
  it('reads a change event', () => {
    expect(readChange('{"project_id":"p1","revision":5,"kind":"edited","path":"one","message":""}')).toEqual({
      projectId: 'p1',
      revision: 5,
      kind: 'edited',
      path: 'one',
      message: '',
    });
    expect(readChange('{"kind":"invalid","path":"x","message":"bad","project_id":null}')?.projectId).toBeUndefined();
    expect(readChange('not json')).toBeUndefined();
    expect(readChange('[]')).toBeUndefined();
  });

  it('reads the id of a created project', () => {
    expect(readCreatedProjectId({ metadata: { id: 'new-1', name: 'N' }, authoring: {} })).toBe('new-1');
    expect(readCreatedProjectId({ metadata: {} })).toBeUndefined();
    expect(readCreatedProjectId(null)).toBeUndefined();
  });

  it('finds the message in an error body', () => {
    expect(readErrorMessage('{"error":"A brief is required"}', 422)).toBe('A brief is required');
    expect(readErrorMessage('{"error":{"message":"nested"}}', 400)).toBe('nested');
    expect(readErrorMessage('plain text reason', 400)).toBe('plain text reason');
    expect(readErrorMessage('<html>...</html>', 502)).toBe('The Studio server answered with HTTP 502.');
    expect(readErrorMessage('', 500)).toBe('The Studio server answered with HTTP 500.');
  });
});

describe('paths and wording', () => {
  it('maps a listing path to the project file', () => {
    expect(projectFileRelativePath('.')).toBe('studio.project.json');
    expect(projectFileRelativePath('')).toBe('studio.project.json');
    expect(projectFileRelativePath('teams/support')).toBe('teams/support/studio.project.json');
    expect(projectFileRelativePath('teams\\support\\')).toBe('teams/support/studio.project.json');
    expect(projectFileRelativePath('./one')).toBe('one/studio.project.json');
    expect(projectFileRelativePath('one/studio.project.json')).toBe('one/studio.project.json');
  });

  it('summarises counts', () => {
    expect(plural(1, 'project')).toBe('1 project');
    expect(plural(0, 'project')).toBe('0 projects');
    expect(findingsSummary(0, 0)).toBe('no findings');
    expect(findingsSummary(2, 1)).toBe('2 errors, 1 warning');
    expect(findingsSummary(0, 3)).toBe('3 warnings');
  });
});

describe('start options', () => {
  it('offers exactly the six starts, in order', () => {
    expect(START_OPTIONS.map((option) => [option.label, option.note])).toEqual([
      ['One agent with tools', 'runs anywhere'],
      ['A multi-step workflow', '3 agents'],
      ['Describe your workflow', 'fastest'],
      ['From the agent library', 'ready-made'],
      ['Starter agent team', '5 agents'],
      ['Blank project', ''],
    ]);
  });

  it('has no emoji or other pictographs in its wording', () => {
    for (const option of START_OPTIONS) {
      expect(`${option.label}${option.note}${option.detail}`).toMatch(/^[\x20-\x7e]*$/);
    }
  });

  it('builds the request body and sends a brief only for describe', () => {
    expect(newProjectBody({ name: ' Team ', template: 'blank_team', brief: 'ignored' })).toEqual({
      name: 'Team',
      template: 'blank_team',
    });
    expect(newProjectBody({ name: 'Flow', template: 'describe', brief: ' plan a launch ' })).toEqual({
      name: 'Flow',
      template: 'describe',
      brief: 'plan a launch',
    });
  });

  it('validates names', () => {
    expect(validateProjectName('  ')).toBeDefined();
    expect(validateProjectName('x'.repeat(121))).toBeDefined();
    expect(validateProjectName('Support assistant')).toBeUndefined();
  });
});

describe('isProjectFilePath', () => {
  it('recognises a project file from any scheme\'s path', () => {
    expect(isProjectFilePath('/w/support-desk/studio.project.json')).toBe(true);
    expect(isProjectFilePath('C:\\w\\desk\\studio.project.json')).toBe(true);
    expect(isProjectFilePath('/w/desk/studio.layout.json')).toBe(false);
    expect(isProjectFilePath('/w/desk/old.studio.project.json')).toBe(false);
    expect(isProjectFilePath('')).toBe(false);
  });
});
