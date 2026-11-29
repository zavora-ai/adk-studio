import type { DrawnEnvelope } from './drawnModel';

/** What `render_form` returns for a small refund form (shape from adk-surface's draw.rs). */
export function refundForm(version = 1): DrawnEnvelope {
  return {
    surfaceId: 'form-refund',
    version,
    kind: 'form',
    catalogId: 'https://adk-rust.com/a2ui/catalogs/forms/1.0/catalog.json',
    title: 'Refund request',
    messages: [
      { version: 'v0.9.1', createSurface: { surfaceId: 'form-refund', catalogId: 'forms' } },
      {
        version: 'v0.9.1',
        updateComponents: {
          surfaceId: 'form-refund',
          components: [
            { id: 'root', component: 'Card', child: 'body' },
            { id: 'title', component: 'Text', text: 'Refund request', variant: 'h3' },
            {
              id: 'field-amount', component: 'TextField', label: 'Amount', value: { path: '/amount' }, variant: 'number',
              checks: [{ condition: { call: 'required', args: { value: { path: '/amount' } } }, message: 'Fill this in' }],
            },
            {
              id: 'field-email', component: 'TextField', label: 'Email', value: { path: '/email' }, variant: 'shortText',
              checks: [{ condition: { call: 'email', args: { value: { path: '/email' } } }, message: 'Enter an email address' }],
            },
            { id: 'field-copy', component: 'CheckBox', label: 'Send me a copy', value: { path: '/copy' } },
            { id: 'action-send-label', component: 'Text', text: 'Ask for the refund' },
            { id: 'action-send', component: 'Button', child: 'action-send-label', variant: 'primary', action: { event: { name: 'send' } } },
            { id: 'actions', component: 'Row', children: ['action-send'] },
            { id: 'body', component: 'Column', children: ['title', 'field-amount', 'field-email', 'field-copy', 'actions'] },
          ],
        },
      },
      { version: 'v0.9.1', updateDataModel: { surfaceId: 'form-refund', value: { amount: '', email: '', copy: false } } },
    ],
    actions: [{ id: 'send', label: 'Ask for the refund', tool: 'issue_refund', args: { amount: { path: '/amount' } } }],
  };
}

/** A card in adk-ui's insight catalog: metrics, a two-series bar chart, a
 *  sparkline, progress, a key-value list, a badge and a Vega-Lite line. */
export function salesCard(): DrawnEnvelope {
  return {
    surfaceId: 'card-sales',
    version: 1,
    kind: 'card',
    catalogId: 'https://zavora.ai/a2ui/catalogs/adk-ui-insight/1.0/catalog.json',
    title: 'Sales this quarter',
    messages: [
      { version: 'v0.9.1', createSurface: { surfaceId: 'card-sales', catalogId: 'https://zavora.ai/a2ui/catalogs/adk-ui-insight/1.0/catalog.json' } },
      {
        version: 'v0.9.1',
        updateComponents: {
          surfaceId: 'card-sales',
          components: [
            { id: 'root', component: 'Card', child: 'body' },
            { id: 'body', component: 'Column', children: ['metrics', 'chart', 'spark', 'progress', 'kv', 'badge', 'vega'] },
            { id: 'metrics', component: 'Row', children: ['revenue', 'churn'] },
            {
              id: 'revenue', component: 'Metric', label: 'Revenue', value: { path: '/revenue' }, format: 'currency', currency: 'USD',
              delta: { value: 1200, goodWhen: 'up' }, trend: { '@path': '/trend' }, status: 'ok', caption: 'vs last quarter',
            },
            { id: 'churn', component: 'Metric', label: 'Churn', value: 2.4, format: 'percent', delta: { value: 0.3, goodWhen: 'down' } },
            {
              id: 'chart', component: 'Chart', kind: 'bar', title: 'Orders by region', data: { path: '/rows' },
              x: { key: 'region', type: 'category', label: 'Region' },
              series: [{ key: 'online', label: 'Online' }, { key: 'store', label: 'In store' }], yLabel: 'Orders',
            },
            { id: 'spark', component: 'Sparkline', label: 'Signups', data: { path: '/trend' }, tone: 'success' },
            { id: 'progress', component: 'Progress', label: 'Quarter target', value: 64 },
            { id: 'kv', component: 'KeyValue', title: 'Top account', items: [{ key: 'Name', value: 'Acme' }, { key: 'Orders', value: 1240 }] },
            { id: 'badge', component: 'Badge', text: 'On track', tone: 'success' },
            {
              id: 'vega', component: 'VegaLite', title: 'Weekly visits',
              spec: {
                mark: 'line',
                encoding: { x: { field: 'week', type: 'ordinal' }, y: { field: 'visits', type: 'quantitative' }, color: { field: 'site', type: 'nominal' } },
                data: { values: [
                  { week: 'W1', site: 'Web', visits: 10 }, { week: 'W1', site: 'App', visits: 4 },
                  { week: 'W2', site: 'Web', visits: 12 }, { week: 'W2', site: 'App', visits: 7 },
                ] },
              },
            },
          ],
        },
      },
      {
        version: 'v0.9.1',
        updateDataModel: {
          surfaceId: 'card-sales',
          value: {
            revenue: 48250.5,
            trend: [3, 5, 4, 8, 9, 12],
            rows: [
              { region: 'North', online: 120, store: 80 },
              { region: 'South', online: 90, store: 110 },
              { region: 'East', online: 60, store: 40 },
            ],
          },
        },
      },
    ],
    actions: [],
  };
}
