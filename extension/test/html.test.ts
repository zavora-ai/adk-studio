import { describe, expect, it } from 'vitest';
import { contentSecurityPolicy, escapeHtml, pageKey, renderPage } from '../src/core/html';

describe('contentSecurityPolicy', () => {
  it('allows only the server frame and nonce-bound style and script', () => {
    expect(contentSecurityPolicy('abc', 'http://localhost:54321')).toBe(
      "default-src 'none'; frame-src http://localhost:54321; style-src 'nonce-abc'; script-src 'nonce-abc'",
    );
  });

  it('allows no frame at all on loading and error pages', () => {
    expect(contentSecurityPolicy('abc')).toBe("default-src 'none'; style-src 'nonce-abc'; script-src 'nonce-abc'");
  });
});

describe('renderPage', () => {
  it('frames the canvas with an escaped src', () => {
    const html = renderPage(
      { kind: 'frame', src: 'http://localhost:1/?embed=vscode&project="x"', origin: 'http://localhost:1', title: 'Canvas' },
      'n1',
    );
    expect(html).toContain('src="http://localhost:1/?embed=vscode&amp;project=&quot;x&quot;"');
    expect(html).toContain('frame-src http://localhost:1;');
    expect(html).toContain('<script nonce="n1">');
    expect(html).toContain('<style nonce="n1">');
    expect(html).not.toMatch(/ style="/);
  });

  it('escapes everything on an error page and renders its actions', () => {
    const html = renderPage(
      {
        kind: 'error',
        title: 'Not <found>',
        message: 'a & b',
        detail: '<script>alert(1)</script>',
        actions: [
          { id: 'selectBinary', label: 'Select Studio Binary...', primary: true },
          { id: 'openText', label: 'Open as Text' },
        ],
      },
      'n2',
    );
    expect(html).toContain('Not &lt;found&gt;');
    expect(html).toContain('a &amp; b');
    expect(html).toContain('&lt;script&gt;alert(1)&lt;/script&gt;');
    expect(html).toContain('data-action="selectBinary" class="primary"');
    expect(html).toContain('data-action="openText"');
    expect(html).not.toContain('<iframe');
    expect(html).not.toContain('frame-src');
  });

  it('omits an empty detail block', () => {
    const html = renderPage({ kind: 'error', title: 't', message: 'm', detail: '  ', actions: [] }, 'n');
    expect(html).not.toContain('<pre>');
  });

  it('gives equal pages equal keys so an unchanged page is not reloaded', () => {
    const page = { kind: 'loading', message: 'Starting...' } as const;
    expect(pageKey(page)).toBe(pageKey({ ...page }));
    expect(pageKey(page)).not.toBe(pageKey({ kind: 'loading', message: 'Other' }));
  });

  it('replays keys the canvas hands back, and only from the canvas frame', () => {
    const html = renderPage(
      { kind: 'frame', src: 'http://127.0.0.1:1/', origin: 'http://127.0.0.1:1', title: 'Canvas' },
      'n',
    );
    expect(html).toContain("data.type !== 'adk-studio.keydown'");
    expect(html).toContain('event.source !== frame.contentWindow');
    expect(html).toContain("new KeyboardEvent('keydown', init)");
  });

  it('relays only the room messages from the framed page', () => {
    const html = renderPage({ kind: 'frame', src: 'http://127.0.0.1:1/?view=room', origin: 'http://127.0.0.1:1', title: 'Agents' }, 'n');
    expect(html).toContain("data.type === 'adk-studio.room'");
    expect(html).toContain("type: 'room'");
    expect(html).toContain('event.source !== frame.contentWindow');
  });

  it('escapes quotes', () => {
    expect(escapeHtml(`"'<>&`)).toBe('&quot;&#39;&lt;&gt;&amp;');
  });
});
