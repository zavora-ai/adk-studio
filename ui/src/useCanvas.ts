/** Canvas interaction.
 *
 *  One state machine for pan, zoom, node drag, palette drop and edge
 *  manipulation, so the modes cannot fight each other. The prototype learned
 *  this the hard way: separate listeners meant a node drag and an edge
 *  reconnect could both think they were active.
 *
 *  The gesture lives in a **ref**, mutated synchronously, and the window
 *  listeners are attached **once**. That is the prototype's model — a mutable
 *  `drag` variable read live by a `mousemove` handler bound at load.
 *
 *  Holding it in React state instead does not work, and the failure is silent:
 *  a listener registered during `pointerdown` captures the closure from the
 *  render where the gesture was still `idle`, because `setGesture` has not
 *  re-rendered yet. Every subsequent move then reads `idle` and does nothing —
 *  pan and node drag both appear completely dead while every unit test passes.
 */

import { useCallback, useEffect, useRef, useState } from 'react';
import {
  IDENTITY, edgeUnder, fitPadding, fitTo, resolveDrop, snap, toCanvas, withinCanvas,
  type DropKind, type Viewport,
} from './canvas';
import type { Scope } from './scope';
import { sizeOf, type Sizes } from './useMeasured';
import type { NodeSchema, Project, Reach } from './types';

/** What the pointer is currently doing. Exactly one at a time. */
type Gesture =
  | { kind: 'idle' }
  | { kind: 'pan'; sx: number; sy: number; ox: number; oy: number }
  | { kind: 'node'; id: string; sx: number; sy: number; ox: number; oy: number }
  /** Dragging from a handle to make a new edge. */
  | { kind: 'link'; from: string }
  /** Dragging one end of an existing edge to somewhere else. */
  | { kind: 'relink'; index: number; end: 'from' | 'to' };

export interface DragItem {
  key: string;
  name: string;
  /** Where the ghost sits, in screen coordinates. */
  screen: { x: number; y: number };
  drop: DropKind;
}

/** A pending team edge waiting for its mode. Asked at the moment the edge is
 *  drawn, because the relationship *is* what is being created. */
export interface PendingEdge {
  from: string;
  to: string;
  at: { x: number; y: number };
}

export interface CanvasApi {
  viewport: Viewport;
  gesture: Gesture;
  drag: DragItem | null;
  linkFrom: string | null;
  pointer: { x: number; y: number } | null;
  hoverEdge: number | null;
  selectedEdge: number | null;
  pending: PendingEdge | null;
  /** When locked, nothing on the canvas moves — the prototype's 🔒. */
  locked: boolean;
  toggleLock: () => void;

  bind: (el: HTMLDivElement | null) => void;
  onPointerDown: (e: React.PointerEvent) => void;
  onNodePointerDown: (e: React.PointerEvent, id: string) => void;
  onHandlePointerDown: (e: React.PointerEvent, id: string) => void;
  onEndpointPointerDown: (e: React.PointerEvent, index: number, end: 'from' | 'to') => void;
  onWheel: (e: React.WheelEvent) => void;
  startPaletteDrag: (key: string, name: string, e: React.PointerEvent) => void;
  selectEdge: (index: number | null) => void;
  deleteEdge: (index: number) => void;
  resolvePending: (mode: Reach | null) => void;
  zoom: (delta: number) => void;
  fit: () => void;
  /** Bring the whole graph into view without magnifying it: what a project
   *  should look like the moment it opens. */
  reveal: () => void;
  /** Bring one node to the middle of the view at the current zoom, for a
   *  list item (a finding, a change) that points at a node off screen. */
  focusNode: (id: string) => void;
  autoArrange: () => void;
}

interface Options {
  project: Project;
  scope: Scope;
  /** Nodes on the current plane, in canvas coordinates. */
  nodes: NodeSchema[];
  edges: { from: string; to: string }[];
  /** Measured box sizes, so hit-testing matches what is on screen. */
  sizes: Sizes;
  onMove: (id: string, position: [number, number]) => void;
  onConnect: (from: string, to: string, mode?: Reach) => void;
  onReconnect: (index: number, end: 'from' | 'to', node: string) => void;
  onDeleteEdge: (index: number) => void;
  onDrop: (key: string, name: string, drop: DropKind, at: { x: number; y: number }) => void;
  onArrange: (nodes: NodeSchema[]) => void;
  onSelectNode: (id: string | null) => void;
}

export function useCanvas(o: Options): CanvasApi {
  const el = useRef<HTMLDivElement | null>(null);
  const [viewport, setViewportState] = useState<Viewport>(IDENTITY);
  const [gesture, setGestureState] = useState<Gesture>({ kind: 'idle' });
  const [drag, setDragState] = useState<DragItem | null>(null);

  // Refs are what the listeners read; the state above exists only so React
  // repaints. Every write goes through the setters below so the two cannot
  // diverge.
  const gestureRef = useRef<Gesture>({ kind: 'idle' });
  const dragRef = useRef<DragItem | null>(null);
  const viewRef = useRef<Viewport>(IDENTITY);
  // Options close over the project, so a stale copy would write node positions
  // against an old project and silently lose the edit.
  const optsRef = useRef(o);
  optsRef.current = o;

  const setGesture = useCallback((g: Gesture) => {
    gestureRef.current = g;
    setGestureState(g);
  }, []);
  const setDrag = useCallback((d: DragItem | null) => {
    dragRef.current = d;
    setDragState(d);
  }, []);
  const setViewport = useCallback((next: Viewport | ((v: Viewport) => Viewport)) => {
    const value = typeof next === 'function' ? next(viewRef.current) : next;
    viewRef.current = value;
    setViewportState(value);
  }, []);
  const [pointer, setPointer] = useState<{ x: number; y: number } | null>(null);
  const [hoverEdge, setHoverEdge] = useState<number | null>(null);
  const [selectedEdge, setSelectedEdge] = useState<number | null>(null);
  const [pending, setPending] = useState<PendingEdge | null>(null);
  const [locked, setLocked] = useState(false);

  // Everything a listener touches has to come from the ref. `handleMove` is
  // stable by design, so a closure over `o` would freeze the node list at its
  // first value — which is empty, before a project is open.
  const nodeById = useCallback(
    (id: string) => optsRef.current.nodes.find((n) => n.id === id),
    [],
  );

  const rect = () =>
    el.current?.getBoundingClientRect() ?? { left: 0, top: 0, width: 800, height: 600 };
  /** The search box and toolbar float over the top of the canvas, and the
   *  zoom buttons over its left edge; a fit places the graph clear of them. */
  const TOOLBAR_BAND = 48;
  const ZOOM_BAND = 40;

  /** The part of the canvas nothing covers. The dock lies over its bottom,
   *  and on a narrow window the inspector over its right side; fitting the
   *  graph into the whole element would put nodes underneath them. */
  const visibleSize = () => {
    const r = rect();
    let width = r.width ?? 800;
    let height = r.height ?? 600;
    const dock = el.current?.closest('.center')?.querySelector('.dock')?.getBoundingClientRect();
    if (dock && dock.top > r.top && dock.top < r.top + height) height = dock.top - r.top;
    const inspector = el.current?.closest('.body')?.querySelector('.panel.right')?.getBoundingClientRect();
    if (inspector && inspector.left > r.left && inspector.left < r.left + width) width = inspector.left - r.left;
    return { width: Math.max(160, width), height: Math.max(120, height) };
  };
  const pointerOverCanvas = (e: { clientX: number; clientY: number }) =>
    withinCanvas(e.clientX, e.clientY, rect());
  const canvasPoint = (e: { clientX: number; clientY: number }) =>
    toCanvas(e.clientX, e.clientY, rect(), viewport);

  const boxSize = useCallback(
    (id: string) => {
      const live = optsRef.current;
      return sizeOf(live.sizes, id, live.nodes.find((n) => n.id === id)?.kind);
    },
    [],
  );

  /** The node under a screen point, by rectangle rather than by DOM hit-test,
   *  so a ghost floating above the canvas does not shadow it. Uses the measured
   *  size: a terminal is a small pill, and assuming a node's footprint made its
   *  hit-rect cover empty space to the right. */
  const nodeAt = (p: { x: number; y: number }): NodeSchema | undefined =>
    [...optsRef.current.nodes].reverse().find((n) => {
      const s = boxSize(n.id);
      return (
        p.x >= n.position[0] && p.x <= n.position[0] + s.w &&
        p.y >= n.position[1] && p.y <= n.position[1] + s.h
      );
    });

  const kindOf = (n: NodeSchema | undefined): string | undefined => {
    if (!n) return undefined;
    // Team boxes are carried as agents with a synthetic kind on the label side;
    // the plane passes its own nodes so `kind` is authoritative here.
    return n.kind;
  };

  const bind = useCallback((node: HTMLDivElement | null) => {
    el.current = node;
  }, []);


  /** Pointer move drives whichever gesture is active. Attached to the canvas
   *  itself rather than the window, with capture on the element, so releasing
   *  outside still ends the gesture. */
  const handleMove = useCallback(
    (e: PointerEvent) => {
      const live = optsRef.current;
      const v = viewRef.current;
      const p = toCanvas(e.clientX, e.clientY, rect(), v);
      setPointer(p);

      const drag = dragRef.current;
      const gesture = gestureRef.current;
      if (drag) {
        // A pointer outside the canvas has no meaningful canvas coordinate, so
        // it is not a drop target — it is the "keep going" state.
        if (!pointerOverCanvas(e)) {
          setDrag({
            ...drag,
            screen: { x: e.clientX, y: e.clientY },
            drop: { on: 'nothing', why: 'drop on the canvas' },
          });
          setHoverEdge(null);
          return;
        }
        const onNode = nodeAt(p);
        const edge = onNode
          ? undefined
          : edgeUnder(p, live.edges, (id) => live.nodes.find((n) => n.id === id), v.k, boxSize) ?? undefined;
        setDrag({
          ...drag,
          screen: { x: e.clientX, y: e.clientY },
          drop: resolveDrop(drag.key, { node: onNode, kind: kindOf(onNode), edge }, live.scope, live.project),
        });
        setHoverEdge(edge ?? null);
        return;
      }

      switch (gesture.kind) {
        case 'pan':
          setViewport((v) => ({
            ...v,
            x: gesture.ox + (e.clientX - gesture.sx),
            y: gesture.oy + (e.clientY - gesture.sy),
          }));
          break;
        case 'node': {
          const dx = (e.clientX - gesture.sx) / v.k;
          const dy = (e.clientY - gesture.sy) / v.k;
          live.onMove(gesture.id, [snap(gesture.ox + dx), snap(gesture.oy + dy)]);
          break;
        }
        case 'link':
        case 'relink':
          setHoverEdge(null);
          break;
        default:
          break;
      }
    },
    // Stable: everything it needs comes from a ref.
    [setDrag, setViewport],
  );

  const handleUp = useCallback(
    (e: PointerEvent) => {
      const live = optsRef.current;
      const p = toCanvas(e.clientX, e.clientY, rect(), viewRef.current);
      const drag = dragRef.current;
      const gesture = gestureRef.current;

      if (drag) {
        // A refused drop, or a release outside the canvas, creates nothing:
        // silence beats a node placed where nobody can see it.
        if (drag.drop.on !== 'nothing' && pointerOverCanvas(e)) {
          live.onDrop(drag.key, drag.name, drag.drop, p);
        }
        setDrag(null);
        setHoverEdge(null);
        return;
      }

      const over = nodeAt(p);
      if (gesture.kind === 'link' && over && over.id !== gesture.from) {
        // On the team plane the mode is the thing being chosen, so ask before
        // the edge exists rather than defaulting and hoping.
        if (live.scope.plane === 'team') {
          setPending({ from: gesture.from, to: over.id, at: { x: e.clientX, y: e.clientY } });
        } else {
          live.onConnect(gesture.from, over.id);
        }
      } else if (gesture.kind === 'relink' && over) {
        live.onReconnect(gesture.index, gesture.end, over.id);
      }
      setGesture({ kind: 'idle' });
    },
    [setDrag, setGesture],
  );

  // Bound once, as the prototype bound its mousemove at load. Re-binding per
  // gesture is what froze them: the closure registered on pointerdown predates
  // the state change that started the gesture.
  useEffect(() => {
    const move = (e: PointerEvent) => {
      if (gestureRef.current.kind === 'idle' && !dragRef.current) return;
      handleMove(e);
    };
    const up = (e: PointerEvent) => {
      if (gestureRef.current.kind === 'idle' && !dragRef.current) return;
      handleUp(e);
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    return () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
    };
  }, [handleMove, handleUp]);

  return {
    viewport, gesture, drag, pointer, hoverEdge, selectedEdge, pending, locked,
    toggleLock: () => setLocked((l) => !l),
    linkFrom: gesture.kind === 'link' ? gesture.from : null,
    bind,

    onPointerDown: (e) => {
      // Only a background press pans; a press on a node or handle is handled by
      // its own listener, which stops propagation.
      if (e.button !== 0) return;
      const p = canvasPoint(e);
      const hit = edgeUnder(p, optsRef.current.edges, nodeById, viewRef.current.k, boxSize);
      if (hit !== null) {
        // Selecting an edge is a press, not a click, so it survives a re-render.
        setSelectedEdge((cur) => (cur === hit ? null : hit));
        optsRef.current.onSelectNode(null);
        e.preventDefault();
        return;
      }
      setSelectedEdge(null);
      optsRef.current.onSelectNode(null);
      setGesture({
        kind: 'pan', sx: e.clientX, sy: e.clientY,
        ox: viewRef.current.x, oy: viewRef.current.y,
      });
    },

    onNodePointerDown: (e, id) => {
      e.stopPropagation();
      const n = nodeById(id);
      if (!n) return;
      optsRef.current.onSelectNode(id);
      setSelectedEdge(null);
      // Locked means look, do not rearrange — selection still works.
      if (locked) return;
      setGesture({ kind: 'node', id, sx: e.clientX, sy: e.clientY, ox: n.position[0], oy: n.position[1] });
    },

    onHandlePointerDown: (e, id) => {
      e.stopPropagation();
      if (locked) return;
      setGesture({ kind: 'link', from: id });
    },

    onEndpointPointerDown: (e, index, end) => {
      e.stopPropagation();
      setGesture({ kind: 'relink', index, end });
    },

    onWheel: (e) => {
      const factor = e.deltaY < 0 ? 1.1 : 1 / 1.1;
      setViewport((v) => {
        const k = Math.min(2, Math.max(0.3, v.k * factor));
        // Zoom about the pointer, so the thing under the cursor stays put.
        const r = rect();
        const cx = e.clientX - r.left;
        const cy = e.clientY - r.top;
        return { k, x: cx - ((cx - v.x) / v.k) * k, y: cy - ((cy - v.y) / v.k) * k };
      });
    },

    startPaletteDrag: (key, name, e) => {
      e.preventDefault();
      setDrag({
        key, name,
        screen: { x: e.clientX, y: e.clientY },
        drop: { on: 'nothing', why: 'drop on the canvas' },
      });
    },

    selectEdge: setSelectedEdge,
    deleteEdge: (index) => {
      optsRef.current.onDeleteEdge(index);
      setSelectedEdge(null);
    },
    resolvePending: (mode) => {
      if (pending && mode) optsRef.current.onConnect(pending.from, pending.to, mode);
      setPending(null);
    },
    zoom: (delta) =>
      setViewport((v) => ({ ...v, k: Math.min(2, Math.max(0.3, v.k + delta)) })),
    fit: () => {
      const view = visibleSize();
      const height = view.height - TOOLBAR_BAND;
      const width = view.width - ZOOM_BAND;
      const pad = fitPadding(width, height);
      const fitted = fitTo(optsRef.current.nodes, width, height, boxSize, pad);
      setViewport({ k: fitted.k, x: fitted.x + ZOOM_BAND, y: fitted.y + TOOLBAR_BAND });
    },
    reveal: () => {
      const view = visibleSize();
      const height = view.height - TOOLBAR_BAND;
      const width = view.width - ZOOM_BAND;
      const pad = fitPadding(width, height);
      const fitted = fitTo(optsRef.current.nodes, width, height, boxSize, pad);
      if (fitted.k <= 1) {
        setViewport({ k: fitted.k, x: fitted.x + ZOOM_BAND, y: fitted.y + TOOLBAR_BAND });
        return;
      }
      // It fits at full size: keep 100% and the same top-left margin.
      setViewport({
        k: 1,
        x: ZOOM_BAND + pad - (pad - fitted.x) / fitted.k,
        y: TOOLBAR_BAND + pad - (pad - fitted.y) / fitted.k,
      });
    },
    focusNode: (id) => {
      const node = optsRef.current.nodes.find((candidate) => candidate.id === id);
      if (!node) return;
      const view = visibleSize();
      const size = boxSize(id);
      const cx = node.position[0] + size.w / 2;
      const cy = node.position[1] + size.h / 2;
      setViewport((v) => {
        // Too small to read is no use for "show me this one".
        const k = Math.max(v.k, 0.8);
        return {
          k,
          x: ZOOM_BAND + (view.width - ZOOM_BAND) / 2 - cx * k,
          y: TOOLBAR_BAND + (view.height - TOOLBAR_BAND) / 2 - cy * k,
        };
      });
    },
    autoArrange: () => {
      // Imported lazily to keep the pure layout function out of this module's
      // dependency surface.
      const live = optsRef.current;
      import('./canvas').then(({ arrange }) => live.onArrange(arrange(live.nodes, live.edges)));
    },
  };
}
