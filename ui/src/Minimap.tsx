/** The minimap.
 *
 *  A dot per box in its own colour, plus a rectangle for the viewport. On a
 *  graph wider than the canvas it is the only way to know what is off-screen.
 *
 *  Colours go through `style.fill`, not the `fill` attribute: `var()` is not
 *  valid in an SVG presentation attribute, so setting it there silently paints
 *  black. That was a real bug in the prototype before it was fixed.
 */

import { bounds } from './canvas';
import { colorFor } from './icons';
import type { Box } from './Plane';
import { sizeOf, type Sizes } from './useMeasured';
import type { Viewport } from './canvas';
import type { NodeSchema } from './types';

const W = 168;
const H = 110;

interface Props {
  boxes: Box[];
  terminals: Box[];
  sizes: Sizes;
  viewport: Viewport;
  canvasSize: { width: number; height: number };
}

export function Minimap({ boxes, terminals, sizes, viewport, canvasSize }: Props) {
  const all = [...boxes, ...terminals];
  if (all.length === 0) return null;

  const size = (id: string) => sizeOf(sizes, id, all.find((b) => b.id === id)?.kind);
  const asNode = (b: Box) => ({ id: b.id, position: b.position } as unknown as NodeSchema);
  const b = bounds(all.map(asNode), size);

  const sc = Math.min((W - 8) / (b.w || 1), (H - 8) / (b.h || 1));
  const ox = 4 - b.x * sc;
  const oy = 4 - b.y * sc;

  const vw = canvasSize.width / viewport.k;
  const vh = canvasSize.height / viewport.k;
  const vx = -viewport.x / viewport.k;
  const vy = -viewport.y / viewport.k;

  return (
    <div className="mmap" aria-hidden="true">
      <svg viewBox={`0 0 ${W} ${H}`}>
        {all.map((box) => {
          const s = size(box.id);
          const terminal = box.kind === 'start' || box.kind === 'end';
          return (
            <rect
              key={box.id}
              x={box.position[0] * sc + ox}
              y={box.position[1] * sc + oy}
              width={Math.max(3, s.w * sc)}
              height={Math.max(2, s.h * sc)}
              rx={1.5}
              opacity={0.8}
              style={{ fill: terminal ? 'var(--text-muted)' : colorFor(box.kind) }}
            />
          );
        })}
        <rect
          x={vx * sc + ox}
          y={vy * sc + oy}
          width={vw * sc}
          height={vh * sc}
          fill="none"
          strokeWidth={1.5}
          style={{ stroke: 'var(--accent-primary)' }}
        />
      </svg>
    </div>
  );
}
