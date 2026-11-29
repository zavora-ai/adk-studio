/** Both planes render here: they share pan, zoom, drag and edge manipulation —
 *  but they mean different things. A team edge is dotted because it means "may
 *  delegate at run time"; a workflow edge is solid because it means "then". */

import { anchors, wirePath } from './canvas';
import { Minimap } from './Minimap';
import { sizeOf, type Sizes } from './useMeasured';
import { colorFor, iconFor } from './icons';
import { kindBadge } from './boxes';
import { Icon } from './Icon';
import { type Scope, wf } from './scope';
import type { CanvasApi } from './useCanvas';
import type { ExecutionModel } from './execution';
import type { Finding, NodeSchema } from './types';

export interface Box {
  id: string;
  label: string;
  kind: string;
  meta: string;
  position: [number, number];
  child?: string;
  /** Attached guardrails, with the direction each applies in. */
  guards?: string[];
  /** Names of the tool servers an agent may call. */
  tools?: string[];
  /** The agent draws forms and cards. */
  draws?: boolean;
  /** A subgraph's channel mapping into and out of its parent. */
  ports?: { side: 'in' | 'out'; parent: string; child: string }[];
}

export interface ToolbarState {
  query: string;
  onQuery: (q: string) => void;
  provider: string;
  onProvider: (p: string) => void;
  autobuild: boolean;
  onAutobuild: (on: boolean) => void;
  onBuild: () => void;
  onRun: () => void;
  building: boolean;
}

interface Props {
  scope: Scope;
  boxes: Box[];
  /** Terminals draw as pills and take no handles. */
  terminals: Box[];
  edges: { from: string; to: string; label?: string }[];
  findings: Finding[];
  /** Steps a change from disk added or edited, shown until it is reviewed. */
  marks?: { added: string[]; changed: string[] } | undefined;
  selected: string | null;
  canvas: CanvasApi;
  /** Set false from View → Toggle minimap. */
  minimap: boolean;
  canvasSize: { width: number; height: number };
  sizes: Sizes;
  register: (id: string) => (el: HTMLElement | null) => void;
  toolbar: ToolbarState;
  execution: ExecutionModel;
  onNavigate: (s: Scope) => void;
}

/** The label under the ghost. Empty for a plain canvas placement: the demo said
 *  nothing there, and a label on every state trains people to ignore it. */
function ghostWhy(drop: CanvasApi['drag'] extends null ? never : NonNullable<CanvasApi['drag']>['drop']): string {
  switch (drop.on) {
    case 'nothing': return drop.why;
    case 'edge': return 'insert on this edge';
    case 'swarm': return 'join this swarm';
    default: return '';
  }
}

/** Boxes and terminals share a shape, so anchoring can treat them alike. */
const asNode = (b: Box): NodeSchema =>
  ({ id: b.id, position: b.position } as unknown as NodeSchema);

export function Plane({
  scope, boxes, terminals, edges, findings, selected, canvas, minimap, canvasSize,
  sizes, register, toolbar, execution, onNavigate, marks,
}: Props) {
  const team = scope.plane === 'team';
  const all = [...boxes, ...terminals];
  const byId = (id: string) => {
    const b = all.find((x) => x.id === id);
    return b ? asNode(b) : undefined;
  };
  const kindById = (id: string) => all.find((x) => x.id === id)?.kind;
  const size = (id: string) => sizeOf(sizes, id, kindById(id));

  const flagsFor = (id: string) =>
    findings.filter((f) =>
      team ? f.member === id : f.workflow === (scope as { workflow: string }).workflow && f.node === id,
    );

  const { viewport: v, drag, pending } = canvas;
  const visited = new Set(execution.path);
  const activeNode = execution.activeNodeId;
  const activeIndex = activeNode ? execution.path.lastIndexOf(activeNode) : -1;
  const activeEdge = activeIndex > 0
    ? { from: execution.path[activeIndex - 1], to: execution.path[activeIndex] }
    : null;

  return (
    <div
      className={`canvas${team ? ' team' : ''}${drag ? ' dropping' : ''}`}
      ref={canvas.bind}
      onPointerDown={canvas.onPointerDown}
      onWheel={canvas.onWheel}
    >
      <div className="grid" />
      <div className={`band${team ? ' team' : ''}`}>{team ? 'Team plane' : 'Workflow plane'}</div>

      <div className="viewport" style={{ transform: `translate(${v.x}px, ${v.y}px) scale(${v.k})` }}>
        <svg className="wires" style={{ overflow: 'visible' }}>
          {edges.map((e, i) => {
            const a = anchors(byId(e.from), byId(e.to), size);
            if (!a) return null;
            const d = wirePath(a.x1, a.y1, a.x2, a.y2);
            const hot = canvas.drag !== null && canvas.hoverEdge === i;
            const sel = canvas.selectedEdge === i;
            return (
              <g key={i}>
                {/* Invisible fat path: the browser hit-tests it, so a 2px wire
                    is still grabbable without sampling geometry by hand. */}
                <path className="wirehit" d={d}
                  onPointerDown={(ev) => { ev.stopPropagation(); canvas.selectEdge(sel ? null : i); }} />
                <path
                  className={`wire${team ? ' may' : ''}${hot ? ' hot' : ''}${sel ? ' sel' : ''}${activeEdge?.from === e.from && activeEdge.to === e.to ? ' executing' : ''}${visited.has(e.from) && visited.has(e.to) ? ' executed' : ''}`}
                  d={d}
                />
                {e.label && (
                  <text className="wlabel" x={(a.x1 + a.x2) / 2} y={(a.y1 + a.y2) / 2 - 7}
                    textAnchor="middle">
                    {e.label}
                  </text>
                )}
              </g>
            );
          })}
          {/* The wire being drawn, from a handle or a dragged endpoint. */}
          {canvas.pointer && (canvas.gesture.kind === 'link' || canvas.gesture.kind === 'relink') && (() => {
            const g = canvas.gesture;
            const anchorId = g.kind === 'link'
              ? g.from
              : (edges[g.index]?.[g.end === 'from' ? 'to' : 'from'] ?? '');
            const n = byId(anchorId);
            if (!n) return null;
            const s = size(anchorId);
            const from = { x: n.position[0] + s.w, y: n.position[1] + s.h / 2 };
            return (
              <path className="wire temp"
                d={wirePath(from.x, from.y, canvas.pointer.x, canvas.pointer.y)} />
            );
          })()}
        </svg>

        {terminals.map((t) => (
          <div
            key={t.id}
            ref={register(t.id)}
            className={`terminal${visited.has(t.id) ? ' executed' : ''}${activeNode === t.id ? ' executing' : ''}`}
            style={{ left: t.position[0], top: t.position[1] }}
            onPointerDown={(e) => canvas.onNodePointerDown(e, t.id)}
          >
            {t.label}
          </div>
        ))}

        {boxes.map((b) => {
          const flags = flagsFor(b.id);
          const dropTarget = drag?.drop.on === 'agent' && drag.drop.node === b.id;
          const swarmTarget = drag?.drop.on === 'swarm' && drag.drop.node === b.id;
          // While an attachment is in flight, dim what it cannot land on.
          const dimmed =
            !!drag && drag.drop.on === 'nothing' && !dropTarget && !swarmTarget &&
            (drag.key.startsWith('guard_') || drag.key.startsWith('t_') ||
             drag.key.startsWith('mem_') || drag.key.startsWith('art_'));
          return (
            <div
              key={b.id}
              className={
                'node' +
                (selected === b.id ? ' selected' : '') +
                (flags.length ? ' flagged' : '') +
                (b.kind === 'remote' ? ' remote' : '') +
                (b.kind === 'swarm' ? ' swarmbox' : '') +
                (visited.has(b.id) ? ' executed' : '') +
                (activeNode === b.id ? ' executing' : '') +
                (dropTarget || swarmTarget ? ' target' : '') +
                (dimmed ? ' dimmed' : '') +
                (marks?.added.includes(b.id) ? ' disk-added' : '') +
                (marks?.changed.includes(b.id) ? ' disk-changed' : '')
              }
              ref={register(b.id)}
              style={{ left: b.position[0], top: b.position[1] }}
              onPointerDown={(e) => canvas.onNodePointerDown(e, b.id)}
            >
              {/* Four handles, so a wire can leave any side. */}
              {(['t', 'r', 'b', 'l'] as const).map((side) => (
                <span
                  key={side}
                  className={`handle ${side}`}
                  title="Drag to connect"
                  onPointerDown={(e) => canvas.onHandlePointerDown(e, b.id)}
                />
              ))}
              <div className="head">
                <span className="swatch" style={{ background: colorFor(b.kind) }}>
                  <Icon name={iconFor(b.kind)} size={13} />
                </span>
                <span className="title">{b.label}</span>
                <span className="kind">{kindBadge(b.kind)}</span>
                {flags.length > 0 && (
                  <span className="warn" title={flags.map((f) => f.message).join('\n\n')}>!</span>
                )}
              </div>
              {b.meta && <div className="meta">{b.meta}</div>}
              {b.guards && b.guards.length > 0 && (
                <div className="lane">
                  {b.guards.map((g) => (
                    <span key={g} className="gc">{g}</span>
                  ))}
                </div>
              )}
              {((b.tools && b.tools.length > 0) || b.draws) && (
                <div className="lane">
                  {b.draws && (
                    <span className="tc dc" title="Draws forms and cards in the conversation">draws</span>
                  )}
                  {(b.tools ?? []).map((tool) => (
                    <span key={tool} className="tc" title={`Tool server: ${tool}`}>
                      <Icon name="tool" size={10} />{tool}
                    </span>
                  ))}
                </div>
              )}
              {b.ports && b.ports.length > 0 && (
                <div className="ports">
                  {b.ports.map((pt) => (
                    <div key={`${pt.side}:${pt.parent}:${pt.child}`} className="pt2">
                      <span className="io">{pt.side}</span>
                      {/* An out port reads child → parent: the direction the
                          value actually travels. */}
                      <span className="c">{pt.side === 'in' ? pt.parent : pt.child}</span>
                      <span style={{ color: 'var(--text-muted)' }}>→</span>
                      <span className="c">{pt.side === 'in' ? pt.child : pt.parent}</span>
                    </div>
                  ))}
                </div>
              )}
              {b.child && (
                <button
                  className="enter"
                  onPointerDown={(e) => e.stopPropagation()}
                  onClick={(e) => {
                    e.stopPropagation();
                    onNavigate(wf(b.child!));
                  }}
                >
                  Open {team ? 'workflow' : 'subgraph'} ↗
                </button>
              )}
            </div>
          );
        })}

        {/* Endpoint dots on the selected edge: drag either end to reconnect. */}
        {canvas.selectedEdge !== null && (() => {
          const e = edges[canvas.selectedEdge];
          if (!e) return null;
          const a = anchors(byId(e.from), byId(e.to), size);
          if (!a) return null;
          const index = canvas.selectedEdge;
          return (
            <>
              <div className="endpoint" style={{ left: a.x1, top: a.y1 }} title="Drag to reconnect"
                onPointerDown={(ev) => canvas.onEndpointPointerDown(ev, index, 'from')} />
              <div className="endpoint" style={{ left: a.x2, top: a.y2 }} title="Drag to reconnect"
                onPointerDown={(ev) => canvas.onEndpointPointerDown(ev, index, 'to')} />
              <button className="cut" title="Remove this connection"
                style={{ left: (a.x1 + a.x2) / 2, top: (a.y1 + a.y2) / 2 }}
                onPointerDown={(ev) => { ev.stopPropagation(); canvas.deleteEdge(index); }}>
                ✕
              </button>
            </>
          );
        })()}
      </div>

      {/* Search and the provider selector sit on the canvas rather than in the
          palette header, which keeps a 12-group catalog from being squeezed. */}
      <div className="toolbar left" onPointerDown={(e) => e.stopPropagation()}>
        <span className="ti"><Icon name="search" size={13} /></span>
        <input
          type="search"
          value={toolbar.query}
          placeholder="Search palette…"
          aria-label="Search palette"
          onChange={(e) => toolbar.onQuery(e.target.value)}
        />
        <span className="tdiv" />
        <select
          value={toolbar.provider}
          aria-label="Model provider"
          onChange={(e) => toolbar.onProvider(e.target.value)}
        >
          <option value="gemini">Gemini</option>
          <option value="openai">OpenAI</option>
          <option value="anthropic">Anthropic</option>
        </select>
      </div>

      {/* Toolbar sits above the transform so it does not scale. */}
      <div className="toolbar" onPointerDown={(e) => e.stopPropagation()}>
        <button onClick={canvas.autoArrange} title="Lay out left to right"><Icon name="arrange" /><span className="lbl">Arrange</span></button>
        <span className="tdiv" />
        <button onClick={() => canvas.zoom(-0.1)} title="Zoom out" aria-label="Zoom out"><Icon name="minus" /></button>
        <span className="zoom">{Math.round(v.k * 100)}%</span>
        <button onClick={() => canvas.zoom(0.1)} title="Zoom in" aria-label="Zoom in"><Icon name="plus" /></button>
        <span className="tdiv" />
        <button onClick={canvas.fit} title="Fit everything in view"><Icon name="fit" /><span className="lbl">Fit</span></button>
        <span className="tdiv" />
        <button onClick={toolbar.onBuild} disabled={toolbar.building}
          title="Generate the project and check it"><Icon name="build" /><span className="lbl">Build</span></button>
        <button onClick={toolbar.onRun} disabled={toolbar.building}
          title="Run the verification cases"><Icon name="run" /><span className="lbl">Run</span></button>
        <span className="tdiv" />
        <label className="sw" title="Re-check whenever the graph changes">
          <input type="checkbox" checked={toolbar.autobuild}
            onChange={(e) => toolbar.onAutobuild(e.target.checked)} />
          <span className="lbl">autobuild</span>
        </label>
      </div>

      {/* Duplicates the toolbar deliberately: this is where React Flow's
          controls sit, so the reach is already learned. */}
      <div className="ctrls" onPointerDown={(e) => e.stopPropagation()}>
        <button title="Zoom in" aria-label="Zoom in" onClick={() => canvas.zoom(0.1)}><Icon name="plus" /></button>
        <button title="Zoom out" aria-label="Zoom out" onClick={() => canvas.zoom(-0.1)}><Icon name="minus" /></button>
        <button title="Fit view" aria-label="Fit view" onClick={canvas.fit}><Icon name="fit" /></button>
        <button title={canvas.locked ? 'Unlock interactivity' : 'Lock interactivity'}
          aria-label={canvas.locked ? 'Unlock interactivity' : 'Lock interactivity'}
          onClick={canvas.toggleLock}><Icon name={canvas.locked ? 'lock' : 'unlock'} /></button>
      </div>

      {minimap && (
        <Minimap boxes={boxes} terminals={terminals} sizes={sizes}
          viewport={v} canvasSize={canvasSize} />
      )}

      {boxes.length === 0 && (
        <div className="empty canvas-empty">
          Nothing here yet. Drag something from the palette.
        </div>
      )}

      {/* A dashed placeholder the size of a node, at the point it would land. */}
      {drag?.drop.on === 'canvas' && canvas.pointer && (
        <div className="viewport" style={{ transform: `translate(${v.x}px, ${v.y}px) scale(${v.k})` }}>
          <div className="dropmark"
            style={{ left: canvas.pointer.x - 88, top: canvas.pointer.y - 22 }} />
        </div>
      )}

      {/* A + on the wire the node would be spliced into. */}
      {drag?.drop.on === 'edge' && canvas.pointer && (
        <div className="viewport" style={{ transform: `translate(${v.x}px, ${v.y}px) scale(${v.k})` }}>
          <div className="insmark" style={{ left: canvas.pointer.x, top: canvas.pointer.y }}>+</div>
        </div>
      )}

      {/* The ghost follows the pointer and says where it may land. */}
      {drag && (
        <div
          className={`ghost${drag.drop.on === 'nothing' ? ' bad' : ''}`}
          style={{ left: drag.screen.x, top: drag.screen.y }}
        >
          <span className="swatch" style={{ background: colorFor(drag.key) }}>
            <Icon name={iconFor(drag.key)} size={11} />
          </span>
          <span>{drag.name}</span>
          {ghostWhy(drag.drop) && <span className="why">{ghostWhy(drag.drop)}</span>}
        </div>
      )}

      {/* Delegate or hand off, asked at the moment the edge is drawn. */}
      {pending && (
        <div className="askmode" style={{ left: pending.at.x, top: pending.at.y }}>
          <div className="askt">How does this reach it?</div>
          <button onClick={() => canvas.resolvePending('delegate')}>
            <b>Delegate</b>
            <span>The caller keeps the turn and continues with the reply.</span>
            <span className="cost">Costs it a full context of the reply.</span>
          </button>
          <button onClick={() => canvas.resolvePending('handoff')}>
            <b>Hand off</b>
            <span>The member takes over the turn and answers directly.</span>
            <span className="cost">The caller never regains the turn.</span>
          </button>
          <button className="cancel" onClick={() => canvas.resolvePending(null)}>Cancel</button>
        </div>
      )}
    </div>
  );
}
