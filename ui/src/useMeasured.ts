/** Measured element sizes.
 *
 *  Anchoring a wire needs the real size of the box it leaves, and boxes are not
 *  uniform: a terminal is a small pill, an agent with a meta line and an "Open
 *  subgraph" button is much taller than a bare one. The demo measured
 *  `offsetWidth`/`offsetHeight` per element for exactly this reason; assuming a
 *  fixed size made wires attach beside their nodes and hit-rects cover empty
 *  space — which is why Arrange looked disconnected and dropping an edge onto a
 *  terminal missed.
 */

import { useCallback, useEffect, useRef, useState } from 'react';

export interface Size { w: number; h: number }
export type Sizes = Record<string, Size>;

/** Fallbacks used only until the first measurement lands. */
export const FALLBACK: Record<string, Size> = {
  start: { w: 76, h: 30 },
  end: { w: 66, h: 30 },
};
export const FALLBACK_NODE: Size = { w: 186, h: 70 };

export function sizeOf(sizes: Sizes, id: string, kind?: string): Size {
  return sizes[id] ?? (kind ? FALLBACK[kind] : undefined) ?? FALLBACK_NODE;
}

export function useMeasured(): { register: (id: string) => (el: HTMLElement | null) => void; sizes: Sizes } {
  const [sizes, setSizes] = useState<Sizes>({});
  const nodes = useRef(new Map<string, HTMLElement>());
  const observer = useRef<ResizeObserver | null>(null);

  const measure = useCallback(() => {
    setSizes((prev) => {
      let changed = false;
      const next: Sizes = { ...prev };
      for (const [id, el] of nodes.current) {
        const w = el.offsetWidth;
        const h = el.offsetHeight;
        // Zero means it has not laid out yet; keeping the fallback beats
        // collapsing every wire to a point.
        if (w === 0 || h === 0) continue;
        if (prev[id]?.w !== w || prev[id]?.h !== h) {
          next[id] = { w, h };
          changed = true;
        }
      }
      for (const id of Object.keys(prev)) {
        if (!nodes.current.has(id)) {
          delete next[id];
          changed = true;
        }
      }
      // Returning `prev` unchanged is what stops this looping.
      return changed ? next : prev;
    });
  }, []);

  useEffect(() => {
    observer.current = new ResizeObserver(measure);
    for (const el of nodes.current.values()) observer.current.observe(el);
    measure();
    return () => observer.current?.disconnect();
  }, [measure]);

  // One stable callback per id. A fresh closure each render would make React
  // detach and reattach every ref: `ref(null)` drops the id from `sizes` and
  // `ref(el)` puts it back, each a state change, which is an update loop
  // (React #185) rather than a measurement.
  const callbacks = useRef(new Map<string, (el: HTMLElement | null) => void>());

  const register = useCallback(
    (id: string) => {
      const existing = callbacks.current.get(id);
      if (existing) return existing;
      const fn = (el: HTMLElement | null) => {
        if (el) {
          nodes.current.set(id, el);
          observer.current?.observe(el);
        } else {
          const old = nodes.current.get(id);
          if (old) observer.current?.unobserve(old);
          nodes.current.delete(id);
        }
        measure();
      };
      callbacks.current.set(id, fn);
      return fn;
    },
    [measure],
  );

  return { register, sizes };
}
