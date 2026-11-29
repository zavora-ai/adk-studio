import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { useDocumentLocale } from './useDocumentLocale';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

function Probe() {
  return <span>{useDocumentLocale()}</span>;
}

afterEach(() => {
  document.documentElement.lang = '';
  document.body.innerHTML = '';
});

describe('useDocumentLocale', () => {
  it('follows the locale the console sets on this document', () => {
    document.documentElement.lang = 'de';
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(<Probe />));
    expect(host.textContent).toBe('de');

    act(() => {
      document.documentElement.lang = 'ja';
      document.dispatchEvent(new CustomEvent('adk-locale-change'));
    });
    expect(host.textContent).toBe('ja');

    act(() => root.unmount());
  });

  it('falls back to English when no locale is set', () => {
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => root.render(<Probe />));
    expect(host.textContent).toBe('en');
    act(() => root.unmount());
  });
});
