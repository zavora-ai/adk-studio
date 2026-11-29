/** One inspector, driven by the field schema.
 *
 *  Replaces 14 hand-written panels. A field cannot exist in one panel's markup
 *  and nowhere in the schema, which is the drift the old arrangement invited.
 */

import { useEffect, useState } from 'react';
import { COMMON_FIELDS, actionType, visibleFields, type Field } from './actions';
import { canonicalApi, type ModelList } from './api';
import { ROUTER_ACTION } from './canonicalView';
import type { AuthoringFanIn } from './generated/AuthoringFanIn';
import type { AuthoringTeamMode } from './generated/AuthoringTeamMode';
import type { AuthoringWorkflowRouter } from './generated/AuthoringWorkflowRouter';
import { modelHint, modelsFor } from './modelsModel';
import { stepKey } from './mutate';
import { ToolServers } from './ToolServers';
import type { AgentKind, Finding, NodeSchema, Project, Reach, TeamSchema, WorkflowSchema } from './types';

type Config = Record<string, string>;

/** The model an agent runs on: free text, with the models the provider offers
 *  at its endpoint (its own, or one set with OPENAI_BASE_URL or
 *  ANTHROPIC_BASE_URL) as suggestions, and a word when the one typed is not
 *  among them. Without the list it is the plain field it always was. */
function ModelField({ provider, value, onChange }: { provider: string; value: string; onChange: (model: string) => void }) {
  const [list, setList] = useState<ModelList | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    setList(null);
    setProblem(null);
    modelsFor(provider, (asked) => canonicalApi.models(asked))
      .then((answer) => { if (current) setList(answer); })
      .catch((err: unknown) => { if (current) setProblem(err instanceof Error ? err.message : String(err)); });
    return () => { current = false; };
  }, [provider]);
  const hint = modelHint(provider, value, list, problem);
  return (
    <div className="field">
      <label htmlFor="agent-model">Model</label>
      <input id="agent-model" value={value} list="agent-model-options" autoComplete="off" spellCheck={false}
        onChange={(e) => onChange(e.target.value)} />
      <datalist id="agent-model-options">
        {(list?.models ?? []).map((model) => (
          <option key={model.id} value={model.id}>{model.name && model.name !== model.id ? model.name : undefined}</option>
        ))}
      </datalist>
      {hint && <p className={`hint${hint.tone === 'warn' ? ' warn' : ''}`}>{hint.text}</p>}
    </div>
  );
}

function FieldInput({ field, value, onChange }: { field: Field; value: string; onChange: (v: string) => void }) {
  const id = `f-${field.key}`;
  if (field.kind === 'bool') {
    return (
      <div className="field">
        <label htmlFor={id}>{field.label}</label>
        <input id={id} type="checkbox" checked={value === 'true'}
          onChange={(e) => onChange(e.target.checked ? 'true' : 'false')} />
        {field.help && <p className="hint">{field.help}</p>}
      </div>
    );
  }
  if (field.kind === 'select') {
    return (
      <div className="field">
        <label htmlFor={id}>{field.label}</label>
        <select id={id} value={value} onChange={(e) => onChange(e.target.value)}>
          <option value="">—</option>
          {field.options?.map((o) => <option key={o} value={o}>{o}</option>)}
        </select>
        {field.help && <p className="hint">{field.help}</p>}
      </div>
    );
  }
  if (field.kind === 'textarea') {
    return (
      <div className="field">
        <label htmlFor={id}>{field.label}</label>
        <textarea id={id} value={value} placeholder={field.placeholder ?? ''}
          onChange={(e) => onChange(e.target.value)} />
        {field.help && <p className="hint">{field.help}</p>}
      </div>
    );
  }
  // keyvalue is stored as newline-separated `k=v`, so it round-trips as a string
  // like every other field rather than needing its own persistence shape.
  const isKv = field.kind === 'keyvalue';
  return (
    <div className="field">
      <label htmlFor={id}>{field.label}</label>
      {isKv ? (
        <textarea id={id} value={value} placeholder="name=value, one per line"
          onChange={(e) => onChange(e.target.value)} />
      ) : (
        <input id={id} type={field.kind === 'number' ? 'number' : 'text'} value={value}
          placeholder={field.placeholder ?? ''} onChange={(e) => onChange(e.target.value)} />
      )}
      {field.help && <p className="hint">{field.help}</p>}
    </div>
  );
}

interface Props {
  project: Project;
  workflow: string | null;
  nodeId: string | null;
  memberId: string | null;
  findings: Finding[];
  onChange: (p: Project) => void;
}

export function Inspector({ project, workflow, nodeId, memberId, findings, onChange }: Props) {
  if (memberId) return <MemberInspector project={project} memberId={memberId} findings={findings} onChange={onChange} />;
  if (!workflow || !nodeId) {
    return (
      <div>
        <div className="section">
          <h4>Project<span className="emit">metadata</span></h4>
          <div className="field">
            <label htmlFor="project-name">Name</label>
            <input id="project-name" value={project.name}
              onChange={(event) => onChange({ ...project, name: event.target.value })} />
          </div>
          <div className="field">
            <label htmlFor="project-description">Description</label>
            <textarea id="project-description" value={project.description}
              onChange={(event) => onChange({ ...project, description: event.target.value })} />
          </div>
          <p className="hint">Select a node to configure its runtime behavior.</p>
        </div>
      </div>
    );
  }
  const wf = project.workflows[workflow];
  const node = wf?.nodes.find((n) => n.id === nodeId);
  if (!wf || !node) return <div className="empty">That node is gone.</div>;

  const mine = findings.filter((f) => f.workflow === workflow && f.node === nodeId);
  const config: Config = (node as { config?: Config }).config ?? {};

  const update = (patch: Partial<NodeSchema> | { config: Config }) => {
    const next = structuredClone(project);
    const target = next.workflows[workflow]!.nodes.find((n) => n.id === nodeId)!;
    Object.assign(target, patch);
    onChange(next);
  };
  const setField = (key: string, v: string) => update({ config: { ...config, [key]: v } });

  const type = node.kind === 'action' ? actionType(node.action)
    : node.kind === 'trigger' ? actionType('trigger') : undefined;

  return (
    <div>
      <div className="field">
        <label htmlFor="node-label">Name</label>
        <input id="node-label" value={node.label} onChange={(e) => update({ label: e.target.value })} />
      </div>

      {mine.length > 0 && (
        <div className="section">
          <h4>Issues</h4>
          {mine.map((f, i) => (
            <p key={i} className={`hint ${f.severity === 'error' ? 'warn' : ''}`}>{f.message}</p>
          ))}
        </div>
      )}

      {node.kind === 'agent' && (
        <div className="section">
          <h4>Agent kind<span className="emit">{agentPrimitive(node.agentKind ?? 'llm')}</span></h4>
          <div className="field">
            <label htmlFor="agent-kind">Kind</label>
            <select id="agent-kind" value={node.agentKind ?? 'llm'} onChange={(event) => {
              const agentKind = event.target.value as AgentKind;
              update({
                agentKind,
                model: isModelAgent(agentKind) ? node.model || 'gemini-2.5-flash' : '',
                instruction: isModelAgent(agentKind) ? node.instruction : '',
                sharedState: agentKind === 'parallel' ? node.sharedState ?? 'isolated' : null,
                maxIterations: agentKind === 'loop' ? node.maxIterations ?? 3 : null,
                condition: agentKind === 'conditional' ? node.condition || 'state.enabled == true' : '',
                codeRuntime: agentKind === 'code_act' ? node.codeRuntime || 'python' : '',
                maxErrorChars: agentKind === 'code_act' ? node.maxErrorChars ?? 4096 : null,
              } as Partial<NodeSchema>);
            }}>
              <option value="llm">LLM</option>
              <option value="code_act">CodeAct</option>
              <option value="sequential">Sequential</option>
              <option value="parallel">Parallel</option>
              <option value="loop">Loop</option>
              <option value="conditional">Conditional</option>
              <option value="llm_conditional">LLM-Conditional</option>
            </select>
          </div>

          {isModelAgent(node.agentKind ?? 'llm') && (
            <>
              <ModelField provider={project.provider} value={node.model}
                onChange={(model) => update({ model } as Partial<NodeSchema>)} />
              <div className="field">
                <label htmlFor="agent-instr">Instruction</label>
                <textarea id="agent-instr" value={node.instruction}
                  onChange={(e) => update({ instruction: e.target.value } as Partial<NodeSchema>)} />
              </div>
            </>
          )}

          {node.agentKind === 'code_act' && (
            <>
              <div className="field"><label htmlFor="code-runtime">Code runtime</label>
                <input id="code-runtime" value={node.codeRuntime ?? 'python'}
                  onChange={(e) => update({ codeRuntime: e.target.value } as Partial<NodeSchema>)} /></div>
              <div className="field"><label htmlFor="max-error">Maximum error characters</label>
                <input id="max-error" type="number" min="1" value={node.maxErrorChars ?? 4096}
                  onChange={(e) => update({ maxErrorChars: Number(e.target.value) } as Partial<NodeSchema>)} /></div>
            </>
          )}

          {node.agentKind === 'parallel' && (
            <div className="field"><label htmlFor="shared-state">Shared state</label>
              <select id="shared-state" value={node.sharedState ?? 'isolated'}
                onChange={(e) => update({ sharedState: e.target.value } as Partial<NodeSchema>)}>
                <option value="isolated">Isolated</option><option value="shared">Shared</option><option value="merge">Merge</option>
              </select></div>
          )}
          {node.agentKind === 'loop' && (
            <div className="field"><label htmlFor="max-iterations">Maximum iterations</label>
              <input id="max-iterations" type="number" min="1" value={node.maxIterations ?? 3}
                onChange={(e) => update({ maxIterations: Number(e.target.value) } as Partial<NodeSchema>)} /></div>
          )}
          {node.agentKind === 'conditional' && (
            <div className="field"><label htmlFor="condition-expression">Condition expression</label>
              <input id="condition-expression" value={node.condition ?? ''}
                onChange={(e) => update({ condition: e.target.value } as Partial<NodeSchema>)} />
              <p className="hint">First outgoing connection is true; second is false. Saved edges retain explicit branch roles.</p>
            </div>
          )}
          {isCompositionAgent(node.agentKind ?? 'llm') && (
            <div>
              <h4 style={{ marginTop: 12 }}>Members<span className="emit">stable component IDs</span></h4>
              {wf.edges.filter((edge) => edge.from === node.id && wf.nodes.some((candidate) => candidate.kind === 'agent' && candidate.id === edge.to)).map((edge, index) => (
                <div className="row" key={`${edge.to}-${index}`}>
                  <span>{wf.nodes.find((candidate) => candidate.id === edge.to)?.label ?? edge.to}</span>
                  <b className="mono">{edge.channel || `member:${index}`}</b>
                </div>
              ))}
              <p className="hint">Draw from this agent to another agent to add a member or route.</p>
            </div>
          )}

          {takesTools(node.agentKind ?? 'llm') && (
            <ToolServers project={project} agentId={node.id} agentName={node.label}
              attached={node.toolServers ?? []} ask={node.askBeforeTools ?? false}
              askServers={node.askServers ?? []}
              findings={findings} onChange={onChange} />
          )}
          {node.tools.length > 0 && <>
            <h4 style={{ marginTop: 12 }}>Attachments<span className="emit">not saved yet</span></h4>
            {node.tools.map((t, i) => (
              <div className="row" key={i}>
                <span>{t.name}</span>
                <button className="btn" onClick={() => {
                  const tools = node.tools.filter((_, j) => j !== i);
                  update({ tools } as Partial<NodeSchema>);
                }}>Remove</button>
              </div>
            ))}
          </>}
        </div>
      )}

      {node.kind === 'subgraph' && (
        <div className="section">
          <h4>Composed workflow<span className="emit">SubgraphNode</span></h4>
          <div className="row"><span>Workflow</span><b className="mono">{node.workflow}</b></div>
          <div className="row"><span>Channels checked</span><b className="mono">when the parent compiles</b></div>
          <p className="hint">
            A mapping naming a channel the child does not declare is a build error that names the
            channel and the side, so it never becomes an absent value mid-run.
          </p>
        </div>
      )}

      {node.kind === 'remote' && (
        <div className="section">
          <h4>Remote agent<span className="emit">/managed/v1</span></h4>
          <div className="row"><span>Agent</span><b className="mono">{node.agent}</b></div>
          <div className="row"><span>Environment</span><b className="mono">{node.environment}</b></div>
          <div className="row"><span>Tools, vault, permissions</span><b className="mono">enforced by the callee</b></div>
          <p className="hint">
            Calling an agent does not inherit your permissions or lend it your credentials — and
            because the callee owns its model and instruction, this project cannot bound its cost.
          </p>
        </div>
      )}

      {node.kind === 'team' && (
        <TeamSection node={node} wf={wf} onChange={(patch, edges) => {
          const next = structuredClone(project);
          const plane = next.workflows[workflow]!;
          Object.assign(plane.nodes.find((n) => n.id === nodeId)!, patch);
          if (edges) plane.edges = edges;
          onChange(next);
        }} />
      )}

      {node.kind === 'agent' && node.teamMember && (
        <div className="section">
          <h4>Team member<span className="emit">TeamMemberSpec</span></h4>
          <div className="row"><span>Team</span>
            <b className="mono">{wf.nodes.find((n) => n.id === node.teamMember?.team)?.label ?? 'a team'}</b></div>
          <div className="field">
            <label htmlFor="team-role">Role</label>
            <input id="team-role" value={node.teamMember.role} placeholder="billing specialist"
              onChange={(event) => update({ teamMember: { ...node.teamMember!, role: event.target.value } } as Partial<NodeSchema>)} />
          </div>
          <p className="hint">The lead sees this agent's description when it chooses whom to call, so say there what it handles.</p>
        </div>
      )}

      {(node.step || node.kind === 'action') && (
        <StepSection node={node} wf={wf} onWorkflow={(patch) => {
          // The name belongs to the workflow, so every step of it carries the edit.
          const next = structuredClone(project);
          for (const n of next.workflows[workflow]!.nodes) {
            if (n.step && n.step.workflow === node.step?.workflow) n.step = { ...n.step, ...patch };
          }
          onChange(next);
        }} onFanIn={(fanIn) => update({ fanIn } as Partial<NodeSchema>)} />
      )}

      {(node.router || (node.kind === 'action' && node.action === ROUTER_ACTION)) && (
        <RouterSection node={node} wf={wf} onRouter={(router) => {
          const next = structuredClone(project);
          const target = next.workflows[workflow]!.nodes.find((n) => n.id === nodeId)!;
          if (router) target.router = router;
          else delete target.router;
          onChange(next);
        }} onLabel={(index, label) => {
          const next = structuredClone(project);
          next.workflows[workflow]!.edges[index]!.channel = label;
          onChange(next);
        }} />
      )}

      {type && (
        <div className="section">
          <h4>{type.name}<span className="emit">{type.tag}</span></h4>
          {visibleFields(type, config).map((f) => (
            <FieldInput key={f.key} field={f} value={config[f.key] ?? ''}
              onChange={(v) => setField(f.key, v)} />
          ))}
        </div>
      )}

      {/* A router does nothing itself, and a team is its members, so neither
          has behaviour to set. */}
      {!(node.kind === 'action' && node.action === ROUTER_ACTION) && node.kind !== 'team' && (
        <div className="section">
          <h4>Behaviour<span className="emit">every node</span></h4>
          {COMMON_FIELDS.filter((f) => !f.when || f.when.is.includes(config[f.when.field] ?? '')).map((f) => (
            <FieldInput key={f.key} field={f} value={config[f.key] ?? ''}
              onChange={(v) => setField(f.key, v)} />
          ))}
        </div>
      )}
    </div>
  );
}

const FAN_IN: { value: AuthoringFanIn; label: string }[] = [
  { value: 'collect', label: 'Collect them as a list' },
  { value: 'map_merge', label: 'Merge their fields, the later winning' },
  { value: 'first', label: 'Take the first to arrive' },
];

const TEAM_MODES: { value: AuthoringTeamMode; label: string; detail: string }[] = [
  { value: 'delegate', label: 'Delegate', detail: 'The lead calls a member like a tool and carries on with its answer.' },
  { value: 'handoff', label: 'Hand off', detail: 'The lead hands the conversation to a member, who answers.' },
  { value: 'hybrid', label: 'Both', detail: 'Choose for each member below.' },
];

/** A supervisor team: what it does, how its lead reaches members, and who
 *  they are. Its connections are the relationships, so editing here edits them. */
function TeamSection({ node, wf, onChange }: {
  node: Extract<NodeSchema, { kind: 'team' }>;
  wf: WorkflowSchema;
  onChange: (patch: Partial<NodeSchema>, edges?: WorkflowSchema['edges']) => void;
}) {
  const label = (id: string) => wf.nodes.find((n) => n.id === id)?.label ?? id;
  const lead = wf.edges.find((edge) => edge.from === node.id && wf.nodes.find((n) => n.id === edge.to)?.kind === 'agent');
  const reached = (edge: WorkflowSchema['edges'][number]) =>
    edge.channel === 'delegate' || edge.channel === 'handoff';
  // Members: everyone the lead reaches, and on from them.
  const members: string[] = lead ? [lead.to] : [];
  for (let at = 0; at < members.length; at += 1) {
    for (const edge of wf.edges) {
      if (edge.from === members[at] && reached(edge) && !members.includes(edge.to)) members.push(edge.to);
    }
  }
  const relationships = wf.edges
    .map((edge, index) => ({ edge, index }))
    .filter(({ edge }) => members.includes(edge.from) && reached(edge));
  const setMode = (mode: AuthoringTeamMode) => {
    const edges = wf.edges.map((edge) => (members.includes(edge.from) && reached(edge) && mode !== 'hybrid'
      ? { ...edge, channel: mode } : edge));
    onChange({ mode } as Partial<NodeSchema>, edges);
  };
  return (
    <div className="section">
      <h4>Supervisor team<span className="emit">adk_agent::TeamSpec</span></h4>
      <div className="field">
        <label htmlFor="team-description">What the team does</label>
        <textarea id="team-description" value={node.description}
          onChange={(event) => onChange({ description: event.target.value } as Partial<NodeSchema>)} />
      </div>
      <div className="opts">
        {TEAM_MODES.map((mode) => (
          <button key={mode.value} className="opt" aria-pressed={node.mode === mode.value} onClick={() => setMode(mode.value)}>
            <b>{mode.label}</b><span>{mode.detail}</span>
          </button>
        ))}
      </div>
      <div className="row"><span>Lead</span><b className="mono">{lead ? label(lead.to) : 'none yet'}</b></div>
      {relationships.map(({ edge, index }) => (
        <div className="field" key={index}>
          <label htmlFor={`team-edge-${index}`}>{label(edge.from)} to {label(edge.to)}</label>
          <select id={`team-edge-${index}`} value={edge.channel} disabled={node.mode !== 'hybrid'}
            onChange={(event) => onChange({}, wf.edges.map((candidate, at) => (at === index ? { ...candidate, channel: event.target.value } : candidate)))}>
            <option value="delegate">Delegates</option>
            <option value="handoff">Hands off</option>
          </select>
        </div>
      ))}
      <p className="hint">
        {lead
          ? 'Drag from the team to another agent to add a member. The lead must be an LLM agent; tell it in its instruction whom to call for what.'
          : 'Drag from the team to the LLM agent that leads it, then to each member.'}
      </p>
    </div>
  );
}

/** Which workflow a step is in, its name and description, the name the step
 *  runs under, and how it takes what several steps send it. */
function StepSection({ node, wf, onWorkflow, onFanIn }: {
  node: NodeSchema;
  wf: WorkflowSchema;
  onWorkflow: (patch: { workflowName?: string; workflowDescription?: string }) => void;
  onFanIn: (fanIn: AuthoringFanIn) => void;
}) {
  const arriving = wf.edges.filter((edge) => edge.to === node.id && edge.from !== 'start').length +
    (wf.edges.some((edge) => edge.to === node.id && edge.from === 'start') ? 1 : 0);
  return (
    <div className="section">
      <h4>Workflow step<span className="emit">GraphAgent node</span></h4>
      {node.step ? (
        <>
          <div className="field">
            <label htmlFor="workflow-name">Workflow</label>
            <input id="workflow-name" value={node.step.workflowName}
              onChange={(event) => onWorkflow({ workflowName: event.target.value })} />
          </div>
          <div className="field">
            <label htmlFor="workflow-description">What the workflow does</label>
            <textarea id="workflow-description" value={node.step.workflowDescription}
              onChange={(event) => onWorkflow({ workflowDescription: event.target.value })} />
          </div>
        </>
      ) : (
        <div className="row"><span>Workflow</span><b className="mono">new, named when saved</b></div>
      )}
      <div className="row"><span>Runs as</span>
        <b className="mono">{node.step?.key ?? (stepKey(node.label) || 'named when saved')}</b></div>
      <p className="hint">
        Traces and routes call the step by this name. It stays when you rename the step.
        {node.kind === 'agent' && ' The agent\u2019s last reply is saved under it, so a router can read it.'}
      </p>
      {(arriving > 1 || node.fanIn) && (
        <div className="field">
          <label htmlFor="fan-in">When several steps lead here</label>
          <select id="fan-in" value={node.fanIn ?? 'collect'}
            onChange={(event) => onFanIn(event.target.value as AuthoringFanIn)}>
            {FAN_IN.map((option) => <option key={option.value} value={option.value}>{option.label}</option>)}
          </select>
          <p className="hint">
            The step runs once every step that can still reach it has arrived. Reached again by a
            loop, it runs with what arrived. What arrived is saved under <span className="mono">
            {`${node.step?.key ?? (stepKey(node.label) || 'step')}_fan_in`}</span>.
          </p>
        </div>
      )}
    </div>
  );
}

const ROUTE_HINT: Record<AuthoringWorkflowRouter['kind'], string> = {
  state_field: 'Label each connection with the reply that takes it, and one default for any other reply. Several labels go on one connection separated by commas.',
  boolean_field: 'Label one connection true and one false.',
  maximum_iterations: 'Label one connection continue and one done.',
  error_presence: 'Label one connection true (a step failed) and one false.',
};

/** How a step chooses where to go next, and the routes it can take. */
function RouterSection({ node, wf, onRouter, onLabel }: {
  node: NodeSchema;
  wf: WorkflowSchema;
  onRouter: (router: AuthoringWorkflowRouter | null) => void;
  onLabel: (index: number, label: string) => void;
}) {
  const router = node.router;
  const field = router && (router.kind === 'state_field' || router.kind === 'boolean_field') ? router.field : '';
  // Steps whose reply a router can read: every agent on the plane, by the
  // name it runs under.
  const readable = wf.nodes
    .filter((candidate) => candidate.kind === 'agent' && candidate.id !== node.id)
    .map((candidate) => ({ key: candidate.step?.key ?? stepKey(candidate.label), label: candidate.label }));
  const outgoing = wf.edges
    .map((edge, index) => ({ edge, index }))
    .filter(({ edge }) => edge.from === node.id && edge.to !== node.id &&
      !(node.kind === 'agent' && node.agentKind && node.agentKind !== 'llm' && node.agentKind !== 'code_act' &&
        wf.nodes.some((candidate) => candidate.id === edge.to && candidate.kind === 'agent')));
  const choose = (kind: string) => {
    if (kind === 'state_field') onRouter({ kind, field: field || readable[0]?.key || '' });
    else if (kind === 'boolean_field') onRouter({ kind, field });
    else if (kind === 'maximum_iterations') onRouter({ kind, maximum: 3 });
    else if (kind === 'error_presence') onRouter({ kind });
    else onRouter(null);
  };
  return (
    <div className="section">
      <h4>Routes<span className="emit">conditional_edge</span></h4>
      <div className="field">
        <label htmlFor="router-kind">Choose by</label>
        <select id="router-kind" value={router?.kind ?? ''} onChange={(event) => choose(event.target.value)}>
          {!(node.kind === 'action' && node.action === ROUTER_ACTION) && <option value="">Nothing: every connection runs</option>}
          <option value="state_field">What a step said</option>
          <option value="boolean_field">A true or false field</option>
          <option value="maximum_iterations">How many rounds have run</option>
          <option value="error_presence">Whether a step failed</option>
        </select>
      </div>
      {router?.kind === 'state_field' && (
        <div className="field">
          <label htmlFor="router-field">Read the reply of</label>
          <select id="router-field" value={field}
            onChange={(event) => onRouter({ kind: 'state_field', field: event.target.value })}>
            {!readable.some((step) => step.key === field) && <option value={field}>{field || '\u2014'}</option>}
            {readable.map((step) => <option key={step.key} value={step.key}>{step.label} ({step.key})</option>)}
          </select>
          <p className="hint">An agent step saves its last reply under the name it runs as.</p>
        </div>
      )}
      {router?.kind === 'boolean_field' && (
        <div className="field">
          <label htmlFor="router-field">Field</label>
          <input id="router-field" value={field} placeholder="approved"
            onChange={(event) => onRouter({ kind: 'boolean_field', field: event.target.value })} />
        </div>
      )}
      {router?.kind === 'maximum_iterations' && (
        <div className="field">
          <label htmlFor="router-maximum">Rounds</label>
          <input id="router-maximum" type="number" min="1" value={router.maximum}
            onChange={(event) => onRouter({ kind: 'maximum_iterations', maximum: Math.max(1, Number(event.target.value) || 1) })} />
        </div>
      )}
      {router && outgoing.map(({ edge, index }) => {
        const to = wf.nodes.find((candidate) => candidate.id === edge.to);
        return (
          <div className="field" key={index}>
            <label htmlFor={`route-${index}`}>To {to?.label ?? edge.to}</label>
            <input id={`route-${index}`} className="mono" value={edge.channel} placeholder="always"
              onChange={(event) => onLabel(index, event.target.value)} />
          </div>
        );
      })}
      {router && outgoing.length === 0 && <p className="hint">Draw a connection from this step to each place it can go.</p>}
      <p className="hint">{router ? ROUTE_HINT[router.kind] : 'Every connection from this step runs after it.'}</p>
    </div>
  );
}

function isModelAgent(kind: AgentKind): boolean {
  return kind === 'llm' || kind === 'code_act' || kind === 'llm_conditional';
}

/** Agents that run a model loop, which is what calls a tool. */
function takesTools(kind: AgentKind): boolean {
  return kind === 'llm' || kind === 'code_act';
}

function isCompositionAgent(kind: AgentKind): boolean {
  return ['sequential', 'parallel', 'loop', 'conditional', 'llm_conditional'].includes(kind);
}

function agentPrimitive(kind: AgentKind): string {
  return {
    llm: 'LlmAgentBuilder', code_act: 'CodeActAgent::builder', sequential: 'SequentialAgent::new',
    parallel: 'ParallelAgent::new', loop: 'LoopAgent::new', conditional: 'ConditionalAgent::new',
    llm_conditional: 'LlmConditionalAgent::builder',
  }[kind];
}

const REACH: { mode: Reach; label: string; emits: string; cost: string; detail: string }[] = [
  {
    mode: 'delegate', label: 'Delegate', emits: 'AgentTool::new(GraphAgent::from_graph(…))',
    detail: 'The caller stays in control and continues with the reply. One agent owns the final answer, and shared guardrails still apply.',
    cost: "Costs the caller a full context of the member's reply.",
  },
  {
    mode: 'handoff', label: 'Hand off', emits: '.sub_agent(…) → transfer_to_agent',
    detail: 'The member takes over the turn and answers directly. Targets are validated against an enum, so an unknown name is refused.',
    cost: 'The caller cannot post-process what the member says, and never regains the turn.',
  },
];

function MemberInspector({
  project, memberId, findings, onChange,
}: { project: Project; memberId: string; findings: Finding[]; onChange: (p: Project) => void }) {
  const team: TeamSchema = project.team;
  const member = team.members.find((m) => m.id === memberId);
  const swarm = team.swarms.find((s) => s.id === memberId);
  const coord = team.coordinator?.id === memberId ? team.coordinator : null;
  const mine = findings.filter((f) => f.member === memberId);

  const setEdgeMode = (index: number, mode: Reach) => {
    const next = structuredClone(project);
    next.team.edges[index]!.mode = mode;
    onChange(next);
  };

  if (coord) {
    const out = team.edges.filter((e) => e.from === coord.id);
    // Members the coordinator does not yet reach. Adding an edge asks how, in
    // the same two terms, because the relationship *is* the choice being made.
    const unreached = team.members.filter((m) => !out.some((e) => e.to === m.id));
    const addEdge = (to: string, mode: Reach) => {
      const next = structuredClone(project);
      next.team.edges.push({ from: coord.id, to, mode });
      onChange(next);
    };
    const drop = (index: number) => {
      const next = structuredClone(project);
      next.team.edges.splice(index, 1);
      onChange(next);
    };
    return (
      <div>
        <div className="section">
          <h4>Coordinator<span className="emit">LlmAgent</span></h4>
          <p className="hint">
            There is no coordinator type. An agent becomes one by delegating — adk derives its
            transfer targets from the sub-agents it was given.
          </p>
          <div className="row"><span>Model</span><b className="mono">{coord.model}</b></div>
        </div>
        <div className="section">
          <h4>Delegates to<span className="emit">{out.length} member(s)</span></h4>
          {out.map((e) => {
            const idx = team.edges.indexOf(e);
            const m = team.members.find((x) => x.id === e.to);
            return (
              <div key={idx} style={{ marginBottom: 10 }}>
                <div className="row"><span>{m?.label ?? e.to}</span></div>
                <div className="opts">
                  {REACH.map((r) => (
                    <button key={r.mode} className="opt" aria-pressed={e.mode === r.mode}
                      onClick={() => setEdgeMode(idx, r.mode)}>
                      <b>{r.label}</b><span>{r.detail}</span>
                    </button>
                  ))}
                </div>
                <p className="hint warn">{REACH.find((r) => r.mode === e.mode)!.cost}</p>
                <div className="row"><span>Emits</span>
                  <b className="mono">{REACH.find((r) => r.mode === e.mode)!.emits}</b></div>
                <div className="actions">
                  <button className="btn" onClick={() => drop(idx)}>Stop reaching this</button>
                </div>
              </div>
            );
          })}
          {out.length === 0 && <p className="hint">Nothing delegated yet.</p>}

          {unreached.length > 0 && (
            <>
              <h4 style={{ marginTop: 14 }}>Also reach<span className="emit">choose how</span></h4>
              {unreached.map((m) => (
                <div key={m.id} style={{ marginBottom: 10 }}>
                  <div className="row"><span>{m.label}</span></div>
                  <div className="opts">
                    {REACH.map((r) => (
                      <button key={r.mode} className="opt" onClick={() => addEdge(m.id, r.mode)}>
                        <b>{r.label}</b><span>{r.detail}</span>
                      </button>
                    ))}
                  </div>
                </div>
              ))}
            </>
          )}
        </div>
      </div>
    );
  }

  if (swarm) {
    return (
      <div>
        {mine.map((f, i) => <p key={i} className="hint warn">{f.message}</p>)}
        <div className="section">
          <h4>Swarm<span className="emit">ParallelAgent::new</span></h4>
          <div className="row"><span>Members</span><b className="mono">{swarm.members.length}</b></div>
          <div className="opts">
            {[false, true].map((shared) => (
              <button key={String(shared)} className="opt" aria-pressed={swarm.shared_state === shared}
                onClick={() => {
                  const next = structuredClone(project);
                  next.team.swarms.find((s) => s.id === memberId)!.shared_state = shared;
                  onChange(next);
                }}>
                <b>{shared ? 'Shared state' : 'Isolated'}</b>
                <span>{shared
                  ? 'Members see each other’s writes. Concurrent writers to one key need a reducer, or the last write wins.'
                  : 'Each member runs with its own context. Isolation is what makes a fan-out safe to parallelise.'}</span>
              </button>
            ))}
          </div>
          <div className="row"><span>Fan-out cost</span>
            <b className="mono">≈ {swarm.members.length}× one delegation</b></div>
        </div>
      </div>
    );
  }

  if (!member) return <div className="empty">Select something on the team plane.</div>;
  const incoming = team.edges.map((e, i) => ({ e, i })).filter(({ e }) => e.to === memberId);
  const w = project.workflows[member.workflow];

  return (
    <div>
      {mine.map((f, i) => <p key={i} className="hint warn">{f.message}</p>)}
      <div className="section">
        <h4>Workflow<span className="emit">GraphAgent</span></h4>
        <div className="row"><span>Contains</span><b className="mono">{w?.label ?? member.workflow}</b></div>
        <div className="row"><span>Nodes</span>
          <b className="mono">{w?.nodes.filter((n) => n.kind !== 'start' && n.kind !== 'end').length ?? 0}</b></div>
        <p className="hint">
          <span className="mono">GraphAgent::from_graph</span> wraps a compiled graph as an ordinary
          Agent. That is what lets a whole workflow stand in a team as one member.
        </p>
      </div>
      <div className="section">
        <h4>Reached by<span className="emit">{incoming.length || 'nothing'}</span></h4>
        {incoming.length === 0 && (
          <p className="hint">Nothing reaches this member yet. Draw an edge to it on the team plane.</p>
        )}
        {incoming.map(({ e, i }) => {
          const from = e.from === team.coordinator?.id
            ? team.coordinator.label
            : team.members.find((m) => m.id === e.from)?.label ?? e.from;
          return (
            <div key={i} style={{ marginBottom: 10 }}>
              <div className="row"><span>{from}</span>
                <b className="mono">{REACH.find((r) => r.mode === e.mode)!.emits}</b></div>
              <div className="opts">
                {REACH.map((r) => (
                  <button key={r.mode} className="opt" aria-pressed={e.mode === r.mode}
                    onClick={() => setEdgeMode(i, r.mode)}>
                    <b>{r.label}</b><span>{r.detail}</span>
                  </button>
                ))}
              </div>
            </div>
          );
        })}
        <p className="hint">
          How a member is reached lives on the <b>edge</b>, not here — two callers can legitimately
          reach the same workflow different ways.
        </p>
      </div>
    </div>
  );
}
