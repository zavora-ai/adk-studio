/** The project as a readable document.
 *
 *  Rendered by the server so there is one serialisation and its frontmatter is
 *  covered by tests that parse it with a real YAML parser. The UI's job is only
 *  to present it, with the frontmatter visually separated from the body.
 */

interface Props {
  text: string | null;
  scope: string;
  /** The project file this view was rendered from, when projects are files. */
  file?: string | null;
}

export function Document({ text, scope, file }: Props) {
  if (text === null) return <div className="empty">Loading the document…</div>;

  const fenced = text.startsWith('---\n');
  const end = fenced ? text.indexOf('\n---', 4) : -1;
  const front = end > 0 ? text.slice(4, end) : '';
  const body = end > 0 ? text.slice(end + 4) : text;

  return (
    <div>
      <div className="phead doc-file" style={{ border: 0, paddingLeft: 0 }}>
        {file ?? `${scope}.agent.md`}
      </div>
      {file && (
        <p className="hint doc-file-hint">
          This file is the project. The canvas, the command line and coding agents all edit it.
        </p>
      )}
      {front && (
        <pre className="frontmatter">
          {front}
        </pre>
      )}
      <div className="doc-body">
        {body.split('\n').map((line, i) => {
          if (line.startsWith('## ')) {
            const [name, kind] = line.slice(3).split(' · ');
            return (
              <div key={i} className="doc-head">
                <b>{name}</b>
                {kind && <span className="doc-kind">{kind}</span>}
              </div>
            );
          }
          if (line.startsWith('> ')) {
            return <blockquote key={i} className="doc-quote">{line.slice(2)}</blockquote>;
          }
          if (line.includes(':') && !line.startsWith(' ') && line.trim() !== '') {
            const at = line.indexOf(':');
            return (
              <div key={i} className="doc-kv">
                <span className="k">{line.slice(0, at)}</span>
                <span className="v">{line.slice(at + 1).trim()}</span>
              </div>
            );
          }
          if (line.trim() === '') return <div key={i} style={{ height: 6 }} />;
          return <div key={i} className="doc-line">{line}</div>;
        })}
      </div>
    </div>
  );
}
