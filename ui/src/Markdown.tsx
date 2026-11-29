import { Fragment, useMemo, type ReactNode } from 'react';
import { parseMarkdown, type Inline } from './markdownModel';

function inline(runs: Inline[]): ReactNode[] {
  return runs.map((run, index) => {
    switch (run.kind) {
      case 'text': return <Fragment key={index}>{run.text}</Fragment>;
      case 'code': return <code key={index}>{run.text}</code>;
      case 'strong': return <strong key={index}>{inline(run.children)}</strong>;
      case 'em': return <em key={index}>{inline(run.children)}</em>;
      case 'link': return <a key={index} href={run.href} target="_blank" rel="noreferrer noopener">{inline(run.children)}</a>;
    }
  });
}

/** A model's reply, its markdown shown as formatting. Elements only, never
 *  HTML from the text. */
export function Markdown({ text, className }: { text: string; className?: string }) {
  const blocks = useMemo(() => parseMarkdown(text), [text]);
  return (
    <div className={className ? `md ${className}` : 'md'}>
      {blocks.map((block, index) => {
        switch (block.kind) {
          case 'heading':
            return <p key={index} className={`md-h md-h${block.level}`}>{inline(block.content)}</p>;
          case 'paragraph':
            return (
              <p key={index}>
                {block.lines.map((line, at) => <Fragment key={at}>{at > 0 && <br />}{inline(line)}</Fragment>)}
              </p>
            );
          case 'list': {
            const items = block.items.map((item, at) => <li key={at}>{inline(item)}</li>);
            return block.ordered ? <ol key={index}>{items}</ol> : <ul key={index}>{items}</ul>;
          }
          case 'code':
            return <pre key={index}><code>{block.text}</code></pre>;
          case 'table':
            return (
              <div key={index} className="md-table-wrap">
                <table className="md-table">
                  <thead>
                    <tr>{block.header.map((cell, at) => <th key={at} style={block.align[at] ? { textAlign: block.align[at]! } : undefined}>{inline(cell)}</th>)}</tr>
                  </thead>
                  <tbody>
                    {block.rows.map((row, at) => (
                      <tr key={at}>{row.map((cell, column) => <td key={column} style={block.align[column] ? { textAlign: block.align[column]! } : undefined}>{inline(cell)}</td>)}</tr>
                    ))}
                  </tbody>
                </table>
              </div>
            );
        }
      })}
    </div>
  );
}
