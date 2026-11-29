import { useState } from 'react';
import { Icon } from './Icon';
import { Markdown } from './Markdown';

interface Props {
  task: string;
  files: string[];
  /** Put the task in the editor's own chat. Absent outside an editor. */
  onSend?: (() => void) | undefined;
}

/** Work the Builder cannot do in the project file, written up for the
 *  person's coding agent. The person sends it on; nothing is sent for them. */
export function HandoffCard({ task, files, onSend }: Props) {
  const [copied, setCopied] = useState(false);
  const [sent, setSent] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(task);
      setCopied(true);
    } catch {
      setCopied(false);
    }
  };
  return (
    <div className="handoff" role="group" aria-label="Task for your coding agent">
      <div className="handoff-head"><Icon name="code" size={13} />This part is code<span>for your coding agent</span></div>
      <Markdown text={task} className="handoff-task" />
      {files.length > 0 && <div className="handoff-files">{files.map((file) => <code key={file}>{file}</code>)}</div>}
      <div className="handoff-actions">
        {onSend && (
          <button type="button" className="btn primary" disabled={sent} onClick={() => { onSend(); setSent(true); }}>
            {sent ? 'In the editor\'s chat' : 'Send to the editor\'s chat'}
          </button>
        )}
        <button type="button" className="btn" onClick={() => void copy()}>{copied ? 'Copied' : 'Copy task'}</button>
      </div>
      <p className="handoff-hint">When the code lands, Studio sees the change; ask the Builder to test it.</p>
    </div>
  );
}
