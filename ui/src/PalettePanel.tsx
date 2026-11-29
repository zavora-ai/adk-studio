/** The palette: taxonomy chips, then tiles.
 *
 *  The chips are load-bearing rather than decorative. The prototype measured it:
 *  33 items with inline group headers came to 1,316px in a ~560px column, with
 *  the headers alone costing 260px. Promoting the taxonomy to a persistent chip
 *  row costs about 56px and means a capability is never invisible — only one
 *  click away.
 */

import { availableOn, dropHint, inProjectFiles, search, usableFirst, type PaletteGroup, type PaletteItem } from './palette';
import { colorFor, iconFor } from './icons';
import { Icon } from './Icon';
import type { ProjectServices } from './types';

export type View = 'list' | 'grid';

interface Props {
  groups: PaletteGroup[];
  query: string;
  /** `all`, or a group name. */
  category: string;
  onCategory: (c: string) => void;
  view: View;
  onView: (v: View) => void;
  provider: string;
  services: ProjectServices;
  guideOpen: boolean;
  onToggleGuide: () => void;
  onDragItem: (item: PaletteItem, e: React.PointerEvent) => void;
  /** Replaces the head's title, for a host that can switch this panel to the
   *  Processes list. */
  title?: React.ReactNode;
}

function satisfied(s: ProjectServices, need: PaletteItem['needs']): boolean {
  if (!need) return true;
  if (need === 'artifact') return s.artifact !== 'none';
  if (need === 'rag') return s.rag !== null;
  return s.memory !== 'none';
}

/** Groups the prototype marked with a dot as newly proposed. */
const PROPOSED = new Set(['Compose', 'Artifacts', 'Memory', 'Remote', 'Guardrails', 'Provider tools', 'Groups', 'Registry']);

export function PalettePanel({
  groups, query, category, onCategory, view, onView, provider, services,
  guideOpen, onToggleGuide, onDragItem, title,
}: Props) {
  // Search narrows first; the chip counts then describe what search left.
  const searched = usableFirst(search(groups, query));
  const total = searched.reduce((n, g) => n + g.items.length, 0);
  const showAll = category === 'all';

  return (
    <>
      <div className="phead">
        {title ?? <span>Palette</span>}
        <button className="gtog" onClick={onToggleGuide}>
          {guideOpen ? 'hide guide' : 'show guide'}
        </button>
        <span className="vt">
          <button title="List view" aria-label="List view" aria-pressed={view === 'list'} onClick={() => onView('list')}><Icon name="list" size={12} /></button>
          <button title="Grid view" aria-label="Grid view" aria-pressed={view === 'grid'} onClick={() => onView('grid')}><Icon name="grid" size={12} /></button>
        </span>
      </div>

      {/* Taxonomy first: every category stays on screen whatever the list does. */}
      <div className="pfil">
        <button className="pf" aria-pressed={showAll} onClick={() => onCategory('all')}>
          All<span className="c">{total}</span>
        </button>
        {searched.map((g) => (
          <button
            key={g.group}
            className="pf"
            aria-pressed={category === g.group}
            style={g.items.length === 0 ? { opacity: 0.4 } : undefined}
            onClick={() => onCategory(g.group)}
          >
            {PROPOSED.has(g.group) && <span className="nd" />}
            {g.group}
            <span className="c">{g.items.length}</span>
          </button>
        ))}
      </div>

      <div className="scroll">
        <div className={`pgrid${view === 'list' ? ' list' : ''}`}>
          {searched
            .filter((g) => showAll || g.group === category)
            .map((g) => (
              <>
                {/* Headers only while browsing everything; a filtered view needs no label. */}
                {showAll && <div className="ghead" key={`h-${g.group}`}>{g.group}</div>}
                {g.items.map((it) => {
                  const soon = !inProjectFiles(it);
                  const ok = !soon && availableOn(it, provider);
                  const unmet = !satisfied(services, it.needs);
                  return (
                    <button
                      key={it.key}
                      disabled={!ok}
                      className={
                        `ptile${ok ? '' : ' unavailable'}${soon ? ' soon' : ''}` +
                        (PROPOSED.has(g.group) ? ' isnew' : '') +
                        (unmet ? ' needs' : '')
                      }
                      onPointerDown={(e) => { if (ok) onDragItem(it, e); }}
                      title={
                        ok
                          ? `${it.name} · ${it.tag}\n${dropHint(it)}` +
                            (it.needs ? `\nNeeds the ${it.needs} service configured` : '')
                          : soon
                            ? `${it.name} · ${it.tag}\nNot in project files yet. Tool servers are added from an agent's Tools section.`
                            : `${it.name} · ${it.tag}\nNot available on ${provider}`
                      }
                    >
                      <span className="ic" style={{ background: colorFor(it.key) }}>
                        <Icon name={iconFor(it.key)} size={13} />
                      </span>
                      <span className="nm">{it.name}</span>
                      <span className="tg">{ok ? it.tag : soon ? 'soon' : 'n/a'}</span>
                    </button>
                  );
                })}
              </>
            ))}
          {total === 0 && (
            <div className="empty" style={{ gridColumn: '1 / -1' }}>Nothing matches that.</div>
          )}
        </div>
      </div>
    </>
  );
}
