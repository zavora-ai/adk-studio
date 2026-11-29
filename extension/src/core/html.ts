/** Building the webview documents. Pure string work so the CSP can be tested. */

export interface PageAction {
  id: string;
  label: string;
  primary?: boolean;
}

export type Page =
  | { kind: 'loading'; message: string }
  | { kind: 'error'; title: string; message: string; detail?: string; actions: PageAction[] }
  | { kind: 'frame'; src: string; origin: string; title: string };

export function escapeHtml(value: string): string {
  return value
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

/** The policy for a page: nothing loads except our own nonce'd style and script and, for a canvas, the server frame. */
export function contentSecurityPolicy(nonce: string, frameOrigin?: string): string {
  const parts = ["default-src 'none'"];
  if (frameOrigin !== undefined) {
    parts.push(`frame-src ${frameOrigin}`);
  }
  parts.push(`style-src 'nonce-${nonce}'`, `script-src 'nonce-${nonce}'`);
  return parts.join('; ');
}

/** A stable identity for a page, so an unchanged page is not reloaded. */
export function pageKey(page: Page): string {
  return JSON.stringify(page);
}

const STYLE = `
  html, body { height: 100%; margin: 0; padding: 0; }
  body {
    background: var(--vscode-editor-background);
    color: var(--vscode-foreground);
    font-family: var(--vscode-font-family);
    font-size: var(--vscode-font-size);
    overflow: hidden;
  }
  iframe { position: absolute; inset: 0; width: 100%; height: 100%; border: 0; visibility: hidden; }
  body.loaded iframe { visibility: visible; }
  .center {
    position: absolute; inset: 0; display: flex; flex-direction: column;
    align-items: center; justify-content: center; padding: 24px; box-sizing: border-box; overflow: auto;
  }
  body.loaded .center.overlay { display: none; }
  .card { max-width: 620px; width: 100%; }
  h1 { font-size: 1.35em; font-weight: 600; margin: 0 0 10px; }
  p { line-height: 1.5; margin: 0 0 12px; white-space: pre-line; }
  .muted { color: var(--vscode-descriptionForeground); }
  pre {
    font-family: var(--vscode-editor-font-family); font-size: 0.92em;
    background: var(--vscode-textCodeBlock-background); padding: 10px 12px; border-radius: 4px;
    max-height: 220px; overflow: auto; white-space: pre-wrap; word-break: break-word; margin: 0 0 14px;
  }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 4px; }
  button {
    font-family: inherit; font-size: inherit; padding: 5px 12px; border-radius: 2px; cursor: pointer;
    border: 1px solid var(--vscode-button-border, transparent);
    background: var(--vscode-button-secondaryBackground); color: var(--vscode-button-secondaryForeground);
  }
  button:hover { background: var(--vscode-button-secondaryHoverBackground); }
  button.primary { background: var(--vscode-button-background); color: var(--vscode-button-foreground); }
  button.primary:hover { background: var(--vscode-button-hoverBackground); }
  button:focus-visible { outline: 1px solid var(--vscode-focusBorder); outline-offset: 2px; }
  .hidden { display: none; }
  .bar {
    height: 2px; width: 160px; margin-top: 14px; overflow: hidden; border-radius: 1px;
    background: var(--vscode-editorWidget-border, rgba(128, 128, 128, 0.3));
  }
  .bar::after {
    content: ""; display: block; height: 100%; width: 40%;
    background: var(--vscode-progressBar-background); animation: slide 1.2s ease-in-out infinite;
  }
  @keyframes slide { from { transform: translateX(-100%); } to { transform: translateX(250%); } }
  @media (prefers-reduced-motion: reduce) { .bar::after { animation: none; width: 100%; } }
`;

const SCRIPT = `
  (function () {
    const vscode = acquireVsCodeApi();
    document.addEventListener('click', function (event) {
      const target = event.target instanceof Element ? event.target.closest('button[data-action]') : null;
      if (target) {
        vscode.postMessage({ type: 'action', id: target.getAttribute('data-action') });
      }
    });
    const frame = document.getElementById('canvas');
    if (frame) {
      // Keys pressed inside the canvas frame never reach the editor. The canvas
      // describes the ones that are not its own, and replaying them here, in the
      // webview's own document, lets the editor's shortcuts work as usual.
      window.addEventListener('message', function (event) {
        const data = event.data;
        if (event.source !== frame.contentWindow || !data) {
          return;
        }
        // The agent sidebar tells the editor how many things wait for the
        // person, and asks it to open a project's canvas.
        if (data.type === 'adk-studio.room') {
          vscode.postMessage({
            type: 'room',
            waiting: typeof data.waiting === 'number' ? data.waiting : undefined,
            action: typeof data.action === 'string' ? data.action : undefined,
            project: typeof data.project === 'string' ? data.project : undefined,
            task: typeof data.task === 'string' ? data.task.slice(0, 8000) : undefined,
          });
          return;
        }
        if (data.type !== 'adk-studio.keydown' || !data.press) {
          return;
        }
        const press = data.press;
        const init = {
          key: String(press.key), code: String(press.code), keyCode: Number(press.keyCode) || 0,
          which: Number(press.keyCode) || 0, altKey: !!press.altKey, ctrlKey: !!press.ctrlKey,
          metaKey: !!press.metaKey, shiftKey: !!press.shiftKey, repeat: !!press.repeat,
          bubbles: true, cancelable: true,
        };
        window.dispatchEvent(new KeyboardEvent('keydown', init));
        window.dispatchEvent(new KeyboardEvent('keyup', init));
      });
      frame.addEventListener('load', function () { document.body.classList.add('loaded'); });
      setTimeout(function () {
        if (!document.body.classList.contains('loaded')) {
          const slow = document.getElementById('slow');
          if (slow) { slow.classList.remove('hidden'); }
        }
      }, 12000);
    }
  })();
`;

function buttons(actions: PageAction[]): string {
  if (actions.length === 0) {
    return '';
  }
  const items = actions
    .map(
      (action) =>
        `<button type="button" data-action="${escapeHtml(action.id)}"${action.primary === true ? ' class="primary"' : ''}>${escapeHtml(action.label)}</button>`,
    )
    .join('');
  return `<div class="actions">${items}</div>`;
}

function body(page: Page): string {
  switch (page.kind) {
    case 'loading':
      return `<div class="center" role="status"><div>${escapeHtml(page.message)}</div><div class="bar"></div></div>`;
    case 'error': {
      const detail =
        page.detail !== undefined && page.detail.trim() !== '' ? `<pre>${escapeHtml(page.detail)}</pre>` : '';
      return (
        `<div class="center"><div class="card" role="alert"><h1>${escapeHtml(page.title)}</h1>` +
        `<p>${escapeHtml(page.message)}</p>${detail}${buttons(page.actions)}</div></div>`
      );
    }
    case 'frame':
      return (
        `<div class="center overlay" role="status"><div>Loading the canvas...</div><div class="bar"></div>` +
        `<div id="slow" class="card hidden"><p class="muted">The canvas is taking longer than usual. ` +
        `If this window is remote, the forwarded port may not be reachable from here.</p>` +
        buttons([
          { id: 'reload', label: 'Reload Canvas', primary: true },
          { id: 'openBrowser', label: 'Open in Browser' },
          { id: 'showLog', label: 'Show Studio Log' },
        ]) +
        `</div></div>` +
        `<iframe id="canvas" src="${escapeHtml(page.src)}" title="${escapeHtml(page.title)}" ` +
        `allow="clipboard-read; clipboard-write"></iframe>`
      );
  }
}

/** A complete webview document for `page`. */
export function renderPage(page: Page, nonce: string): string {
  const csp = contentSecurityPolicy(nonce, page.kind === 'frame' ? page.origin : undefined);
  return (
    '<!DOCTYPE html><html lang="en"><head><meta charset="UTF-8">' +
    `<meta http-equiv="Content-Security-Policy" content="${escapeHtml(csp)}">` +
    '<meta name="viewport" content="width=device-width, initial-scale=1.0">' +
    `<title>ADK Studio</title><style nonce="${nonce}">${STYLE}</style></head>` +
    `<body>${body(page)}<script nonce="${nonce}">${SCRIPT}</script></body></html>`
  );
}
