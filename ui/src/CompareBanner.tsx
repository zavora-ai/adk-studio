import { Icon } from './Icon';
import { compareHeadline, componentLabel, type CompareResult, type ComponentChange } from './compare';

interface Props {
  base: string;
  /** `null` while the comparison is being made. */
  result: CompareResult | null;
  /** Select the node a change is drawn on. */
  onSelect: (nodeId: string) => void;
  onClose: () => void;
}

const MARK: Record<ComponentChange['change'], { sign: string; word: string }> = {
  added: { sign: '+', word: 'Added' },
  changed: { sign: '~', word: 'Changed' },
  removed: { sign: '−', word: 'Removed' },
};

/** "Changes since last commit": the summary, and every change in words.
 *  Changes drawn on the canvas are marked there too and select their node
 *  when clicked; removed ones exist only here. */
export function CompareBanner({ base, result, onSelect, onClose }: Props) {
  const comparison = result?.ok ? result.comparison : null;
  return (
    <section className={`compare-banner${result && !result.ok ? ' warn' : ''}`} aria-label={compareHeadline(base)}>
      <div className="compare-head">
        <Icon name="diff" />
        <div className="compare-copy">
          <strong>{compareHeadline(base)}</strong>
          <span>
            {result === null
              ? `Comparing with ${base}…`
              : result.ok
                ? comparison!.summary
                : result.message}
          </span>
        </div>
        <button type="button" className="chip icon-chip" onClick={onClose}
          aria-label="Close the comparison" title="Close the comparison (Esc)">
          <Icon name="close" />
        </button>
      </div>
      {comparison && comparison.changes.length > 0 && (
        <ul className="compare-list">
          {comparison.changes.map((change) => {
            const mark = MARK[change.change];
            const target = change.change === 'removed' ? undefined : change.node_id;
            const body = (
              <>
                <span className={`compare-sign ${change.change}`} aria-label={mark.word} title={mark.word}>{mark.sign}</span>
                <span className="compare-kind">{componentLabel(change.component)}</span>
                <span className="compare-text">{change.summary}</span>
              </>
            );
            return (
              <li key={`${change.component}:${change.id}`}>
                {target ? (
                  <button type="button" className={`compare-row ${change.change}`} onClick={() => onSelect(target)}
                    title="Show it on the canvas">
                    {body}
                  </button>
                ) : (
                  <div className={`compare-row ${change.change}`}>{body}</div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
