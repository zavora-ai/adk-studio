/** The menu bar.
 *
 *  The prototype's argument for adding one: undo and redo already exist in the
 *  Studio codebase with nothing exposing them, and the build and publish paths
 *  lived only in the toolbar. Both get a home here.
 *
 *  `MENUS` keeps the prototype's commands and accelerators, grouped by the
 *  work they affect. An item with no handler renders disabled rather than doing
 *  nothing when clicked — advertising a command that silently fails is worse
 *  than greying it out.
 */

import { useEffect, useState } from 'react';

import { Icon, type IconName } from './Icon';

type Item = [icon: IconName, label: string, keys: string] | ['—'];

export const MENUS: { label: string; items: Item[] }[] = [
  { label: 'File', items: [
    ['new_file', 'New project', '⌘N'], ['folder', 'Open project…', '⌘O'], ['—'],
    ['save', 'Save', '⌘S'], ['copy', 'Save a copy', ''], ['diff', 'Compare with last commit', ''],
    ['subgraph', 'Save as reusable node', ''], ['template', 'Save as template', ''], ['—'],
    ['settings', 'Project services…', ''], ['—'],
    ['import', 'Import .agent.md', ''], ['export', 'Export code', '⇧⌘E'],
  ] },
  { label: 'Edit', items: [
    ['undo', 'Undo', '⌘Z'], ['redo', 'Redo', '⇧⌘Z'], ['—'],
    ['template', 'Add agents from the library…', ''], ['—'],
    ['copy', 'Duplicate node', '⌘D'], ['trash', 'Delete selection', '⌫'], ['—'],
    ['select_all', 'Select all', '⌘A'],
  ] },
  { label: 'View', items: [
    ['fit', 'Fit to view', '⌘0'], ['plus', 'Zoom in', '⌘+'], ['minus', 'Zoom out', '⌘-'], ['—'],
    ['arrange', 'Arrange', '⇧⌘A'], ['minimap', 'Toggle minimap', ''], ['panelLeft', 'Toggle palette', ''], ['panel', 'Toggle inspector', '⌘\\'], ['—'],
    ['theme_auto', 'Toggle theme', ''],
  ] },
  { label: 'Build', items: [
    ['build', 'Build', '⌘B'], ['run', 'Run', '⌘R'], ['stop', 'Stop', ''], ['—'],
    ['eye', 'View generated code', ''], ['test', 'Run tests', '⌘T'], ['—'],
    ['preview', 'Enterprise Preview', ''], ['settings', 'Advanced pipeline', ''], ['—'],
    ['deploy', 'Publish…', '⇧⌘P'], ['history', 'Deployment history', ''],
  ] },
  { label: 'Help', items: [
    ['book', 'Documentation', ''], ['tutorial', 'Start tutorial', ''], ['keyboard', 'Keyboard shortcuts', ''],
  ] },
];

export function Menus({ actions }: { actions: Record<string, () => void> }) {
  const [open, setOpen] = useState<string | null>(null);

  // A click anywhere closes the open menu, as the prototype did with a
  // document-level listener.
  useEffect(() => {
    if (!open) return;
    const close = () => setOpen(null);
    document.addEventListener('click', close);
    return () => document.removeEventListener('click', close);
  }, [open]);

  return (
    <nav className="menus" aria-label="Main menu">
      {MENUS.map((menu, i) => (
        <span key={menu.label} style={{ position: 'relative', display: 'inline-flex' }}>
          <button
            className="mbtn"
            aria-expanded={open === menu.label}
            onClick={(e) => { e.stopPropagation(); setOpen(open === menu.label ? null : menu.label); }}
          >
            {menu.label}
          </button>
          {open === menu.label && (
            <div className="mpop" style={{ left: 0 }} onClick={(e) => e.stopPropagation()}>
              {menu.items.map((item, j) => {
                if (item[0] === '—') return <div className="mdiv" key={j} />;
                const [icon, label, keys] = item as [IconName, string, string];
                const run = actions[label];
                return (
                  <button
                    key={j}
                    className="mitem"
                    disabled={!run}
                    title={run ? undefined : 'Not wired yet'}
                    onClick={() => { setOpen(null); run?.(); }}
                  >
                    <Icon name={icon} />
                    <span>{label}</span>
                    {keys && <span className="kb">{keys}</span>}
                  </button>
                );
              })}
            </div>
          )}
          {i < 0 && null}
        </span>
      ))}
    </nav>
  );
}
