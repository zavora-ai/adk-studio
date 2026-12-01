import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  api, canonicalApi, ApiError, type Destination,
  type LibraryListing, type LibraryTemplate, type PipelineStrategyState, type TargetEvent,
} from './api';
import { Library } from './Library';
import { Console } from './Console';
import { BuildProgress } from './BuildProgress';
import { Dock, type DockTab } from './Dock';
import { Builder } from './Builder';
import { Menus } from './Menus';
import { Onboarding } from './Onboarding';
import { PalettePanel, type View } from './PalettePanel';
import { Document } from './Document';
import { Publish } from './Publish';
import { Pipeline } from './Pipeline';
import { EnterprisePreview } from './Preview';
import { ReleaseDeploy } from './ReleaseDeploy';
import { evaluate, type GuideStep } from './guide';
import { catalog } from './palette';
import { Inspector } from './Inspector';
import { Findings, Services, Tests } from './Panels';
import { Plane } from './Plane';
import { planeContents } from './boxes';
import { useCanvas } from './useCanvas';
import { useMeasured } from './useMeasured';
import { mutate } from './mutate';
import { History, TEAM, scopeLabel, trail, type Scope, wf } from './scope';
import { Start } from './Start';
import { Timeline } from './Timeline';
import { EditHistory } from './editHistory';
import { deriveExecution } from './execution';
import { LeftModeToggle, Processes, type LeftMode } from './Processes';
import { RunPanel } from './RunPanel';
import { canSteer, steerNote, steerOutcomes, waitingCount, type RunFilter, type RunSummary } from './runs';
import { useRuns } from './useRuns';
import { RUN_EVENT_KINDS, buildAndStart, useLiveRun } from './useLiveRun';
import {
  readLastProject, readOnboardingSeen, readScope,
  writeLastProject, writeOnboardingSeen, writeScope,
} from './preferences';
import { presentStudioError, type ErrorPresentation } from './friendlyError';
import { followEventStream } from './eventStream';
import { gateOnSave, type SaveStatus } from './runGate';
import { ProjectTests } from './ProjectTests';
import { tabCount, testsApi, type TestReport } from './testsModel';
import { useDocumentLocale } from './useDocumentLocale';
import type { CaseRun, Estimate, Finding, Project, ProjectServices, Provider } from './types';
import type { Created, PipelineBuildRecord, ProjectSummary, Start as StartId, WorkflowRef } from './api';

type Tab = 'document' | 'inspect' | 'findings' | 'services';
type Theme = 'auto' | 'light' | 'dark';
import { Icon, type IconName } from './Icon';
import { diffProjects, isEmpty, summarize, type ProjectDiff } from './projectDiff';
import { compareFromQuery, compareMarks, fetchComparison, type CompareResult } from './compare';
import { CompareBanner } from './CompareBanner';
import {
  followWorkspace, projectFilePath, toCanvasFinding, workspaceApi,
  type DiskChange, type WorkspaceInfo,
} from './workspace';

/** `?embed=vscode&project=<id>&theme=dark`: how an editor opens one project
 *  straight onto its canvas. Read once; the page is reloaded to change it. */
const EMBED = (() => {
  if (typeof window === 'undefined') return { host: null, project: null, theme: null };
  const query = new URLSearchParams(window.location.search);
  const theme = query.get('theme');
  return {
    host: query.get('embed'),
    project: query.get('project'),
    theme: theme === 'light' || theme === 'dark' ? theme : null,
  };
})();

/** A change that arrived from the project file, held until it is reviewed. */
interface DiskReview {
  /** The revision this window had before the file changed. */
  fromRevision: number;
  toRevision: number;
  diff: ProjectDiff;
  summary: string;
  /** Who made the change: the builder, or something outside Studio. */
  source: string;
}

const SAVE_LABELS: Record<SaveStatus, string> = {
  saved: 'Saved',
  dirty: 'Unsaved',
  saving: 'Saving…',
  conflict: 'Conflict',
  error: 'Error',
};
const THEMES: { mode: Theme; icon: IconName }[] = [
  { mode: 'auto', icon: 'theme_auto' },
  { mode: 'light', icon: 'sun' },
  { mode: 'dark', icon: 'moon' },
];


const wait = (ms: number) => new Promise((resolve) => window.setTimeout(resolve, ms));

function configuredRunPrompt(project: Project, workflow: string | null): string | null {
  const key = workflow ?? project.team.members[0]?.workflow ?? 'main';
  const trigger = project.workflows[key]?.nodes.find((node) => node.kind === 'trigger');
  if (!trigger || trigger.kind !== 'trigger' || !['manual', 'conversation', 'single_turn'].includes(trigger.mode)) return null;
  // Only a prompt the author configured is sent for them. Anything else would
  // put words in the person's mouth and spend tokens before they said a thing;
  // the Console opens with the cursor in the message box instead.
  return trigger.config?.default_prompt?.trim() || null;
}

export function App() {
  const [project, setProject] = useState<Project | null>(null);
  /** The open project's id. There is no server-side "open project", so every
   *  request that touches one names it. */
  const [projectId, setProjectId] = useState<string | null>(null);
  /** Read at first render, because an effect would race the one that writes it. */
  const remembered = useRef<string | null>(
    readLastProject(typeof localStorage === 'undefined' ? undefined : localStorage),
  );
  /** The workspace's saved projects: the recent list and the source of existing
   *  workflows on the New project screen. */
  const [projects, setProjects] = useState<ProjectSummary[] | null>(null);
  const [findings, setFindings] = useState<Finding[]>([]);
  const [estimate, setEstimate] = useState<Estimate | null>(null);
  const [run, setRun] = useState<CaseRun | null>(null);
  // The run the Console holds; the agent sidebar holds one the same way.
  const { liveRun, setLiveRun, liveEvents, setLiveEvents, liveInputs, setLiveInputs } = useLiveRun();
  const [liveRunMode, setLiveRunMode] = useState<'live' | 'deterministic'>('live');
  const [runtimeState, setRuntimeState] = useState<Record<string, unknown> | null>(null);
  // Tests of a file project: the last report, and what the project looked
  // like when it was produced, so an edit since then shows as such.
  const [testReport, setTestReport] = useState<TestReport | null>(null);
  const [testsRunning, setTestsRunning] = useState(false);
  const [testsFailure, setTestsFailure] = useState<string | null>(null);
  const [testedShape, setTestedShape] = useState<string | null>(null);
  const [baselineSet, setBaselineSet] = useState(false);
  /** The left panel shows the palette or the runs the host is holding. */
  const [leftMode, setLeftMode] = useState<LeftMode>('palette');
  const [runFilter, setRunFilter] = useState<RunFilter>('all');
  /** Messages this window sent to a running turn, newest last. */
  const [sentSteers, setSentSteers] = useState<{ runId: string; id: string; text: string }[]>([]);
  const hostRuns = useRuns(
    project !== null && leftMode === 'processes',
    `${liveRun?.id ?? ''}:${liveRun?.status ?? ''}`,
  );
  const [generated, setGenerated] = useState(false);
  const [tab, setTab] = useState<Tab>('document');
  /** Set once a preparation has lasted long enough to be worth a modal. A
   *  cached build finishes in ~0.5s, and flashing a dialog at someone is worse
   *  than the pill on its own. */
  const [buildWatchShown, setBuildWatchShown] = useState(false);
  const buildWatchTimer = useRef<number | null>(null);
  /** Non-null while a run is preparing, so the wait is visible. */
  const [buildWatch, setBuildWatch] = useState<
    { build: PipelineBuildRecord | null; requested: boolean; starting: boolean; error: string | null; startedAt: number } | null
  >(null);
  const [dockTab, setDockTab] = useState<DockTab>('builder');
  const [builderWorking, setBuilderWorking] = useState(false);
  /** A request waiting for the Builder tab, e.g. the brief from New project. */
  const [builderKickoff, setBuilderKickoff] = useState<{ nonce: number; message: string } | null>(null);
  const [doc, setDoc] = useState<string | null>(null);
  const [dests, setDests] = useState<Destination[] | null>(null);
  const [showPublish, setShowPublish] = useState(false);
  const [pipeline, setPipeline] = useState<PipelineStrategyState | null>(null);
  const [showPipeline, setShowPipeline] = useState(false);
  const [showPreview, setShowPreview] = useState(false);
  // The agent library: loaded the first time it is shown.
  const [library, setLibrary] = useState<LibraryListing | null>(null);
  const [libraryError, setLibraryError] = useState<string | null>(null);
  const [libraryOpen, setLibraryOpen] = useState(false);
  const loadLibrary = useCallback(() => {
    setLibraryError(null);
    canonicalApi.library().then(setLibrary).catch((err: unknown) => {
      setLibraryError(err instanceof Error ? err.message : String(err));
    });
  }, []);
  const [query, setQuery] = useState('');
  const [autobuild, setAutobuild] = useState(true);
  const [category, setCategory] = useState('all');
  const [paletteView, setPaletteView] = useState<View>('list');
  // Inside an editor tab there is less room and the person already knows
  // where they are: start with the canvas, not the tour.
  const [guideOpen, setGuideOpen] = useState(EMBED.host === null);
  // A narrow editor tab shows the whole graph already; a map of it on top
  // only covers nodes.
  const [minimap, setMinimap] = useState(
    () => EMBED.host === null || typeof window === 'undefined' || window.innerWidth >= 900,
  );
  // Below this width the inspector overlays the canvas, so an embedded canvas
  // that opens narrow starts with it closed (View ▸ Toggle inspector opens it).
  const [inspectorOpen, setInspectorOpen] = useState(
    () => EMBED.host === null || typeof window === 'undefined' || window.innerWidth >= 1100,
  );
  // The palette is for adding things; an editor tab too narrow for it and a
  // graph opens with the graph (View ▸ Toggle palette brings it back).
  const [paletteOpen, setPaletteOpen] = useState(
    () => EMBED.host === null || typeof window === 'undefined' || window.innerWidth >= 900,
  );
  const [showOnboarding, setShowOnboarding] = useState(() =>
    // An editor that opened one project wants its canvas, not a tour.
    EMBED.project === null &&
    typeof localStorage !== 'undefined' && !readOnboardingSeen(localStorage),
  );
  /** Where the project files are. `null` on a host that keeps no files. */
  const [workspace, setWorkspace] = useState<WorkspaceInfo | null>(null);
  /** A change made to the open project's file by something else. */
  const [diskReview, setDiskReview] = useState<DiskReview | null>(null);
  /** "Changes since <base>": the revision compared with, and the server's
   *  answer (`null` while it is being asked). */
  const [compare, setCompare] = useState<{ base: string; result: CompareResult | null } | null>(null);
  /** The file on disk is newer than an edit made here: the person chooses. */
  const [diskConflict, setDiskConflict] = useState<DiskChange | null>(null);
  /** The file on disk is not a valid project right now. */
  const [diskInvalid, setDiskInvalid] = useState<string | null>(null);
  // Build state as a persistent pill, not a banner that scrolls away.
  const [build, setBuild] = useState<{ state: 'none' | 'building' | 'success' | 'error'; text: string }>(
    { state: 'none', text: 'No build yet' },
  );
  const [canvasSize, setCanvasSize] = useState({ width: 900, height: 700 });
  // The minimap's viewport rectangle needs the canvas's real size, so it is
  // measured rather than assumed.
  useEffect(() => {
    const el = document.querySelector('.canvas');
    if (!el) return;
    const ro = new ResizeObserver(([entry]) => {
      if (entry) {
        setCanvasSize({ width: entry.contentRect.width, height: entry.contentRect.height });
      }
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [project]);
  const workspaceRef = useRef<WorkspaceInfo | null>(null);
  /** The project as of the latest render, for callbacks that outlive one. */
  const projectRef = useRef<Project | null>(null);
  projectRef.current = project;
  const projectIdRef = useRef<string | null>(null);
  workspaceRef.current = workspace;
  projectIdRef.current = projectId;
  const [selected, setSelected] = useState<string | null>(null);
  const [error, setErrorState] = useState<ErrorPresentation | null>(null);
  const setError = useCallback((message: string | null, details?: Record<string, unknown>) => {
    setErrorState(message === null ? null : presentStudioError(message, details));
  }, []);
  const [busy, setBusy] = useState(false);
  const [saveStatus, setSaveStatus] = useState<SaveStatus>('saved');
  /** The save state as of now. Run and Build read it straight after awaiting a
   *  save, before React has re-rendered with the new state. */
  const saveStatusRef = useRef<SaveStatus>('saved');
  const updateSaveStatus = useCallback((status: SaveStatus) => {
    saveStatusRef.current = status;
    setSaveStatus(status);
  }, []);
  /** The banner a save conflict raised, and the reason the last save failed. */
  const conflictBanner = useRef<ErrorPresentation | null>(null);
  const saveFailure = useRef<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [themeIdx, setThemeIdx] = useState(() =>
    EMBED.theme === null ? 0 : Math.max(0, THEMES.findIndex((candidate) => candidate.mode === EMBED.theme)),
  );
  const pendingSave = useRef<Project | null>(null);
  const saveTimer = useRef<number | null>(null);
  const saving = useRef(false);
  const flushSaveRef = useRef<() => Promise<void>>(async () => undefined);
  const edits = useRef(new EditHistory<Project>());
  const locale = useDocumentLocale();

  // One navigation entry point with a history stack. Five ad-hoc call sites is
  // how the palette gets left showing the previous plane's catalog.
  const history = useRef(new History(readScope(typeof localStorage === 'undefined' ? undefined : localStorage)));
  const [scope, setScope] = useState<Scope>(history.current.current);
  const execution = useMemo(
    () => deriveExecution(project, scope.plane === 'workflow' ? scope.workflow : null, liveEvents, liveInputs),
    [liveEvents, liveInputs, project, scope],
  );

  const dismissOnboarding = useCallback(() => {
    writeOnboardingSeen(typeof localStorage === 'undefined' ? undefined : localStorage);
    setShowOnboarding(false);
  }, []);

  // Remember where the user was. Landing on the team plane every time is a hop
  // the common single-workflow project does not need twice.
  useEffect(() => {
    writeScope(typeof localStorage === 'undefined' ? undefined : localStorage, scope);
  }, [scope]);

  const theme = THEMES[themeIdx]!;
  useEffect(() => {
    const root = document.documentElement;
    if (theme.mode === 'auto') root.removeAttribute('data-theme');
    else root.setAttribute('data-theme', theme.mode);
  }, [theme]);

  /** Anything that changes the project re-derives findings and cost from the
   *  server, because those rules live in Rust and are not duplicated here. */
  const refresh = useCallback(async (id: string, shown?: Project) => {
    if (api.isCanonical(id)) {
      setEstimate(null);
      setDoc(null);
      try {
        const report = await workspaceApi.check(id);
        // Only nodes the canvas draws can carry a mark.
        const nodes = Object.values((shown ?? projectRef.current)?.workflows ?? {})
          .flatMap((workflow) => workflow.nodes);
        const drawn = new Set(nodes.map((node) => node.id));
        // A workflow step's finding goes on the node drawn for it; one about
        // a whole workflow, on its first step.
        const steps = new Map<string, string>();
        for (const node of nodes) {
          // A team member's finding goes on the agent it runs.
          if (node.teamMember) steps.set(node.teamMember.member, node.id);
          if (!node.step) continue;
          steps.set(node.step.node, node.id);
          if (!steps.has(node.step.workflow)) steps.set(node.step.workflow, node.id);
        }
        setFindings((report?.findings ?? []).map((finding) => toCanvasFinding(finding, drawn, steps)));
      } catch {
        // Findings are advice; failing to fetch them must not block editing.
        setFindings([]);
      }
      return;
    }
    try {
      const [f, e] = await Promise.all([api.check(id), api.estimate(id)]);
      setFindings(f);
      setEstimate(e);
      setDoc(null);
    } catch (err) {
      if (err instanceof ApiError && err.status !== 404) setError(err.message);
    }
  }, []);

  // The workspace's saved projects, for the recent list and the existing-
  // workflow picker. Failure is not fatal: creation still works without it.
  //
  // Opening Studio lands on the New project screen — always. Reopening whatever
  // was last edited put people back inside a project they may have been done
  // with, and made the deliberate act of starting something new the harder one.
  // The last project is marked in the saved list instead, so returning to it is
  // one click rather than automatic.
  useEffect(() => {
    let live = true;
    api
      .projects()
      .then((saved) => { if (live) setProjects(saved); })
      .catch(() => { if (live) setProjects([]); });
    return () => { live = false; };
  }, []);

  // Remembered only to mark it in the saved list, never to reopen it.
  useEffect(() => {
    if (projectId) writeLastProject(typeof localStorage === 'undefined' ? undefined : localStorage, projectId);
  }, [projectId]);

  // Following the held run's events is the hook's job (useLiveRun).


  const flushSave = useCallback(async () => {
    if (!projectId || saving.current || !pendingSave.current || saveStatusRef.current === 'conflict') return;
    const submitted = pendingSave.current;
    pendingSave.current = null;
    saving.current = true;
    let conflicted = false;
    let keptForRetry = false;
    updateSaveStatus('saving');
    try {
      const saved = await api.putProject(projectId, submitted);
      if (!pendingSave.current) setProject(saved);
      saveFailure.current = null;
      updateSaveStatus(pendingSave.current ? 'dirty' : 'saved');
      await refresh(projectId);
      setError(null);
    } catch (err) {
      if (err instanceof ApiError && err.status === 409) {
        conflicted = true;
        conflictBanner.current = presentStudioError(`${err.message}. Your local edit is preserved; reopen the project to load revision ${String(err.details.current_revision ?? 'current')}.`);
        updateSaveStatus('conflict');
        if (workspaceRef.current) {
          // With files there is a better answer than "reopen": choose a side.
          const current = Number(err.details.current_revision);
          setDiskConflict({
            project_id: projectId,
            revision: Number.isFinite(current) ? current : null,
            kind: 'edited',
            path: '',
            message: null,
          });
        } else {
          setErrorState(conflictBanner.current);
        }
      } else {
        // Keep the edit pending, so saving again (or Run, which saves first)
        // retries it. An edit made meanwhile is newer and is saved instead.
        keptForRetry = pendingSave.current === null;
        pendingSave.current ??= submitted;
        saveFailure.current = err instanceof Error ? err.message : String(err);
        updateSaveStatus('error');
        setError(saveFailure.current);
      }
    } finally {
      saving.current = false;
      if (pendingSave.current && !conflicted && !keptForRetry) {
        saveTimer.current = window.setTimeout(() => void flushSaveRef.current(), 250);
      }
    }
  }, [projectId, refresh, updateSaveStatus]);
  flushSaveRef.current = flushSave;

  /** Waits for the save in flight, saves whatever is still pending, and says
   *  whether Run or Build may start. Both build the last saved revision, so
   *  after a failed or conflicting save they must not. */
  const settlePendingSave = useCallback(async (action: 'run' | 'build') => {
    // A second round saves an edit made while the first save was in flight.
    for (let round = 0; round < 2; round += 1) {
      while (saving.current) await wait(25);
      if (!pendingSave.current || saveStatusRef.current === 'conflict') break;
      await flushSaveRef.current();
      if (saveStatusRef.current === 'error') break;
    }
    while (saving.current) await wait(25);
    return gateOnSave({
      status: saveStatusRef.current,
      conflict: conflictBanner.current,
      failure: saveFailure.current,
    }, action);
  }, []);

  const queueSave = useCallback((next: Project, recordHistory: boolean) => {
    if (!projectId) return;
    if (recordHistory && project && project !== next) {
      edits.current.record(project);
    }
    setProject(next);
    pendingSave.current = next;
    updateSaveStatus('dirty');
    if (saveTimer.current !== null) window.clearTimeout(saveTimer.current);
    saveTimer.current = window.setTimeout(() => void flushSaveRef.current(), 650);
  }, [project, projectId, updateSaveStatus]);

  const save = useCallback(async (next: Project) => queueSave(next, true), [queueSave]);

  const navigate = useCallback((s: Scope) => {
    history.current.go(s);
    setScope(history.current.current);
    setSelected(null);
  }, []);

  const move = useCallback((delta: -1 | 1) => {
    setScope(history.current.move(delta));
    setSelected(null);
  }, []);

  // The document is fetched for whichever scope is open, and re-fetched when the
  // project changes — `doc` is cleared on save so this reloads it.
  useEffect(() => {
    if (!project || tab !== 'document' || doc !== null) return;
    const key = scope.plane === 'workflow' ? scope.workflow : null;
    if (!projectId) return;
    api.document(projectId, key).then(setDoc).catch(() => setDoc('# could not render the document'));
  }, [project, tab, doc, scope]);

  useEffect(() => {
    setDoc(null);
  }, [scope]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.altKey) return;
      if (e.key === 'ArrowLeft') { e.preventDefault(); move(-1); }
      if (e.key === 'ArrowRight') { e.preventDefault(); move(1); }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [move]);

  /** Adopt a freshly created or opened project. The server says which plane to
   *  open on, because the start decides it — a team start opens on the team. */
  const adopt = useCallback(
    async (c: Created) => {
      setProject(c.project);
      setProjectId(c.id);
      pendingSave.current = null;
      edits.current.clear();
      updateSaveStatus('saved');
      navigate(c.opens.plane === 'team' ? TEAM : wf(c.opens.workflow));
      await refresh(c.id);
      // The list is stale the moment a project is added to it.
      api.projects().then(setProjects).catch(() => {});
    },
    [navigate, refresh],
  );

  /** One handler for the five non-template starts: the server derives runtime, shape
   *  and opening plane from the start, so there is no branching here. */
  const create = async (name: string, start: StartId, sources: WorkflowRef[], brief?: string) => {
    setBusy(true);
    setError(null);
    try {
      await adopt(await api.newProject({
        name,
        start,
        sources,
        ...(brief === undefined ? {} : { brief }),
      }));
      // With files there is a builder: hand it the description, so the
      // starting flow is reshaped for what was actually asked.
      if (start === 'describe' && brief?.trim() && workspaceRef.current) {
        setDockTab('builder');
        setBuilderKickoff({
          nonce: Date.now(),
          message: `Reshape this starting flow so that it does this: ${brief.trim()}`,
        });
      }
    } catch (err) {
      // A name collision is reported here, before the canvas opens. Req 1.4.
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const createFromLibrary = async (name: string, templateId: string) => {
    setBusy(true);
    setError(null);
    try {
      await adopt(await api.newFromLibrary(name, templateId));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const openSaved = async (id: string) => {
    setBusy(true);
    setError(null);
    try {
      const p = await api.getProject(id);
      setProject(p);
      setProjectId(id);
      setLiveRun(null);
      setLiveEvents([]);
      setLiveInputs([]);
      setRuntimeState(null);
      pendingSave.current = null;
      edits.current.clear();
      updateSaveStatus('saved');
      // A team opens on the team plane; a team of one opens inside its workflow.
      navigate(p.team.members.length > 1 ? TEAM : wf(p.team.members[0]?.workflow ?? 'main'));
      await refresh(id);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  /** Back to the New project screen. It is also the open dialog — the saved
   *  list lives there — so File ▸ New and File ▸ Open both land here. */
  const closeProject = useCallback(() => {
    if (saveTimer.current !== null) window.clearTimeout(saveTimer.current);
    pendingSave.current = null;
    setProject(null);
    setProjectId(null);
    setFindings([]);
    setEstimate(null);
    setRun(null);
    setLiveRun(null);
    setLiveEvents([]);
    setLiveInputs([]);
    setRuntimeState(null);
    setPipeline(null);
    setShowPipeline(false);
    setShowPreview(false);
    setGenerated(false);
    setDoc(null);
    setError(null);
    setDiskReview(null);
    setDiskConflict(null);
    setDiskInvalid(null);
    reviewBase.current = null;
    updateSaveStatus('saved');
    setBuild({ state: 'none', text: 'No build yet' });
    // The list may have changed while a project was open.
    api.projects().then(setProjects).catch(() => {});
  }, []);

  // ---- the project file on disk ---------------------------------------
  //
  // On the local host a project is a file, and other things edit it: a coding
  // agent, a text editor, `git checkout`. The canvas follows the file. A change
  // that arrives while nothing here is unsaved is loaded and shown for review;
  // one that collides with an edit made here is put to the person as a choice.

  /** The project as it was before the first unreviewed disk change. */
  const reviewBase = useRef<{ project: Project; revision: number } | null>(null);

  const refreshWorkspace = useCallback(() => {
    workspaceApi.info().then(setWorkspace).catch(() => setWorkspace(null));
  }, []);

  useEffect(() => { refreshWorkspace(); }, [refreshWorkspace, projectId]);

  const loadFromDisk = async (id: string, source = 'disk') => {
    const before = projectRef.current;
    const fromRevision = api.revision(id);
    const next = await api.getProject(id);
    if (saveTimer.current !== null) window.clearTimeout(saveTimer.current);
    pendingSave.current = null;
    edits.current.clear();
    conflictBanner.current = null;
    saveFailure.current = null;
    setError(null);
    setProject(next);
    updateSaveStatus('saved');
    setDiskConflict(null);
    setDiskInvalid(null);
    await refresh(id, next);
    const toRevision = api.revision(id);
    if (!before || fromRevision === null || toRevision === null) return;
    // Several changes before a review are one review, against where it began.
    reviewBase.current ??= { project: before, revision: fromRevision };
    const diff = diffProjects(reviewBase.current.project, next);
    if (isEmpty(diff)) {
      reviewBase.current = null;
      setDiskReview(null);
      return;
    }
    setDiskReview({
      fromRevision: reviewBase.current.revision,
      toRevision,
      diff,
      summary: summarize(diff, next),
      source,
    });
  };

  const onDiskChange = async (change: DiskChange) => {
    refreshWorkspace();
    api.projects().then(setProjects).catch(() => {});
    const id = projectIdRef.current;
    if (!id || change.project_id !== id) return;
    if (change.kind === 'invalid') {
      setDiskInvalid(change.message ?? 'The project file is not a valid project.');
      return;
    }
    if (change.kind === 'removed') {
      closeProject();
      setNotice('The project file was removed from disk, so the project was closed');
      return;
    }
    const known = api.revision(id);
    // Our own save, or a change this window has already loaded.
    if (change.revision !== null && known !== null && change.revision <= known) return;
    if (pendingSave.current || saving.current || saveStatusRef.current !== 'saved') {
      setDiskConflict(change);
      return;
    }
    try {
      await loadFromDisk(id, change.source ?? 'disk');
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };
  const diskHandler = useRef(onDiskChange);
  diskHandler.current = onDiskChange;

  const onDiskResync = async () => {
    refreshWorkspace();
    const id = projectIdRef.current;
    if (!id) return;
    const listed = (await workspaceApi.info().catch(() => null))?.projects.find((candidate) => candidate.id === id);
    const known = api.revision(id);
    if (listed && known !== null && listed.revision > known) {
      await diskHandler.current({ project_id: id, revision: listed.revision, kind: 'edited', path: listed.path ?? '', message: null });
    }
  };
  const resyncHandler = useRef(onDiskResync);
  resyncHandler.current = onDiskResync;

  // Follow the files only where there are files to follow.
  const followsFiles = workspace !== null;
  useEffect(() => {
    if (!followsFiles || typeof EventSource === 'undefined') return;
    return followWorkspace({
      onChange: (change) => void diskHandler.current(change),
      onResync: () => void resyncHandler.current(),
    });
  }, [followsFiles]);

  /** Accept what arrived from disk: it is already loaded, so this only clears
   *  the marks. */
  const keepDiskChange = () => {
    reviewBase.current = null;
    setDiskReview(null);
  };

  /** Put the project back to how it was before the disk change. The store
   *  rewrites the file, so whoever changed it sees the revert too. */
  const revertDiskChange = async () => {
    if (!projectId || !diskReview) return;
    setBusy(true);
    try {
      const restored = await api.restore(projectId, diskReview.fromRevision);
      reviewBase.current = null;
      setDiskReview(null);
      edits.current.clear();
      setProject(restored);
      await refresh(projectId, restored);
      setNotice(`Reverted to revision ${diskReview.fromRevision}. The file on disk was rewritten`);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  /** Resolve a collision by taking the file. */
  const takeDiskVersion = async () => {
    if (!projectId) return;
    setBusy(true);
    try {
      await loadFromDisk(projectId);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  /** Resolve a collision by saving this window's version over the file. */
  const keepMyVersion = async () => {
    const mine = projectRef.current;
    if (!projectId || !mine) return;
    setBusy(true);
    try {
      // Learn the current revision, so the save is against it, not a stale one.
      await api.getProject(projectId);
      conflictBanner.current = null;
      setError(null);
      setDiskConflict(null);
      updateSaveStatus('dirty');
      queueSave(mine, false);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  // An editor names the project in the URL; open it straight away.
  const embedOpened = useRef(false);
  useEffect(() => {
    if (embedOpened.current || EMBED.project === null) return;
    embedOpened.current = true;
    void openSaved(EMBED.project);
    // Runs once: `openSaved` is recreated every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Compare mode belongs to one project: another project starts without it.
  useEffect(() => {
    setCompare(null);
  }, [projectId]);

  // `?compare=HEAD` opens in compare mode once the project and workspace are known.
  const compareAsked = useRef(typeof window === 'undefined' ? null : compareFromQuery(window.location.search));
  useEffect(() => {
    if (compareAsked.current === null || !projectId || !workspace) return;
    setCompare({ base: compareAsked.current, result: null });
    compareAsked.current = null;
  }, [projectId, workspace]);

  // Ask again whenever the project changes, so the list follows the edits.
  const compareBase = compare?.base ?? null;
  const compareAnswered = compare?.result != null;
  useEffect(() => {
    if (compareBase === null || !projectId) return;
    let current = true;
    const timer = window.setTimeout(() => {
      void fetchComparison(projectId, compareBase).then((result) => {
        if (!current) return;
        setCompare((open) => (open && open.base === compareBase ? { base: compareBase, result } : open));
      });
    }, compareAnswered ? 400 : 0);
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
    // `compareAnswered` only picks the delay; it must not trigger a fetch.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [compareBase, projectId, project]);

  // Esc leaves compare mode, unless the caret is in a field.
  useEffect(() => {
    if (compareBase === null) return;
    const onKey = (event: KeyboardEvent) => {
      const tag = (event.target as HTMLElement | null)?.tagName ?? '';
      if (event.key === 'Escape' && !/^(INPUT|TEXTAREA|SELECT)$/.test(tag)) setCompare(null);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [compareBase]);

  const openCompare = (base = 'HEAD') => {
    if (!workspace || !projectId) {
      setNotice('Comparing with a commit needs a project kept as files in a workspace folder.');
      return;
    }
    setCompare({ base, result: null });
  };

  /** The canvas's `focusNode`, which exists only once the canvas hook has run. */
  const focusNodeRef = useRef<(id: string) => void>(() => {});
  const showCompared = (nodeId: string) => {
    if (scope.plane !== 'workflow') navigate(wf(project?.team.members[0]?.workflow ?? 'main'));
    setSelected(nodeId);
    setTab('inspect');
    setInspectorOpen(true);
    // After the plane (and the inspector) have laid out.
    requestAnimationFrame(() => requestAnimationFrame(() => focusNodeRef.current(nodeId)));
  };

  const openSample = async () => {
    setBusy(true);
    setError(null);
    try {
      const sampleName = 'Acme Support Team';
      // Already opened once? Open that copy. "Open the sample" means open it,
      // and a name-collision refusal here would be a dead end rather than
      // information — unlike a name the user chose themselves.
      const existing = (projects ?? []).find((p) => p.composable && p.name === sampleName);
      if (existing) {
        await openSaved(existing.id);
        return;
      }
      // Otherwise created like any other project, so it is saved, listed and
      // reopenable rather than a special in-memory case.
      await adopt(await api.newProject({ name: sampleName, start: 'blank_team' }));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  // Plane contents drive the canvas, so they are derived before the hook.
  const planeNodes = useMemo(() => {
    if (!project) return { boxes: [], terminals: [], edges: [] };
    return planeContents(scope, project);
  }, [project, scope]);

  // Sizes are measured from the rendered boxes, because a terminal pill and an
  // agent card are nothing like the same shape.
  const { register, sizes } = useMeasured();

  // Canvas edits go through `mutate`, which returns a new project; saving it is
  // what re-runs the checks, so a bad edit is caught immediately rather than at
  // build time.
  const canvas = useCanvas({
    project: project ?? ({ workflows: {}, team: { members: [], edges: [], swarms: [] } } as unknown as Project),
    scope,
    nodes: [...planeNodes.boxes, ...planeNodes.terminals].map(
      (b) => ({ id: b.id, kind: b.kind, position: b.position } as never),
    ),
    edges: planeNodes.edges,
    sizes,
    onMove: (boxId, to) => {
      if (project) void save(mutate.moveBox(project, scope, boxId, to));
    },
    onConnect: (from, to, mode) => {
      if (!project) return;
      const r = mutate.connect(project, scope, from, to, mode);
      setNotice(r.note);
      if (r.project !== project) void save(r.project);
    },
    onReconnect: (index, end, node) => {
      if (!project) return;
      const r = mutate.reconnect(project, scope, index, end, node);
      setNotice(r.note);
      if (r.project !== project) void save(r.project);
    },
    onDeleteEdge: (index) => {
      if (!project) return;
      const r = mutate.deleteEdge(project, scope, index);
      setNotice(r.note);
      if (r.project !== project) void save(r.project);
    },
    onDrop: (key, name, drop, at) => {
      if (!project) return;
      const r = mutate.applyDrop(project, scope, key, name, drop as never, at);
      setNotice(r.note);
      if (r.project !== project) {
        void save(r.project);
        if (r.select) {
          setSelected(r.select);
          setTab('inspect');
        }
      }
    },
    onArrange: (laid) => {
      if (project) void save(mutate.applyLayout(project, scope, laid));
    },
    onSelectNode: (id) => {
      setSelected(id);
      if (id) setTab('inspect');
    },
  });

  useEffect(() => {
    setTestReport(null);
    setTestsFailure(null);
    setTestedShape(null);
    setBaselineSet(false);
    // Results are kept with the workspace: show the last ones straight away,
    // marked out of date when the project has changed since.
    if (!projectId || !api.isCanonical(projectId)) return;
    let current = true;
    void testsApi.latest(projectId).then((saved) => {
      if (!current || !saved) return;
      setTestReport((shown) => shown ?? saved);
      const revision = api.revision(projectId);
      setTestedShape((shown) => shown ?? (saved.tested_revision === revision
        ? testShapeRef.current
        : `revision ${saved.tested_revision ?? 0}`));
    }).catch(() => { /* an older server has no saved results to offer */ });
    return () => { current = false; };
  }, [projectId]);
  /** Everything a test run depends on. Layout is left out: moving a node
   *  does not make a result out of date. */
  const testShape = useMemo(() => (project ? JSON.stringify([
    project.provider, project.tests ?? null, project.toolServers ?? null,
    Object.values(project.workflows).map((w) => [w.edges, w.nodes.map((n) => ({ ...n, position: null }))]),
  ]) : null), [project]);
  const testEntrypoints = useMemo(() => (project?.workflows.main?.nodes ?? [])
    .filter((n) => n.kind === 'trigger')
    .map((n) => ({ id: n.id, name: n.label })), [project]);
  const runTests = async () => {
    if (!projectId || testsRunning) return;
    setTestsRunning(true);
    setTestsFailure(null);
    try {
      // Tests run the saved project, so an edit still in flight goes first.
      const gate = await settlePendingSave('run');
      if (!gate.start) {
        setTestsFailure('The latest edits could not be saved, so the tests were not run. Resolve the save and run again.');
        if (gate.banner) setErrorState(gate.banner);
        return;
      }
      const shape = testShapeRef.current;
      setTestReport(await testsApi.run(projectId));
      setTestedShape(shape);
      setBaselineSet(false);
    } catch (err) {
      setTestsFailure(err instanceof Error ? err.message : String(err));
    } finally {
      setTestsRunning(false);
    }
  };
  const setTestBaseline = async () => {
    if (!projectId || !testReport) return;
    try {
      for (const suite of testReport.suites) {
        if (suite.run_id) await testsApi.setBaseline(projectId, suite.id, suite.run_id);
      }
      setBaselineSet(true);
      setTestsFailure(null);
    } catch (err) {
      setTestsFailure(err instanceof Error ? err.message : String(err));
    }
  };
  const testShapeRef = useRef(testShape);
  testShapeRef.current = testShape;

  // A graph should be in view the moment its plane opens, whatever the window
  // size: an editor tab is far narrower than a browser window. Waits two frames
  // so the plane is laid out and measurable.
  const reveal = useRef(canvas.reveal);
  reveal.current = canvas.reveal;
  focusNodeRef.current = canvas.focusNode;
  // Opening or closing a comparison changes the canvas height, so it counts too.
  const planeKey = projectId === null
    ? null
    : `${projectId}:${JSON.stringify(scope)}${compare?.result ? ':compare' : ''}`;
  useEffect(() => {
    if (planeKey === null) return;
    let second = 0;
    const first = requestAnimationFrame(() => {
      second = requestAnimationFrame(() => reveal.current());
    });
    return () => {
      cancelAnimationFrame(first);
      cancelAnimationFrame(second);
    };
  }, [planeKey]);

  // Delete removes the selected connection — bound after the canvas exists, and
  // never while the caret is in a field.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Delete' && e.key !== 'Backspace') return;
      const tag = (e.target as HTMLElement | null)?.tagName ?? '';
      if (/^(INPUT|TEXTAREA|SELECT)$/.test(tag)) return;
      if (canvas.selectedEdge === null && !selected) return;
      e.preventDefault();
      if (canvas.selectedEdge !== null) {
        canvas.deleteEdge(canvas.selectedEdge);
      } else if (project && selected) {
        const result = mutate.deleteBox(project, scope, selected);
        setNotice(result.note);
        if (result.project !== project) {
          setSelected(null);
          void save(result.project);
        }
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [canvas, project, save, scope, selected]);

  const undoEdit = () => {
    if (!project) return;
    const previous = edits.current.undo(project);
    if (!previous) return;
    queueSave(previous, false);
  };

  const redoEdit = () => {
    if (!project) return;
    const next = edits.current.redo(project);
    if (!next) return;
    queueSave(next, false);
  };

  const duplicateSelection = () => {
    if (!project || !selected) return;
    const result = mutate.duplicateBox(project, scope, selected);
    setNotice(result.note);
    if (result.project !== project) {
      setSelected(result.select);
      void save(result.project);
    }
  };

  const deleteSelection = () => {
    if (canvas.selectedEdge !== null) {
      canvas.deleteEdge(canvas.selectedEdge);
      return;
    }
    if (!project || !selected) return;
    const result = mutate.deleteBox(project, scope, selected);
    setNotice(result.note);
    if (result.project !== project) {
      setSelected(null);
      void save(result.project);
    }
  };

  const runProject = async (mode: 'live' | 'deterministic' = 'live', sendDefaultPrompt = true) => {
    if (!projectId) return;
    setBusy(true);
    const gate = await settlePendingSave('run');
    if (!gate.start) {
      // The conflict banner, when there is one, stays up: it says how to recover.
      if (gate.banner) setErrorState(gate.banner);
      setBusy(false);
      return;
    }
    if (api.isCanonical(projectId)) {
      setError(null);
      setBuild({ state: 'building', text: 'Preparing target…' });
      // The modal shows what the polling already knows; without it this is a
      // silent wait of up to fifteen minutes.
      setBuildWatch({ build: null, requested: false, starting: false, error: null, startedAt: Date.now() });
      setBuildWatchShown(false);
      if (buildWatchTimer.current !== null) window.clearTimeout(buildWatchTimer.current);
      // 600ms was not enough: a cache-hit build finishes around a second, so
      // the dialog still appeared for a moment. This sits above a cached build
      // and well below the point where a wait feels unacknowledged — the pill
      // covers the gap.
      buildWatchTimer.current = window.setTimeout(() => setBuildWatchShown(true), 1400);
      try {
        const started = await buildAndStart(projectId, {
          mode,
          onRequested: () => setBuildWatch((w) => (w ? { ...w, requested: true } : w)),
          onBuild: (b) => setBuildWatch((w) => (w ? { ...w, build: b } : w)),
          // The build is done; a failure past here is the run, not the build.
          onStarting: (b) => setBuildWatch((w) => (w ? { ...w, build: b, starting: true } : w)),
        });
        setLiveEvents([]);
        setLiveInputs([]);
        setRuntimeState(null);
        setLiveRunMode(mode);
        setLiveRun(started);
        setDockTab('console');
        setBuild({ state: 'success', text: 'Target ready' });
        if (buildWatchTimer.current !== null) window.clearTimeout(buildWatchTimer.current);
        setBuildWatchShown(false);
        setBuildWatch(null);
        const prompt = sendDefaultPrompt && project
          ? configuredRunPrompt(project, scope.plane === 'workflow' ? scope.workflow : null)
          : null;
        if (prompt) {
          setLiveInputs([{ id: crypto.randomUUID(), runId: started.id, text: prompt, afterSequence: 1, sentAt: Date.now() }]);
          setLiveRun({ ...started, status: 'running' });
          setLiveRun(await canonicalApi.sendInput(started.id, prompt));
        }
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err);
        setBuild({ state: 'error', text: 'Run blocked' });
        // Keep the modal open on failure: it carries the stage that failed,
        // which the pill cannot.
        // A failure is always worth showing, however fast it arrived.
        if (buildWatchTimer.current !== null) window.clearTimeout(buildWatchTimer.current);
        setBuildWatchShown(true);
        setBuildWatch((w) => (w ? { ...w, error: message } : w));
        setError(message, err instanceof ApiError ? err.details : undefined);
      } finally {
        setBusy(false);
      }
      return;
    }
    try {
      setRun(await api.runCases(projectId));
      setDockTab('tests');
    } finally {
      setBusy(false);
    }
  };

  const openPipeline = async () => {
    if (!projectId || !api.isCanonical(projectId)) return;
    setBusy(true);
    setError(null);
    try {
      setPipeline(await canonicalApi.pipelineStrategy(projectId));
      setShowPipeline(true);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const savePipeline = async () => {
    if (!projectId || !pipeline) return;
    setBusy(true);
    setError(null);
    try {
      setPipeline(await canonicalApi.savePipelineStrategy(
        projectId, pipeline.revision, pipeline.strategy,
      ));
      setShowPipeline(false);
      setNotice('Pipeline defaults saved; the executable project and snapshot identity are unchanged');
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const sendRunInput = async (text: string) => {
    if (!liveRun) return;
    setBusy(true);
    try {
      const afterSequence = liveEvents.reduce((maximum, event) => Math.max(maximum, event.sequence), 0);
      setLiveInputs((current) => [...current, {
        id: crypto.randomUUID(), runId: liveRun.id, text, afterSequence, sentAt: Date.now(),
      }]);
      setLiveRun({ ...liveRun, status: 'running' });
      setLiveRun(await canonicalApi.sendInput(liveRun.id, text));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const cancelRun = async () => {
    if (!liveRun) return;
    setBusy(true);
    try {
      setLiveRun(await canonicalApi.cancelRun(liveRun.id, 'cancelled from Studio'));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const stopRun = async () => {
    if (!liveRun) return;
    setBusy(true);
    try {
      setLiveRun(await canonicalApi.stopRun(liveRun.id));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const clearRunHistory = () => {
    setLiveEvents([]);
    setLiveInputs([]);
    setRuntimeState(null);
  };

  const respondToInterrupt = async (interruptId: string, response: string) => {
    if (!liveRun) return;
    setBusy(true);
    setError(null);
    try {
      const afterSequence = liveEvents.reduce((maximum, event) => Math.max(maximum, event.sequence), 0);
      setLiveInputs((current) => [...current, {
        id: crypto.randomUUID(), runId: liveRun.id, text: response, afterSequence, sentAt: Date.now(),
      }]);
      await canonicalApi.answerRunInterrupt(liveRun.id, interruptId, { text: response });
      setLiveRun(await canonicalApi.resumeRun(liveRun.id));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const resumeRun = async () => {
    if (!liveRun) return;
    setBusy(true);
    try { setLiveRun(await canonicalApi.resumeRun(liveRun.id)); }
    catch (err) { setError(err instanceof Error ? err.message : String(err)); }
    finally { setBusy(false); }
  };

  /** Send a message to the turn that is running. The host queues it for the
   *  turn's next model call; it never starts a turn. Throws the reason when
   *  the host refuses, for the run panel to show beside the box. */
  const steerRun = async (text: string) => {
    if (!liveRun) return;
    const runId = liveRun.id;
    const afterSequence = liveEvents.reduce((maximum, event) => Math.max(maximum, event.sequence), 0);
    try {
      const receipt = await canonicalApi.steerRun(runId, text);
      setLiveInputs((current) => [...current, {
        id: crypto.randomUUID(), runId, text, afterSequence, sentAt: Date.now(), steered: true,
      }]);
      setSentSteers((current) => [...current, { runId, id: receipt.steer_id, text }]);
    } catch (err) {
      if (err instanceof ApiError && err.details.code === 'run_no_active_turn') {
        hostRuns.refresh();
        throw new Error(steerNote('no_active_turn').text);
      }
      throw err;
    }
  };

  /** The run the Processes list last attached the dock to. */
  const attachedRun = useRef<string | null>(null);
  /** Open a run from the Processes list: its project, then its console. */
  const openRun = async (summary: Pick<RunSummary, 'id' | 'project_id'>) => {
    if (busy) return;
    setError(null);
    try {
      if (summary.project_id !== projectIdRef.current) {
        await flushSaveRef.current();
        await openSaved(summary.project_id);
        // The project did not open; its reason is already on the banner.
        if (projectIdRef.current !== summary.project_id) return;
      }
      if (liveRun?.id !== summary.id || summary.project_id !== projectId) {
        const record = await canonicalApi.run(summary.id);
        setLiveEvents([]);
        setLiveInputs([]);
        setRuntimeState(null);
        setLiveRun(record);
        attachedRun.current = record.id;
        // The person's side of the conversation is not in the event log; the
        // host keeps it, so a run opened later reads back whole.
        void canonicalApi.runInputs(record.id).then((inputs) => {
          if (attachedRun.current !== record.id) return;
          setLiveInputs(inputs.map((input) => ({
            id: input.id,
            runId: record.id,
            text: input.text,
            afterSequence: input.after_sequence,
            sentAt: Date.parse(input.sent_at) || 0,
          })));
        }).catch(() => { /* an older host keeps no inputs */ });
        if (record.status === 'stopped' || record.status === 'failed') {
          // Nothing follows a run that has ended, so its events are read once
          // for the console and timeline to show what happened.
          followEventStream({
            open: (after) => new EventSource(canonicalApi.runEventsUrl(record.id, after), { withCredentials: true }),
            kinds: RUN_EVENT_KINDS,
            after: 0,
            onEvent: (event: TargetEvent) => {
              if (attachedRun.current !== record.id) return;
              setLiveEvents((current) => current.some((candidate) =>
                candidate.session_id === event.session_id && candidate.sequence === event.sequence,
              ) ? current : [...current, event]);
            },
            ended: async () => true,
          });
        }
      }
      setDockTab('console');
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const clearFinishedRuns = async () => {
    try {
      const { cleared } = await canonicalApi.clearFinishedRuns();
      if (liveRun && cleared.includes(liveRun.id)) {
        setLiveRun(null);
        setLiveEvents([]);
        setLiveInputs([]);
        setRuntimeState(null);
      }
      hostRuns.refresh();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const inspectRunState = async () => {
    if (!liveRun) return;
    setBusy(true);
    try { setRuntimeState(await canonicalApi.runState(liveRun.id)); }
    catch (err) { setError(err instanceof Error ? err.message : String(err)); }
    finally { setBusy(false); }
  };

  useEffect(() => {
    const onCommand = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey)) return;
      const tag = (event.target as HTMLElement | null)?.tagName ?? '';
      const key = event.key.toLowerCase();
      if (key === 's') {
        event.preventDefault();
        void flushSaveRef.current();
      } else if (key === 'z' && !/^(INPUT|TEXTAREA|SELECT)$/.test(tag)) {
        event.preventDefault();
        if (event.shiftKey) redoEdit(); else undoEdit();
      } else if (key === 'd' && !/^(INPUT|TEXTAREA|SELECT)$/.test(tag)) {
        event.preventDefault();
        duplicateSelection();
      }
    };
    window.addEventListener('keydown', onCommand);
    return () => window.removeEventListener('keydown', onCommand);
  });

  /** Add a library template's agents to the open project. Pending edits are
   *  saved first; the result is reviewed like any change from outside. */
  const addFromLibrary = async (template: LibraryTemplate) => {
    if (!projectId) return;
    setBusy(true);
    try {
      await settlePendingSave('build');
      if (saveStatusRef.current !== 'saved') {
        setNotice('Save or resolve your changes before adding agents from the library');
        return;
      }
      const added = await api.addFromLibrary(projectId, template.id);
      setLibraryOpen(false);
      await loadFromDisk(projectId, `library:${template.name}`);
      setNotice(`Added ${template.name}. Talk to it through "${added.entrypoint_name}"`);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const menuActions: Record<string, () => void> = {
    'Add agents from the library…': () => {
      if (library === null) loadLibrary();
      setLibraryOpen(true);
    },
    Save: () => void flushSaveRef.current(),
    Undo: undoEdit,
    Redo: redoEdit,
    'Duplicate node': duplicateSelection,
    'Delete selection': deleteSelection,
    'Project services…': () => setTab('services'),
    'Export code': () => void openPublish(),
    'Import .agent.md': () => void openPublish(),
    'Fit to view': () => canvas.fit(),
    'Zoom in': () => canvas.zoom(0.1),
    'Zoom out': () => canvas.zoom(-0.1),
    Arrange: () => canvas.autoArrange(),
    'Toggle minimap': () => setMinimap((m) => !m),
    // These two were in the File menu with nothing behind them.
    'New project': closeProject,
    'Open project…': closeProject,
    'Compare with last commit': () => openCompare('HEAD'),
    'Toggle palette': () => setPaletteOpen((o) => !o),
    'Toggle inspector': () => setInspectorOpen((o) => !o),
    'Toggle theme': () => setThemeIdx((i) => (i + 1) % THEMES.length),
    Build: () => void runBuild(),
    Run: () => void runProject(),
    'Run tests': () => setDockTab('tests'),
    'View generated code': () => void openPublish(),
    'Publish…': () => void openPublish(),
    'Save as template': () => void openPublish(),
    'Save as reusable node': () => void openPublish(),
    ...(projectId && api.isCanonical(projectId)
      ? {
          'Enterprise Preview': () => setShowPreview(true),
          'Advanced pipeline': () => void openPipeline(),
        }
      : {}),
    'Start tutorial': () => setShowOnboarding(true),
    Documentation: () => window.open('https://github.com/zavora-ai/adk-rust', '_blank'),
  };

  const testsStale = testReport !== null && testedShape !== testShape;
  const testsPassed = !!testReport && !testsStale && testReport.totals.passed > 0
    && testReport.totals.failed === 0 && testReport.totals.not_run === 0;
  const guide = useMemo(
    () => evaluate({ project, findings, run, generated: generated || build.state === 'success', testsPassed }),
    [project, findings, run, generated, build.state, testsPassed],
  );

  const errorCount = findings.filter((f) => f.severity === 'error').length;

  const openStep = (s: GuideStep) => {
    if (s.opens === 'services') setTab('services');
    else if (s.opens === 'tests') setDockTab('tests');
    else if (s.opens === 'team') navigate(TEAM);
    else if (s.opens === 'publish') void openPublish();
  };

  const runBuild = async () => {
    if (!projectId) return;
    setBusy(true);
    const gate = await settlePendingSave('build');
    if (!gate.start) {
      // The conflict banner, when there is one, stays up: it says how to recover.
      if (gate.banner) setErrorState(gate.banner);
      setBusy(false);
      return;
    }
    if (api.isCanonical(projectId)) {
      setBuild({ state: 'building', text: 'Building…' });
      setError(null);
      try {
        const result = await canonicalApi.buildProject(projectId);
        const waiting = result.builds.filter((candidate) => candidate.status !== 'succeeded');
        if (waiting.length > 0) {
          setBuild({ state: 'building', text: 'Building…' });
          await Promise.all(waiting.map((candidate) => canonicalApi.waitForBuild(candidate.id)));
        }
        setBuild({ state: 'success', text: '✓ Built' });
        setGenerated(true);
      } catch (err) {
        setBuild({ state: 'error', text: 'Build failed' });
        setError(
          err instanceof Error ? err.message : String(err),
          err instanceof ApiError ? err.details : undefined,
        );
      } finally {
        setBusy(false);
      }
      return;
    }
    setBuild({ state: 'building', text: 'Building…' });
    try {
      const out = await api.generate(projectId);
      setBuild({ state: 'success', text: `${out.files.length} file(s)` });
      setGenerated(true);
      setError(null);
    } catch (err) {
      // The reason a project cannot build belongs on the pill, not in a banner.
      setBuild({ state: 'error', text: 'Build failed' });
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const openPublish = async () => {
    setShowPublish(true);
    setDests(null);
    if (projectId && api.isCanonical(projectId)) {
      setDests([]);
      return;
    }
    try {
      setDests(await api.preflight(projectId!));
      setError(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const runPublish = async (destination: string) => {
    setBusy(true);
    try {
      const out = await api.publish(projectId!, destination);
      setError(null);
      setGenerated(true);
      setShowPublish(false);
      setNotice(`${destination}: ${out.files.map((f) => f.path).join(', ')}`);
    } catch (err) {
      // The server sends the reasons, not a compiler dump.
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const buildModal = buildWatch && buildWatchShown ? (
    <BuildProgress
      build={buildWatch.build}
      requested={buildWatch.requested}
      starting={buildWatch.starting}
      error={buildWatch.error}
      startedAt={buildWatch.startedAt}
      onClose={() => { setBuildWatchShown(false); setBuildWatch(null); }}
    />
  ) : null;

  if (!project) {
    return (
      <>
        <Start
          projects={projects}
          library={library}
          libraryError={libraryError}
          onNeedLibrary={loadLibrary}
          onCreate={(name, start, sources, brief) => void create(name, start, sources, brief)}
          onLibrary={(name, id) => void createFromLibrary(name, id)}
          onOpen={(id) => void openSaved(id)}
          onSample={openSample}
          busy={busy}
          error={error?.message ?? null}
          lastOpened={remembered.current}
          builder={workspace !== null}
          workspaceRoot={workspace?.root ?? null}
        />
        {showOnboarding && <Onboarding onDismiss={dismissOnboarding} />}
      </>
    );
  }

  const groups = catalog(scope, project);
  const crumbs = trail(scope, project);
  const contents = planeNodes;
  const saveLabel = SAVE_LABELS[saveStatus];
  const waitingRuns = waitingCount(hostRuns.runs);
  const liveRunSummary = liveRun ? hostRuns.runs.find((candidate) => candidate.id === liveRun.id) ?? null : null;
  const steered = liveRun ? sentSteers.filter((sent) => sent.runId === liveRun.id).at(-1) : undefined;
  const lastSteer = steered
    ? { text: steered.text, status: steerOutcomes(liveEvents).get(steered.id) ?? 'accepted' as const }
    : null;
  const leftToggle = hostRuns.supported
    ? <LeftModeToggle mode={leftMode} onMode={setLeftMode} waiting={waitingRuns} />
    : null;

  return (
    <div className="app">
      <div className="topbar">
        <div className="logo">
          ADK <span>Studio</span>
        </div>
        <Menus actions={menuActions} />
        <div className="nav">
          <button
            aria-label="Back (Alt+←)"
            disabled={!history.current.canBack}
            title={
              history.current.peek(-1)
                ? `Back to ${scopeLabel(history.current.peek(-1)!, project)}`
                : 'Nothing to go back to'
            }
            onClick={() => move(-1)}
          >
            ‹
          </button>
          <button
            aria-label="Forward (Alt+→)"
            disabled={!history.current.canForward}
            title={
              history.current.peek(1)
                ? `Forward to ${scopeLabel(history.current.peek(1)!, project)}`
                : 'Nothing to go forward to'
            }
            onClick={() => move(1)}
          >
            ›
          </button>
        </div>
        <nav className="crumbs" aria-label="Scope">
          {crumbs.map((s, i) => (
            <span key={i} style={{ display: 'inline-flex', gap: 3, alignItems: 'center' }}>
              {i > 0 && <span className="sep">/</span>}
              <button
                aria-current={i === crumbs.length - 1 ? 'page' : undefined}
                onClick={() => navigate(s)}
              >
                {scopeLabel(s, project)}
              </button>
            </span>
          ))}
        </nav>
        <div className="grow" />
        {estimate && (
          <span className="chip" title={
            estimate.unpriced.length
              ? `Estimated maximum for one run: ${estimate.input.toLocaleString(locale)} derived input tokens plus ${estimate.output.toLocaleString(locale)} configured output tokens. No published cost rate exists for ${estimate.unpriced.join(', ')}, so cost is shown as unavailable.`
              : `Estimated maximum for one run: ${estimate.input.toLocaleString(locale)} input tokens derived from the workflow plus ${estimate.output.toLocaleString(locale)} configured output tokens. Cost uses the current published model rate and excludes external service charges.`
          }>
            ≤ {((estimate.input + estimate.output) / 1000).toFixed(1)}k tokens · cost {estimate.cost_label}
            {estimate.remote_calls.length > 0 && (
              <span style={{ color: 'var(--text-muted)', fontSize: 11 }}>
                {' '}+{estimate.remote_calls.length} remote
              </span>
            )}
          </span>
        )}
        {hostRuns.supported && waitingRuns > 0 && (
          <button
            className="chip warn waiting-chip"
            aria-live="polite"
            title="Runs that stopped to ask you something. Open the list."
            onClick={() => { setLeftMode('processes'); setRunFilter('waiting'); }}
          >
            {waitingRuns} waiting for you
          </button>
        )}
        {workspace && projectId && (
          <button
            type="button"
            className={`chip disk-chip${diskInvalid || diskConflict ? ' warn' : saveStatus === 'saved' ? ' good' : ''}`}
            aria-live="polite"
            title={
              `${workspace.root}/${projectFilePath(workspace, projectId) ?? workspace.project_file}\n` +
              'The canvas, the command line and coding agents all edit this file.\n' +
              'Click to see what changed since the last commit.'
            }
            aria-pressed={compare !== null}
            onClick={() => (compare ? setCompare(null) : openCompare('HEAD'))}
          >
            <span className="disk-dot" aria-hidden="true" />
            {diskInvalid
              ? 'File not valid'
              : diskConflict
                ? 'Changed on disk'
                : saveStatus === 'saved'
                  ? 'On disk · in sync'
                  : saveStatus === 'error'
                    ? 'Not saved'
                    : 'Writing to disk…'}
          </button>
        )}
        <button
          className="chip icon-chip"
          aria-label={paletteOpen ? 'Hide the palette' : 'Show the palette'}
          aria-pressed={paletteOpen}
          title={paletteOpen ? 'Hide the palette' : 'Show the palette'}
          onClick={() => setPaletteOpen((open) => !open)}
        >
          <Icon name="panelLeft" />
        </button>
        <button
          className="chip icon-chip"
          aria-label={inspectorOpen ? 'Hide the inspector' : 'Show the inspector'}
          aria-pressed={inspectorOpen}
          title={inspectorOpen ? 'Hide the inspector (⌘\\)' : 'Show the inspector (⌘\\)'}
          onClick={() => setInspectorOpen((open) => !open)}
        >
          <Icon name="panel" />
        </button>
        <button
          className="chip icon-chip"
          aria-label={`Theme: ${theme.mode}. Change theme`}
          title={`Theme: ${theme.mode} — click to change`}
          onClick={() => setThemeIdx((i) => (i + 1) % THEMES.length)}
        >
          <Icon name={theme.icon} />
        </button>
        <button
          className={`chip icon-chip${saveStatus === 'conflict' || saveStatus === 'error' ? ' warn' : ''}`}
          aria-label={`Project ${saveLabel.toLowerCase()}. Save now (⌘S)`}
          aria-live="polite"
          title={`${saveLabel} — save canonical project revision (⌘S)`}
          onClick={() => void flushSaveRef.current()}
          disabled={saveStatus === 'saving' || saveStatus === 'conflict'}
        >
          <Icon name="save" />
        </button>
        <button
          className={`bpill${build.state === 'none' ? '' : ` ${build.state}`}`}
          title={build.state === 'error' ? 'Build failed — see the banner' : build.text}
          onClick={() => { if (build.state !== 'none') setTab('findings'); }}
        >
          {build.state === 'building' && <span className="sp">◌</span>}
          {build.text}
        </button>
        <span className="divider" />
        <button className="deploy" onClick={() => void runProject()} disabled={busy}>
          <Icon name="run" size={12} /> Run
        </button>
        <button className="deploy" onClick={() => void openPublish()} disabled={busy}>
          <Icon name="deploy" size={12} /> Deploy
        </button>
      </div>

      {error && (
        <div className={`error-banner${error.action ? ' actionable' : ''}`} role="alert">
          <div className="error-copy">
            {error.title && <strong>{error.title}</strong>}
            <span>{error.message}</span>
            {error.technical && (
              <details>
                <summary>Technical details</summary>
                <code>{error.technical}</code>
              </details>
            )}
          </div>
          {error.action && (
            <a href={error.action.href} target="_top">{error.action.label} →</a>
          )}
        </div>
      )}
      {notice && (
        <div className="notice-banner" onClick={() => setNotice(null)}>
          {notice} — click to dismiss
        </div>
      )}

      {diskInvalid && (
        <div className="disk-banner warn" role="alert">
          <div className="disk-copy">
            <strong>The project file is not valid right now</strong>
            <span>Studio is showing the last good revision. {diskInvalid}</span>
          </div>
        </div>
      )}
      {diskConflict && (
        <div className="disk-banner warn" role="alert">
          <div className="disk-copy">
            <strong>This project changed on disk while you were editing</strong>
            <span>
              Something else wrote the project file{diskConflict.revision ? ` (revision ${diskConflict.revision})` : ''}.
              Your edit is still here and has not been saved.
            </span>
          </div>
          <div className="disk-actions">
            <button className="btn" onClick={() => void takeDiskVersion()} disabled={busy}>Load the version on disk</button>
            <button className="btn primary" onClick={() => void keepMyVersion()} disabled={busy}>Keep my edit</button>
          </div>
        </div>
      )}
      {compare && !diskReview && !diskConflict && (
        <CompareBanner base={compare.base} result={compare.result}
          onSelect={showCompared} onClose={() => setCompare(null)} />
      )}
      {libraryOpen && (
        <div className="library-dialog-backdrop" role="presentation"
          onClick={(event) => { if (event.target === event.currentTarget) setLibraryOpen(false); }}
          onKeyDown={(event) => { if (event.key === 'Escape') setLibraryOpen(false); }}>
          <div className="library-dialog" role="dialog" aria-modal="true" aria-labelledby="library-title">
            <div className="library-dialog-head">
              <div>
                <h2 id="library-title">Add agents from the library</h2>
                <p>
                  The template's agents are placed beside yours, with an entrypoint of their own to talk to them and
                  their tests. Nothing you have is changed, and you review the result like any other change.
                </p>
              </div>
              <button type="button" className="icon-btn" aria-label="Close" onClick={() => setLibraryOpen(false)}>×</button>
            </div>
            <Library listing={library} error={libraryError} actionLabel="Add to this project" busy={busy} autoFocus
              onUse={(template) => void addFromLibrary(template)} />
          </div>
        </div>
      )}
      {diskReview && !diskConflict && (
        <div className="disk-banner" role="status">
          <div className="disk-copy">
            <strong>
              {diskReview.source === 'builder'
                ? 'The builder changed this project'
                : diskReview.source.startsWith('library:')
                  ? `Added ${diskReview.source.slice('library:'.length)} from the agent library`
                  : 'Changed on disk'}
              {' '}· revision {diskReview.fromRevision} → {diskReview.toRevision}
            </strong>
            <span>{diskReview.summary}. Marked steps are new or edited.</span>
          </div>
          <div className="disk-actions">
            <button className="btn" onClick={() => void revertDiskChange()} disabled={busy}>Revert</button>
            <button className="btn primary" onClick={keepDiskChange} disabled={busy}>Keep changes</button>
          </div>
        </div>
      )}

      <div className={`body${inspectorOpen ? '' : ' no-inspector'}${paletteOpen ? '' : ' no-left'}`}>
        {paletteOpen && <aside className="panel left">
          {guideOpen && (<div className="guide">
            <div className="ghd">
              <span>Getting there</span>
              <span className="ghd-actions">
                <b>{guide.done} of {guide.required}</b>
                <button type="button" aria-label="Hide getting started guide"
                  title="Hide guide" onClick={() => setGuideOpen(false)}>×</button>
              </span>
            </div>
            <div className="gtrack">
              <div className="gfill" style={{ width: `${(guide.done / guide.required) * 100}%` }} />
            </div>
            {guide.steps.map((s) => (
              <button
                key={s.id}
                className={`gstep${s.ok ? ' ok' : ''}${s.current ? ' current' : ''}`}
                onClick={() => openStep(s)}
              >
                <span className="mark">{s.ok ? '✓' : '○'}</span>
                <span className="label">
                  {s.title}
                  {s.optional && <span className="opt"> optional</span>}
                </span>
                {s.current && <span className="detail">{s.detail}</span>}
                {s.current && s.opens && <span className="go">Open ↗</span>}
              </button>
            ))}
          </div>)}

          {hostRuns.supported && leftMode === 'processes' ? (
            <Processes
              runs={hostRuns.runs}
              filter={runFilter}
              onFilter={setRunFilter}
              attachedRunId={liveRun?.id ?? null}
              busy={busy}
              onOpen={(summary) => void openRun(summary)}
              onClearFinished={() => void clearFinishedRuns()}
              toggle={leftToggle}
            />
          ) : (
          <PalettePanel
            title={leftToggle ?? undefined}
            groups={groups}
            query={query}
            category={category}
            onCategory={setCategory}
            view={paletteView}
            onView={setPaletteView}
            provider={project.provider}
            services={project.services}
            guideOpen={guideOpen}
            onToggleGuide={() => setGuideOpen((g) => !g)}
            onDragItem={(it, e) => canvas.startPaletteDrag(it.key, it.name, e)}
          />
          )}
        </aside>}

        <div className="center">
        <Plane
          toolbar={{
            query, onQuery: setQuery,
            provider: project.provider,
            // Writing the project is what makes the choice reach codegen; it
            // used to be local state and generated Gemini regardless.
            onProvider: (v: string) => void save({ ...project, provider: v as Provider }),
            autobuild, onAutobuild: setAutobuild,
            building: busy,
            onBuild: () => void runBuild(),
            onRun: () => void runProject(),
          }}
          scope={scope}
          minimap={minimap}
          canvasSize={canvasSize}
          sizes={sizes}
          register={register}
          boxes={contents.boxes}
          terminals={contents.terminals}
          edges={contents.edges}
          findings={findings}
          marks={diskReview
            ? { added: diskReview.diff.added, changed: diskReview.diff.changed }
            : compare?.result?.ok
              ? compareMarks(compare.result.comparison, new Set(contents.boxes.map((box) => box.id)))
              : undefined}
          selected={selected}
          canvas={canvas}
          execution={execution}
          onNavigate={navigate}
        />

        <Dock
          tab={dockTab}
          onTab={setDockTab}
          testCount={projectId && api.isCanonical(projectId) ? tabCount(testReport) : run ? `${run.passed}/${run.total}` : undefined}
          builder={workspace !== null}
          builderWorking={builderWorking}
        >
          {/* Mounted even when another tab shows, so a conversation and the
              stream behind it survive a look at the Console. */}
          {workspace !== null && projectId && (
            <div className="builder-host" hidden={dockTab !== 'builder'}>
              <Builder projectId={projectId} onWorking={setBuilderWorking} kickoff={builderKickoff} />
            </div>
          )}
          {dockTab === 'console' && (
            <Console
              project={project}
              workflow={scope.plane === 'workflow' ? scope.workflow : null}
              estimate={estimate}
              run={run}
              liveRun={liveRun}
              execution={execution}
              runtimeState={runtimeState}
              busy={busy}
              onSend={sendRunInput}
              onCancel={cancelRun}
              onStop={stopRun}
              onDemo={() => runProject('deterministic')}
              onNew={() => runProject(liveRunMode, false)}
              onClear={clearRunHistory}
              onRespondInterrupt={respondToInterrupt}
              onDecideTool={async (callId, allow, reason) => {
                if (!liveRun) return;
                try {
                  await canonicalApi.decideToolCall(liveRun.id, callId, allow, reason);
                  setError(null);
                } catch (err) {
                  setError(err instanceof Error ? err.message : String(err));
                }
              }}
              onResume={resumeRun}
              onInspectState={inspectRunState}
            />
          )}
          {dockTab === 'tests' && projectId && api.isCanonical(projectId) && (
            <ProjectTests
              suites={project.tests ?? []}
              entrypoints={testEntrypoints}
              report={testReport}
              stale={testReport !== null && testedShape !== testShape}
              running={testsRunning}
              failure={testsFailure}
              baselineSet={baselineSet}
              onChange={(tests) => void save({ ...project, tests })}
              onRun={() => void runTests()}
              onBaseline={() => void setTestBaseline()}
            />
          )}
          {dockTab === 'tests' && !(projectId && api.isCanonical(projectId)) && (
            <Tests
              project={project}
              run={run}
              busy={busy}
              onRun={async () => {
                setBusy(true);
                try {
                  setRun(await api.runCases(projectId!));
                  setError(null);
                } catch (err) {
                  setError(err instanceof Error ? err.message : String(err));
                } finally {
                  setBusy(false);
                }
              }}
              onBaseline={async () => {
                setBusy(true);
                try {
                  await api.setBaseline(projectId!);
                  setRun(await api.runCases(projectId!));
                  setError(null);
                } catch (err) {
                  setError(err instanceof Error ? err.message : String(err));
                } finally {
                  setBusy(false);
                }
              }}
            />
          )}
          {dockTab === 'timeline' && (
            <Timeline
              project={project}
              workflow={scope.plane === 'workflow' ? scope.workflow : null}
              execution={execution}
            />
          )}
        </Dock>

        {/* One line of orientation, under the dock. */}
        <div className="tip">
          {errorCount > 0
            ? <>The <b>Findings</b> tab lists what would fail at run time.</>
            : selected
              ? <>Selected <b>{selected}</b> — <b>Inspect</b> holds its settings.</>
              : <>Drag from the palette to add a step. Drop it on a wire to splice it in.</>}
        </div>
        </div>

        {inspectorOpen && <aside className="panel right">
          <div className="tabs" role="tablist">
            {(['document', 'inspect', 'findings', 'services'] as Tab[]).map((t) => (
              <button key={t} role="tab" aria-selected={tab === t} onClick={() => setTab(t)}>
                {t === 'document' ? 'Workflow' : t === 'inspect' ? 'Inspect' : t === 'findings' ? 'Findings' : 'Services'}
                {t === 'findings' && findings.length > 0 && (
                  <span className={`count${errorCount > 0 ? ' error' : ''}`}>{findings.length}</span>
                )}
              </button>
            ))}
          </div>
          <div className="scroll">
            {tab === 'document' && (
              <Document
                text={doc}
                scope={scope.plane === 'team' ? project.team.label : project.workflows[scope.workflow]?.label ?? scope.workflow}
                file={workspace && projectId ? projectFilePath(workspace, projectId) : null}
              />
            )}
            {tab === 'inspect' && hostRuns.supported && liveRun
              && liveRun.project_id === projectId
              && liveRun.status !== 'stopped' && liveRun.status !== 'failed' && (
              <RunPanel
                tokensUsed={liveRunSummary?.tokens_used ?? liveRun.tokens_used ?? 0}
                maxTokens={liveRunSummary?.max_tokens ?? liveRun.max_tokens ?? null}
                turnRunning={
                  !execution.pendingInterrupt
                  && (liveRun.status === 'running' || canSteer(liveRunSummary))
                }
                lastSteer={lastSteer}
                locale={locale}
                onSteer={steerRun}
              />
            )}
            {tab === 'inspect' && (
              <Inspector
                project={project}
                workflow={scope.plane === 'workflow' ? scope.workflow : null}
                nodeId={scope.plane === 'workflow' ? selected : null}
                memberId={scope.plane === 'team' ? selected : null}
                findings={findings}
                onChange={(next) => void save(next)}
              />
            )}
            {tab === 'findings' && <Findings findings={findings} />}
            {tab === 'services' && (
              <Services
                project={project}
                findings={findings}
                onChange={(services: ProjectServices) => void save({ ...project, services })}
              />
            )}
          </div>
        </aside>}
      </div>

      {showOnboarding && <Onboarding onDismiss={dismissOnboarding} />}

      {buildModal}
      {showPublish && (
        projectId && api.isCanonical(projectId) ? (
          <ReleaseDeploy
            projectId={projectId}
            projectName={project.name}
            busy={busy}
            onBusy={setBusy}
            onComplete={setNotice}
            onOpenRun={(runId) => void openRun({ id: runId, project_id: projectId })}
            onClose={() => setShowPublish(false)}
          />
        ) : (
          <Publish
            destinations={dests}
            busy={busy}
            onPublish={(k) => void runPublish(k)}
            onClose={() => setShowPublish(false)}
          />
        )
      )}
      {showPipeline && pipeline && (
        <Pipeline
          state={pipeline}
          busy={busy}
          onChange={(strategy) => setPipeline({ ...pipeline, strategy })}
          onSave={() => void savePipeline()}
          onClose={() => setShowPipeline(false)}
        />
      )}
      {showPreview && projectId && (
        <EnterprisePreview projectId={projectId} onClose={() => setShowPreview(false)} />
      )}
    </div>
  );
}
