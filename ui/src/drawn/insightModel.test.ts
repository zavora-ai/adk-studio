import { describe, expect, it } from 'vitest';
import {
  chartModel, compact, formatValue, keyValueItems, metricModel, niceTicks, pieSlices, sparkPath, sparkValues, vegaModel, yDomain,
} from './insightModel';

describe('values as adk-ui writes them', () => {
  it('formats numbers, percents, currency and units', () => {
    expect(formatValue(4200)).toBe('4,200');
    expect(formatValue(1234.567)).toBe('1,234.57');
    expect(formatValue(42, 'percent')).toBe('42%');
    expect(formatValue(4200, 'currency', 'USD')).toBe('USD 4,200');
    expect(formatValue(120, 'number', undefined, 'ms')).toBe('120 ms');
    expect(formatValue(-3.1)).toBe('-3.1');
    expect(formatValue({})).toBe('');
  });

  it('shortens axis ticks', () => {
    expect(compact(950)).toBe('950');
    expect(compact(12_500)).toBe('12.5k');
    expect(compact(3_400_000)).toBe('3.4M');
    expect(compact(20, 'percent')).toBe('20%');
  });
});

describe('a metric', () => {
  it('reads bound values and says whether the change is good', () => {
    const data = { revenue: 48250.5, trend: [1, 2, 3] };
    const metric = metricModel({ id: 'm', component: 'Metric', label: 'Revenue', value: { path: '/revenue' }, format: 'currency', currency: 'USD',
      delta: { value: -200, goodWhen: 'up' }, trend: { '@path': '/trend' } }, data);
    expect(metric.value).toBe('USD 48,250.5');
    expect(metric.delta).toEqual({ text: '\u2212USD 200', direction: 'down', good: false });
    expect(metric.trend).toEqual([1, 2, 3]);
    const churn = metricModel({ id: 'c', component: 'Metric', label: 'Churn', value: 2.4, format: 'percent', delta: { value: -0.3, goodWhen: 'down' } }, {});
    expect(churn.value).toBe('2.4%');
    expect(churn.delta?.good).toBe(true);
  });
});

describe('lists and sparklines', () => {
  it('takes items, or rows with key and value fields', () => {
    expect(keyValueItems({ id: 'k', component: 'KeyValue', items: [{ key: 'Orders', value: 1240 }] }, {})).toEqual([{ key: 'Orders', value: '1,240' }]);
    expect(keyValueItems({ id: 'k', component: 'KeyValue', data: { path: '/rows' }, keyField: 'name', valueField: 'n' }, { rows: [{ name: 'A', n: 2 }] }))
      .toEqual([{ key: 'A', value: '2' }]);
  });

  it('keeps the last window of numbers and draws them inside the box', () => {
    expect(sparkValues({ id: 's', component: 'Sparkline', data: [1, 2, 3, 4], window: 2 }, {})).toEqual([3, 4]);
    expect(sparkValues({ id: 's', component: 'Sparkline', data: [{ v: 1 }, { v: 5 }], key: 'v' }, {})).toEqual([1, 5]);
    expect(sparkPath([0, 10], 100, 20)).toBe('M1.0,19.0 L99.0,1.0');
    expect(sparkPath([5, 5], 100, 20)).toBe('M1.0,10.0 L99.0,10.0');
  });
});

describe('charts', () => {
  const rows = [{ m: 'Jan', a: 3, b: -1 }, { m: 'Feb', a: 5, b: 2 }];
  const chart = (props: Record<string, unknown>) => chartModel({ id: 'c', component: 'Chart', data: { path: '/rows' }, x: { key: 'm' }, series: [{ key: 'a' }, { key: 'b', label: 'Bees' }], ...props }, { rows });

  it('reads kind, series and rows, labelling a series by its key when it has no label', () => {
    const model = chart({ kind: 'line' })!;
    expect(model.series).toEqual([{ key: 'a', label: 'a', slot: 1 }, { key: 'b', label: 'Bees', slot: 2 }]);
    expect(model.rows).toHaveLength(2);
    expect(chart({ kind: 'donut' })).toBeNull();
    expect(chartModel({ id: 'c', component: 'Chart', kind: 'bar', data: [], x: { key: 'm' }, series: [] }, {})).toBeNull();
  });

  it('starts bars at zero and stacks sums', () => {
    expect(yDomain(chart({ kind: 'line' })!)).toEqual([-1, 5]);
    expect(yDomain(chart({ kind: 'bar', stacked: true })!)).toEqual([-1, 7]);
  });

  it('keeps at most eight series and says how many it dropped', () => {
    const many = Array.from({ length: 10 }, (_, index) => ({ key: `s${index}` }));
    const model = chartModel({ id: 'c', component: 'Chart', kind: 'line', data: [], x: { key: 'm' }, series: many }, {})!;
    expect(model.series).toHaveLength(8);
    expect(model.dropped).toBe(2);
  });

  it('picks round ticks that cover the range', () => {
    expect(niceTicks(0, 7, 4)).toEqual([0, 2, 4, 6, 8]);
    expect(niceTicks(-1, 5, 4)).toEqual([-2, 0, 2, 4, 6]);
    expect(niceTicks(0, 0.9, 4)).toEqual([0, 0.25, 0.5, 0.75, 1]);
  });

  it('folds a pie past seven slices into Other, in the neutral colour', () => {
    const slices = Array.from({ length: 9 }, (_, index) => ({ k: `k${index}`, v: 10 - index }));
    const model = chartModel({ id: 'p', component: 'Chart', kind: 'pie', data: slices, x: { key: 'k' }, series: [{ key: 'v' }] }, {})!;
    const pie = pieSlices(model);
    expect(pie).toHaveLength(8);
    expect(pie.at(-1)).toEqual({ label: 'Other', value: 2 + 3, slot: 0 });
  });
});

describe('the catalog\'s Vega-Lite', () => {
  const values = [{ w: 'W1', s: 'Web', n: 10 }, { w: 'W1', s: 'App', n: 4 }, { w: 'W2', s: 'Web', n: 12 }];

  it('pivots a colour field into a series per value', () => {
    const model = vegaModel({ id: 'v', component: 'VegaLite', spec: {
      mark: { type: 'bar' }, encoding: { x: { field: 'w', type: 'ordinal' }, y: { field: 'n' }, color: { field: 's' } }, data: { values },
    } }, {})!;
    expect(model.kind).toBe('bar');
    expect(model.series.map((series) => series.label)).toEqual(['Web', 'App']);
    expect(model.rows).toEqual([{ w: 'W1', Web: 10, App: 4 }, { w: 'W2', Web: 12 }]);
    expect(model.stacked).toBe(true);
  });

  it('draws a pie from theta and colour, and refuses what it cannot draw', () => {
    const pie = vegaModel({ id: 'v', component: 'VegaLite', spec: { mark: 'arc', encoding: { theta: { field: 'n' }, color: { field: 's' } } }, data: values }, {})!;
    expect(pie.kind).toBe('pie');
    expect(vegaModel({ id: 'v', component: 'VegaLite', spec: { mark: 'line', layer: [] } }, {})).toBeNull();
    expect(vegaModel({ id: 'v', component: 'VegaLite', spec: { mark: 'rule', encoding: {} } }, {})).toBeNull();
  });
});
