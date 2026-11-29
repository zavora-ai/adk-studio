/** New project: one screen.
 *
 *  This was three — a runtime question, then a path question, then a separate
 *  template page. The runtime question was redundant: the managed runtime is
 *  exactly "one agent with tools", so the start already answers it. The template
 *  and existing-workflow lists expand in place rather than navigating, which is
 *  what lets the rest collapse onto one page.
 *
 *  Requirements 1.1–1.7.
 */

import { useState } from 'react';
import type { LibraryListing, ProjectSummary, Start as StartId, WorkflowRef } from './api';
import { Library } from './Library';

interface Props {
  /** Saved projects: the recent list and the source of composed teams. */
  projects: ProjectSummary[] | null;
  /** The agent library, `null` until it is loaded. */
  library: LibraryListing | null;
  libraryError?: string | null;
  /** Called the first time the library is needed. */
  onNeedLibrary: () => void;
  onCreate: (name: string, start: StartId, sources: WorkflowRef[], brief?: string) => void;
  /** Start a project from a library template. */
  onLibrary: (name: string, templateId: string) => void;
  onOpen: (id: string) => void;
  onSample: () => void;
  busy: boolean;
  /** Why the last attempt failed — a name already taken, most often. Req 1.4
   *  requires the reason be visible, and this screen renders before the app's
   *  notice banner exists, so it has to show its own. */
  error: string | null;
  /** The project last worked on. Marked rather than reopened, so returning is a
   *  choice and starting something new stays the default. */
  lastOpened: string | null;
  /** A builder agent is available to draft the described workflow. */
  builder?: boolean;
  /** Where projects are saved, when they are files. */
  workspaceRoot?: string | null;
}

/** The six starts. `expands` marks the two that need to choose something. */
const STARTS: {
  id: StartId | 'template';
  title: string;
  body: string;
  note: string;
  expands?: 'template' | 'existing';
}[] = [
  {
    id: 'agent',
    title: 'One agent with tools',
    body: 'It answers, and reaches for a tool when it needs one. No branching, no second agent.',
    note: 'runs anywhere',
  },
  {
    id: 'workflow',
    title: 'A multi-step workflow',
    body: 'Start with a runnable research → writing sequence, then change or add steps.',
    note: '3 agents',
  },
  {
    id: 'describe',
    title: 'Describe your workflow',
    body: 'Describe the result you need. Studio creates a runnable plan → work → review flow for you to refine.',
    note: 'fastest',
  },
  {
    id: 'template',
    title: 'Start from the agent library',
    body: 'Ready-made agents for marketing, sales, support, writing, research, engineering and more. Tested, and yours to change.',
    note: 'library',
    expands: 'template',
  },
  {
    id: 'blank_team',
    title: 'Starter agent team',
    body: 'Begin with a coordinator and billing, technical, account, and general support specialists.',
    note: '5 agents',
  },
  {
    id: 'team_from',
    title: 'Team from saved projects',
    body: 'Pick runnable projects you already built. Studio copies them into a new team with an intelligent router.',
    note: 'compose',
    expands: 'existing',
  },
];

export function Start(props: Props) {
  const { projects, library, onNeedLibrary, onCreate, onLibrary, onOpen, onSample, busy, error, lastOpened } = props;
  const builder = props.builder ?? false;
  const workspaceRoot = props.workspaceRoot ?? null;
  const [name, setName] = useState('');
  const [brief, setBrief] = useState('');
  const [chosen, setChosen] = useState<(StartId | 'template') | null>(null);
  const [picked, setPicked] = useState<WorkflowRef[]>([]);

  const named = name.trim().length > 0;
  const expands = STARTS.find((s) => s.id === chosen)?.expands;

  const choose = (id: StartId | 'template') => {
    setChosen(id);
    setPicked([]);
    if (id === 'template' && library === null) onNeedLibrary();
  };

  /** One choice per canonical project. The server copies the entire project, so
   *  presenting each workflow separately would let the same source look
   *  selectable twice while producing only one team member. */
  const available = (projects ?? []).filter((project) => project.composable).map((project) => ({
    project: project.id,
    projectName: project.name,
    key: project.workflows[0]?.key ?? 'main',
    workflows: project.workflows.length,
    nodes: project.workflows.reduce((total, workflow) => total + workflow.nodes, 0),
  }));
  const legacyProjectCount = (projects ?? []).filter((project) => !project.composable).length;
  const isPicked = (r: { project: string }) => picked.some((project) => project.project === r.project);
  const toggle = (r: { project: string; key: string }) =>
    setPicked((cur) =>
      isPicked(r) ? cur.filter((project) => project.project !== r.project) : [...cur, r],
    );


  // Only the two expanding starts need more than a name before they can go.
  const ready = named
    && chosen !== null
    && chosen !== 'template'
    && (chosen !== 'team_from' || picked.length > 0)
    && (chosen !== 'describe' || brief.trim().length > 0);

  const go = () => {
    // `ready` already establishes that a non-template start is chosen, and the
    // compiler narrows through it.
    if (!ready) return;
    onCreate(name.trim(), chosen, picked, chosen === 'describe' ? brief.trim() : undefined);
  };

  return (
    <div className="start">
      <div className="start-inner">
        <h1>New project</h1>
        <p className="sub">
          A project is a <b>team</b> of workflows. It can be a team of one — that is just a
          workflow, and it runs on its own.
        </p>
        {workspaceRoot && (
          <p className="hint start-workspace">
            Projects are saved as files in <span className="mono">{workspaceRoot}</span>, one folder each.
          </p>
        )}

        <label className="field">
          <span>Project name</span>
          <input
            autoFocus
            value={name}
            placeholder="Acme support pod"
            onChange={(e) => setName(e.target.value)}
            onKeyDown={(e) => { if (e.key === 'Enter') go(); }}
          />
        </label>

        <div className="paths" style={{ marginTop: 18 }}>
          {STARTS.map((s) => (
            <button
              key={s.id}
              className={`path${chosen === s.id ? ' picked' : ''}`}
              aria-pressed={chosen === s.id}
              disabled={busy}
              onClick={() => choose(s.id)}
            >
              <span className="badge">{s.id === 'template' && library ? `${library.templates.length} templates` : s.note}</span>
              <b>{s.title}</b>
              <span>{s.body}</span>
            </button>
          ))}
        </div>

        {chosen === 'describe' && (
          <div className="expand">
            <label className="field brief-field">
              <span>What should this workflow accomplish?</span>
              <textarea
                autoFocus
                value={brief}
                placeholder="For example: Review a customer request, propose the best response, and check it against our support policy."
                onChange={(event) => setBrief(event.target.value)}
              />
            </label>
            <p className="hint">
              {builder
                ? 'Studio creates a runnable plan → work → review flow, then the builder reshapes it for what you described. You watch it work and keep or revert the result.'
                : 'Studio will create editable Planner, Worker, and Reviewer agents connected in sequence.'}
            </p>
          </div>
        )}

        {expands === 'template' && (
          <div className="expand">
            <Library
              listing={library}
              error={props.libraryError ?? null}
              actionLabel={named ? `Create ${name.trim()}` : 'Use this template'}
              onUse={(template) => onLibrary(name.trim() || template.name, template.id)}
              busy={busy}
            />
            <p className="hint">
              The project is yours: every agent, instruction and test can be changed. Unnamed, it takes the template's name.
            </p>
          </div>
        )}

        {expands === 'existing' && (
          <div className="expand">
            {projects === null ? (
              <div className="empty">Looking for saved projects…</div>
            ) : available.length === 0 ? (
              <div className="empty">
                No runnable Studio Next projects are available yet. Create one of the other project
                types first, then return here to compose it into a team.
              </div>
            ) : (
              <>
                <p className="hint">
                  Each project you pick is <b>copied in</b> as a member — the original is untouched.
                </p>
                <div className="picklist">
                  {available.map((r) => (
                    <button
                      key={r.project}
                      className={`pick${isPicked(r) ? ' on' : ''}`}
                      onClick={() => toggle({ project: r.project, key: r.key })}
                    >
                      <span className="box">{isPicked(r) ? '✓' : ''}</span>
                      <b>{r.projectName}</b>
                      <span className="from">{r.workflows} workflow{r.workflows === 1 ? '' : 's'}</span>
                      <span className="count">{r.nodes} node{r.nodes === 1 ? '' : 's'}</span>
                    </button>
                  ))}
                </div>
                {legacyProjectCount > 0 && (
                  <p className="hint">{legacyProjectCount} older project{legacyProjectCount === 1 ? ' is' : 's are'} hidden because they must be migrated before composition.</p>
                )}
              </>
            )}
          </div>
        )}

        {error && <p className="startfail" role="alert">{error}</p>}

        <div className="startbar">
          <button className="btn primary" disabled={!ready || busy} onClick={go}>
            {chosen === 'team_from' && picked.length > 0
              ? `Create team from ${picked.length} project${picked.length === 1 ? '' : 's'}`
              : 'Create project'}
          </button>
          {!named && <span className="hint">Name it to continue.</span>}
          {named && chosen === null && <span className="hint">Choose how to start.</span>}
          {chosen === 'template' && <span className="hint">Pick a template above.</span>}
          {chosen === 'describe' && brief.trim().length === 0 && <span className="hint">Describe the outcome to continue.</span>}
          {chosen === 'team_from' && picked.length === 0 && projects !== null && available.length > 0 && (
            <span className="hint">Pick at least one project.</span>
          )}
        </div>

        {(projects ?? []).length > 0 && (
          <div className="recent">
            <h2>Or open a saved project</h2>
            <div className="picklist">
              {(projects ?? []).map((p) => (
                <button key={p.id} className="pick" disabled={busy} onClick={() => onOpen(p.id)}>
                  <b>{p.name}</b>
                  <span className="from">
                    {p.workflows.length} workflow{p.workflows.length === 1 ? '' : 's'}
                  </span>
                  {p.id === lastOpened && <span className="count">last opened</span>}
                </button>
              ))}
            </div>
          </div>
        )}

        <div style={{ marginTop: 20 }}>
          <button className="link" onClick={onSample} disabled={busy}>
            or open the <b>Acme Support Team</b> sample — a coordinator and four editable specialists
          </button>
        </div>
      </div>
    </div>
  );
}
