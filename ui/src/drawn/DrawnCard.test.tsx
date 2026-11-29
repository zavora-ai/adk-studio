/** The card a drawing agent's form becomes. What it renders and what a press
 *  sends are the things worth testing: markup through react-dom/server, the
 *  press through a real root in jsdom. */

import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { DrawnCard } from './DrawnCard';
import { refundForm, salesCard } from './fixtures';
import type { DrawnEnvelope, FormSendPayload } from './drawnModel';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

describe('what the card shows', () => {
  const html = renderToStaticMarkup(<DrawnCard envelope={refundForm()} onSend={async () => {}} agent="Support" />);

  it('labels every field and marks the required ones', () => {
    expect(html).toContain('Refund request');
    expect(html).toMatch(/<label for="[^"]+">Amount<span class="dw-required" aria-hidden="true"> \*<\/span><\/label>/);
    expect(html).toContain('inputMode="decimal"');
    expect(html).toContain('type="checkbox"');
    expect(html).toContain('Send me a copy');
  });

  it('says who drew it, and names the button after its label', () => {
    expect(html).toContain('drawn form · by Support');
    expect(html).toContain('>Ask for the refund</button>');
    expect(html).toContain('title="Sends to the agent, which runs issue_refund"');
  });

  it('is read only without a way to send', () => {
    const readOnly = renderToStaticMarkup(<DrawnCard envelope={refundForm()} />);
    expect(readOnly.match(/disabled=""/g)?.length).toBeGreaterThanOrEqual(4);
  });

  it('collapses an earlier version under its title', () => {
    const older = renderToStaticMarkup(<DrawnCard envelope={refundForm(1)} superseded onSend={async () => {}} />);
    expect(older).toMatch(/^<details class="drawn superseded"><summary>Earlier version of Refund request<\/summary>/);
  });

  it('says when the agent removed it', () => {
    const removed: DrawnEnvelope = { ...refundForm(2), deleted: true };
    expect(renderToStaticMarkup(<DrawnCard envelope={removed} />)).toContain('Refund request was removed by the agent.');
  });

  it('shows what was sent instead of taking another press', () => {
    const sent = renderToStaticMarkup(<DrawnCard envelope={refundForm()} onSend={async () => {}} sent="Ask for the refund" />);
    expect(sent).toContain('Sent: Ask for the refund. The agent answers next.');
    expect(sent).toMatch(/<button[^>]*disabled=""[^>]*>Ask for the refund<\/button>/);
  });
});

describe('pressing the button', () => {
  let root: Root | null = null;
  let host: HTMLDivElement | null = null;

  afterEach(() => {
    act(() => root?.unmount());
    host?.remove();
    root = null;
    host = null;
  });

  function mount(onSend: (payload: FormSendPayload) => Promise<void>) {
    host = document.createElement('div');
    document.body.append(host);
    root = createRoot(host);
    act(() => root!.render(<DrawnCard envelope={refundForm()} onSend={onSend} />));
    return host;
  }

  function type(input: HTMLInputElement, value: string) {
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!;
    act(() => {
      setter.call(input, value);
      input.dispatchEvent(new Event('input', { bubbles: true }));
    });
  }

  const button = (el: HTMLElement) => [...el.querySelectorAll('button')].find((b) => b.textContent === 'Ask for the refund')!;
  const amount = (el: HTMLElement) => el.querySelector<HTMLInputElement>('input[inputmode="decimal"]')!;

  it('says what is wrong and sends nothing', async () => {
    const onSend = vi.fn(async () => {});
    const el = mount(onSend);
    await act(async () => button(el).click());
    expect(el.querySelector('[role="alert"]')?.textContent).toBe('Amount: Fill this in');
    type(amount(el), 'forty');
    expect(el.querySelector('[role="alert"]')).toBeNull();
    await act(async () => button(el).click());
    expect(el.querySelector('[role="alert"]')?.textContent).toBe('Amount: expects a number');
    expect(onSend).not.toHaveBeenCalled();
  });

  it('sends the values by field name, then locks', async () => {
    const onSend = vi.fn(async (_payload: FormSendPayload) => {});
    const el = mount(onSend);
    type(amount(el), '40');
    act(() => el.querySelector<HTMLInputElement>('input[type="checkbox"]')!.click());
    await act(async () => button(el).click());
    expect(onSend).toHaveBeenCalledWith({
      surface_id: 'form-refund', version: 1, action_id: 'send', values: { amount: '40', email: '', copy: true },
    });
    expect(el.querySelector('[role="status"]')?.textContent).toBe('Sent: Ask for the refund. The agent answers next.');
    expect(button(el).disabled).toBe(true);
    expect(amount(el).disabled).toBe(true);
  });

  it("shows the host's reason when the send does not fit", async () => {
    const el = mount(async () => {
      throw new Error('the agent changed this form since you saw it; send the newest one');
    });
    type(amount(el), '40');
    await act(async () => button(el).click());
    expect(el.querySelector('[role="alert"]')?.textContent).toBe('the agent changed this form since you saw it; send the newest one');
    expect(button(el).disabled).toBe(false);
  });
});

describe('a card in the insight catalog', () => {
  const html = renderToStaticMarkup(<DrawnCard envelope={salesCard()} agent="Analyst" />);

  it('shows metrics with their change in words as well as colour', () => {
    expect(html).toContain('USD 48,250.5');
    expect(html).toContain('+USD 1,200<span class="dw-sr">, better</span>');
    expect(html).toContain('+0.3%<span class="dw-sr">, worse</span>');
    expect(html).toMatch(/class="dw-status">.*OK<\/span>/);
  });

  it('draws the bar chart with a legend, a described plot and a table toggle', () => {
    expect(html).toContain('<figcaption class="dw-insight-title">Orders by region</figcaption>');
    expect(html).toContain('aria-pressed="false">Table</button>');
    expect(html).toMatch(/<ul class="dw-legend"><li>.*Online<\/li><li>.*In store<\/li><\/ul>/);
    expect(html).toContain('bar chart of Online, In store over 3 points');
    expect((html.match(/fill="var\(--series-1\)"/g) ?? []).length).toBeGreaterThanOrEqual(3);
  });

  it('shows progress, a key-value list, a badge and the Vega-Lite line', () => {
    expect(html).toContain('role="progressbar" aria-label="Quarter target" aria-valuemin="0" aria-valuemax="100" aria-valuenow="64"');
    expect(html).toContain('<dt>Orders</dt><dd>1,240</dd>');
    expect(html).toContain('<span class="dw-badge tone-success">On track</span>');
    expect(html).toContain('line chart of Web, App over 2 points');
    expect(html).not.toContain('is not shown here');
  });
});

describe('reading a chart without the plot', () => {
  let root: Root | null = null;
  afterEach(() => { act(() => root?.unmount()); root = null; });

  it('swaps the plot for a table of every value', () => {
    const host = document.createElement('div');
    document.body.append(host);
    root = createRoot(host);
    act(() => root!.render(<DrawnCard envelope={salesCard()} />));
    const toggle = [...host.querySelectorAll('button')].find((button) => button.textContent === 'Table')!;
    act(() => toggle.click());
    const table = host.querySelector('table.dw-table')!;
    expect([...table.querySelectorAll('thead th')].map((th) => th.textContent)).toEqual(['Region', 'Online', 'In store']);
    expect([...table.querySelectorAll('tbody tr')][1]!.textContent).toBe('South90110');
    expect(toggle.getAttribute('aria-pressed')).toBe('true');
  });
});
