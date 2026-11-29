/** The bottom dock: Console, Tests, Timeline.
 *
 *  These three were tabs in the right panel, which put six tabs in 320px and
 *  clipped the last of them to "Tes". They belong under the canvas — they are
 *  about a *run*, not about the selected node — and that is where the prototype
 *  keeps them.
 */

import type { ReactNode } from 'react';

export type DockTab = 'builder' | 'console' | 'tests' | 'timeline';

interface Props {
  tab: DockTab;
  onTab: (t: DockTab) => void;
  /** Passing count on Tests, so a failing suite is visible without opening it. */
  testCount?: string | undefined;
  /** Offer the Builder tab. Only a host that has a builder does. */
  builder?: boolean;
  /** The builder is working: its tab says so wherever you are. */
  builderWorking?: boolean;
  children: ReactNode;
}

const TABS: { id: DockTab; label: string }[] = [
  { id: 'builder', label: 'Builder' },
  { id: 'console', label: 'Console' },
  { id: 'tests', label: 'Tests' },
  { id: 'timeline', label: 'Timeline' },
];

export function Dock({ tab, onTab, testCount, builder = false, builderWorking = false, children }: Props) {
  return (
    <div className="dock tall">
      <div className="dtabs" role="tablist" aria-label="Run">
        {TABS.filter((t) => builder || t.id !== 'builder').map((t) => (
          <button
            key={t.id}
            className="dtab"
            role="tab"
            aria-selected={tab === t.id}
            onClick={() => onTab(t.id)}
          >
            {t.label}
            {t.id === 'tests' && testCount && <span className="count">{testCount}</span>}
            {t.id === 'builder' && builderWorking && <span className="working-dot" aria-label="working" />}
          </button>
        ))}
      </div>
      <div className="dbody">{children}</div>
    </div>
  );
}
