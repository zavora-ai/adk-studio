import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { Library } from './Library';
import { book, desk } from './libraryFixtures';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const listing = {
  categories: [{ key: 'support', name: 'Customer support', count: 1 }, { key: 'writing', name: 'Writing and publishing', count: 1 }],
  templates: [desk, book],
};

describe('the agent library', () => {
  let root: Root | null = null;
  afterEach(() => { act(() => root?.unmount()); root = null; });

  const mount = (onUse = vi.fn()) => {
    const host = document.createElement('div');
    document.body.append(host);
    root = createRoot(host);
    act(() => root!.render(<Library listing={listing} actionLabel="Add to this project" onUse={onUse} />));
    return host;
  };

  it('filters by category and opens a template with its agents, flow and starters', () => {
    const onUse = vi.fn();
    const host = mount(onUse);
    expect(host.querySelectorAll('.library-card')).toHaveLength(2);
    const writing = [...host.querySelectorAll<HTMLButtonElement>('.library-cats .chip')].find((chip) => chip.textContent?.startsWith('Writing'))!;
    act(() => writing.click());
    const cards = host.querySelectorAll<HTMLButtonElement>('.library-card');
    expect(cards).toHaveLength(1);
    act(() => cards[0]!.click());
    const detail = host.querySelector('.library-detail')!;
    expect(detail.textContent).toContain('Line editor');
    expect(detail.textContent).toContain('take turns, up to 3 rounds');
    expect(detail.textContent).toContain('A cosy mystery.');
    const add = [...detail.querySelectorAll('button')].find((button) => button.textContent === 'Add to this project')!;
    act(() => add.click());
    expect(onUse).toHaveBeenCalledWith(book);
  });

  it('says when nothing matches', () => {
    const host = mount();
    const search = host.querySelector<HTMLInputElement>('.library-search')!;
    act(() => {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!;
      setter.call(search, 'submarine');
      search.dispatchEvent(new Event('input', { bubbles: true }));
    });
    expect(host.textContent).toContain('No template matches');
  });
});
