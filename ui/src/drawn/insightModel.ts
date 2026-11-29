/** adk-ui's insight catalog (charts, sparklines, metrics, key-value lists,
 *  progress and badges) read into what Studio draws. Pure: every rule about
 *  data, scales and formatting is here and tested without a DOM; the
 *  components only lay it out. */

import { getPath, type A2uiComponent, type Values } from './drawnModel';

export type ValueFormat = 'number' | 'percent' | 'currency';
export type Tone = 'neutral' | 'info' | 'success' | 'warning' | 'danger';
export type ChartKind = 'bar' | 'line' | 'area' | 'pie' | 'scatter';
export type XType = 'category' | 'number' | 'time';

/** At most this many series: a ninth is never a generated colour. */
export const MAX_SERIES = 8;
/** A pie keeps this many slices and folds the rest into "Other". */
export const MAX_SLICES = 7;
const MAX_ROWS = 500;

/** A binding is `{ path }` in A2UI; the catalog's prompt writes `{ "@path" }`. */
function pathOf(value: unknown): string | null {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
  const record = value as { path?: unknown; '@path'?: unknown };
  if (typeof record.path === 'string') return record.path;
  if (typeof record['@path'] === 'string') return record['@path'];
  return null;
}

/** A DynamicValue: a literal, or what a binding points at. */
export function valueOf(value: unknown, data: Values): unknown {
  const path = pathOf(value);
  return path === null ? value : getPath(data, path);
}

export function stringOf(value: unknown, data: Values): string {
  const resolved = valueOf(value, data);
  if (typeof resolved === 'string') return resolved;
  if (typeof resolved === 'number' || typeof resolved === 'boolean') return String(resolved);
  return '';
}

/** A number from a literal or a binding; a numeric string counts. */
export function numberOf(value: unknown, data: Values): number | null {
  const resolved = valueOf(value, data);
  if (typeof resolved === 'number' && Number.isFinite(resolved)) return resolved;
  if (typeof resolved === 'string' && resolved.trim() !== '' && Number.isFinite(Number(resolved))) return Number(resolved);
  return null;
}

/** Rows from a literal array or a binding, at most 500. */
export function rowsOf(value: unknown, data: Values): unknown[] {
  const resolved = valueOf(value, data);
  return Array.isArray(resolved) ? resolved.slice(0, MAX_ROWS) : [];
}

const isFormat = (value: unknown): value is ValueFormat => value === 'number' || value === 'percent' || value === 'currency';
const TONES: Tone[] = ['neutral', 'info', 'success', 'warning', 'danger'];
export const toneOf = (value: unknown): Tone => (TONES.includes(value as Tone) ? value as Tone : 'neutral');

/** `value` with thousands separators and at most two decimals. */
export function formatNumber(value: number): string {
  if (!Number.isFinite(value)) return String(value);
  const rounded = Math.round(value * 100) / 100;
  const [whole = '0', fraction = ''] = Math.abs(rounded).toFixed(2).split('.');
  const grouped = whole.replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  const trimmed = fraction.replace(/0+$/, '');
  return `${rounded < 0 ? '-' : ''}${grouped}${trimmed ? `.${trimmed}` : ''}`;
}

/** As adk-ui writes it: `4,200`, `42%` (the value is already in percent), `USD 4,200`, then a unit. */
export function formatValue(value: unknown, format?: ValueFormat, currency?: string, unit?: string): string {
  let core = '';
  if (typeof value === 'number') {
    if (format === 'percent') core = `${formatNumber(value)}%`;
    else if (format === 'currency' && currency) core = `${currency} ${formatNumber(value)}`;
    else core = formatNumber(value);
  } else if (typeof value === 'string' || typeof value === 'boolean') {
    core = String(value);
  }
  const suffix = unit?.trim();
  return suffix && core ? `${core} ${suffix}` : core;
}

/** An axis tick: `950`, `12.5k`, `3.4M`, with `%` for percents. */
export function compact(value: number, format?: ValueFormat): string {
  const abs = Math.abs(value);
  const trim = (n: number) => String(Number(n.toFixed(1)));
  const core = abs >= 1e9 ? `${trim(value / 1e9)}B`
    : abs >= 1e6 ? `${trim(value / 1e6)}M`
      : abs >= 1e4 ? `${trim(value / 1e3)}k`
        : String(Number(value.toFixed(2)));
  return format === 'percent' ? `${core}%` : core;
}

// ---- metric ---------------------------------------------------------------

export interface MetricModel {
  label: string;
  value: string;
  caption: string;
  status: 'ok' | 'warning' | 'critical' | 'info' | 'neutral';
  delta: { text: string; direction: 'up' | 'down' | 'flat'; good: boolean | null } | null;
  trend: number[];
}

export function metricModel(component: A2uiComponent, data: Values): MetricModel {
  const format = isFormat(component.format) ? component.format : undefined;
  const currency = typeof component.currency === 'string' ? component.currency : undefined;
  const raw = valueOf(component.value, data);
  const unit = stringOf(component.unit, data);
  let delta: MetricModel['delta'] = null;
  const deltaSpec = component.delta as { value?: unknown; goodWhen?: unknown } | undefined;
  const change = deltaSpec ? numberOf(deltaSpec.value, data) : null;
  if (change !== null) {
    const direction = change > 0 ? 'up' : change < 0 ? 'down' : 'flat';
    const goodWhen = deltaSpec?.goodWhen === 'down' ? 'down' : 'up';
    delta = {
      // The sign first, both ways: +USD 1,200, −USD 200.
      text: `${change > 0 ? '+' : change < 0 ? '\u2212' : ''}${formatValue(Math.abs(change), format, currency)}`,
      direction,
      good: direction === 'flat' ? null : direction === goodWhen,
    };
  }
  const status = ['ok', 'warning', 'critical', 'info'].includes(component.status as string)
    ? component.status as MetricModel['status'] : 'neutral';
  return {
    label: stringOf(component.label, data),
    value: formatValue(typeof raw === 'string' && format && Number.isFinite(Number(raw)) ? Number(raw) : raw, format, currency, unit),
    caption: stringOf(component.caption, data),
    status,
    delta,
    trend: rowsOf(component.trend, data).filter((item): item is number => typeof item === 'number' && Number.isFinite(item)),
  };
}

// ---- key-value, sparkline -------------------------------------------------

export function keyValueItems(component: A2uiComponent, data: Values): { key: string; value: string }[] {
  if (Array.isArray(component.items)) {
    return (component.items as { key?: unknown; value?: unknown }[]).slice(0, 50).map((item) => ({
      key: stringOf(item.key, data),
      value: formatValue(valueOf(item.value, data)),
    }));
  }
  const keyField = typeof component.keyField === 'string' ? component.keyField : 'key';
  const valueField = typeof component.valueField === 'string' ? component.valueField : 'value';
  return rowsOf(component.data, data).slice(0, 50).flatMap((row) => {
    if (!row || typeof row !== 'object') return [];
    const record = row as Values;
    return [{ key: formatValue(record[keyField]), value: formatValue(record[valueField]) }];
  });
}

/** A sparkline's numbers: plain numbers, or each row's `key`; the last `window`. */
export function sparkValues(component: A2uiComponent, data: Values): number[] {
  const key = typeof component.key === 'string' ? component.key : 'value';
  const values = rowsOf(component.data, data).flatMap((item) => {
    const value = typeof item === 'number' ? item : item && typeof item === 'object' ? (item as Values)[key] : undefined;
    return typeof value === 'number' && Number.isFinite(value) ? [value] : [];
  });
  const window = typeof component.window === 'number' && component.window > 0 ? Math.floor(component.window) : values.length;
  return values.slice(-window);
}

/** Points for a sparkline `width` × `height`, with a pixel of room for the stroke. */
export function sparkPath(values: number[], width: number, height: number): string {
  if (values.length === 0) return '';
  const min = Math.min(...values);
  const max = Math.max(...values);
  const span = max - min || 1;
  const step = values.length > 1 ? (width - 2) / (values.length - 1) : 0;
  return values.map((value, index) => {
    const x = 1 + index * step;
    const y = max === min ? height / 2 : 1 + (height - 2) * (1 - (value - min) / span);
    return `${index === 0 ? 'M' : 'L'}${x.toFixed(1)},${y.toFixed(1)}`;
  }).join(' ');
}

// ---- charts ---------------------------------------------------------------

export interface ChartSeries {
  key: string;
  label: string;
  /** 1-based colour slot, fixed by the series' place in the drawing. */
  slot: number;
}

export interface ChartModel {
  kind: ChartKind;
  title: string;
  xKey: string;
  xType: XType;
  xLabel: string;
  yLabel: string;
  series: ChartSeries[];
  rows: Values[];
  stacked: boolean;
  format?: ValueFormat;
  currency?: string;
  timeUnit?: string;
  /** Series dropped past the eighth, said under the chart. */
  dropped: number;
}

const KINDS: ChartKind[] = ['bar', 'line', 'area', 'pie', 'scatter'];

/** A Chart component's model, or null when it cannot be drawn. */
export function chartModel(component: A2uiComponent, data: Values): ChartModel | null {
  const kind = KINDS.includes(component.kind as ChartKind) ? component.kind as ChartKind : null;
  const x = component.x as { key?: unknown; type?: unknown; label?: unknown } | undefined;
  const rawSeries = Array.isArray(component.series) ? component.series as { key?: unknown; label?: unknown }[] : [];
  if (!kind || !x || typeof x.key !== 'string' || rawSeries.length === 0) return null;
  const rows = rowsOf(component.data, data).filter((row): row is Values => !!row && typeof row === 'object' && !Array.isArray(row));
  const window = typeof component.window === 'number' && component.window > 0 ? Math.floor(component.window) : rows.length;
  const usable = rawSeries.filter((series): series is { key: string; label?: unknown } => typeof series.key === 'string');
  const series = usable.slice(0, kind === 'pie' ? 1 : MAX_SERIES).map((series, index) => ({
    key: series.key,
    label: stringOf(series.label, data) || series.key,
    slot: index + 1,
  }));
  const xType: XType = x.type === 'number' || x.type === 'time' ? x.type : 'category';
  return {
    kind,
    title: stringOf(component.title, data),
    xKey: x.key,
    xType,
    xLabel: stringOf(x.label, data),
    yLabel: stringOf(component.yLabel, data),
    series,
    rows: rows.slice(-window),
    stacked: component.stacked === true && (kind === 'bar' || kind === 'area') && series.length > 1,
    ...(isFormat(component.valueFormat) ? { format: component.valueFormat } : {}),
    ...(typeof component.currency === 'string' ? { currency: component.currency } : {}),
    ...(typeof component.timeUnit === 'string' ? { timeUnit: component.timeUnit } : {}),
    dropped: Math.max(0, usable.length - series.length),
  };
}

const VEGA_MARKS: Record<string, ChartKind> = { bar: 'bar', line: 'line', area: 'area', point: 'scatter', circle: 'scatter', arc: 'pie' };

/** The catalog's VegaLite: one mark with x, y and color (a series per value),
 *  or theta for a pie. Read into the same model as a Chart; anything past
 *  that (transforms, layers, facets) is not drawn. */
export function vegaModel(component: A2uiComponent, data: Values): ChartModel | null {
  const spec = component.spec as Values | undefined;
  if (!spec || typeof spec !== 'object') return null;
  const rawMark = spec.mark;
  const markName = typeof rawMark === 'string' ? rawMark : rawMark && typeof rawMark === 'object' ? (rawMark as { type?: unknown }).type : undefined;
  const kind = typeof markName === 'string' ? VEGA_MARKS[markName] : undefined;
  if (!kind || spec.layer || spec.facet || spec.transform || spec.repeat || spec.concat) return null;
  const encoding = (spec.encoding ?? {}) as Record<string, { field?: unknown; type?: unknown; title?: unknown } | undefined>;
  const specData = spec.data as { values?: unknown } | undefined;
  const rows = (component.data !== undefined ? rowsOf(component.data, data) : Array.isArray(specData?.values) ? specData.values.slice(0, MAX_ROWS) : [])
    .filter((row): row is Values => !!row && typeof row === 'object' && !Array.isArray(row));
  const field = (channel: string) => (typeof encoding[channel]?.field === 'string' ? encoding[channel]!.field as string : null);
  const title = (channel: string) => (typeof encoding[channel]?.title === 'string' ? encoding[channel]!.title as string : '');
  const specTitle = typeof spec.title === 'string' ? spec.title : '';
  const chartTitle = stringOf(component.title, data) || specTitle;

  if (kind === 'pie') {
    const theta = field('theta');
    const color = field('color');
    if (!theta || !color) return null;
    return {
      kind, title: chartTitle, xKey: color, xType: 'category', xLabel: title('color'), yLabel: title('theta'),
      series: [{ key: theta, label: title('theta') || theta, slot: 1 }], rows, stacked: false, dropped: 0,
    };
  }
  const xField = field('x');
  const yField = field('y');
  if (!xField || !yField) return null;
  const xKind = encoding.x?.type;
  const xType: XType = xKind === 'temporal' ? 'time' : xKind === 'quantitative' ? 'number' : 'category';
  const colorField = field('color');
  if (!colorField) {
    return {
      kind, title: chartTitle, xKey: xField, xType, xLabel: title('x'), yLabel: title('y') || yField,
      series: [{ key: yField, label: title('y') || yField, slot: 1 }], rows, stacked: false, dropped: 0,
    };
  }
  // Long form to wide: one row per x, a column per colour value.
  const names: string[] = [];
  const byX = new Map<string, Values>();
  for (const row of rows) {
    const name = String(row[colorField] ?? '');
    if (!names.includes(name)) names.push(name);
    const at = String(row[xField] ?? '');
    const wide = byX.get(at) ?? { [xField]: row[xField] };
    wide[name] = row[yField];
    byX.set(at, wide);
  }
  const kept = names.slice(0, MAX_SERIES);
  return {
    kind, title: chartTitle, xKey: xField, xType, xLabel: title('x'), yLabel: title('y') || yField,
    series: kept.map((name, index) => ({ key: name, label: name, slot: index + 1 })),
    rows: [...byX.values()],
    // Vega-Lite stacks coloured bars and areas unless the y channel says `stack: null`.
    stacked: (kind === 'bar' || kind === 'area') && kept.length > 1
      && ![null, false].includes((encoding.y as { stack?: unknown } | undefined)?.stack as null),
    dropped: names.length - kept.length,
  };
}

/** A cell's number, or null. */
export function cell(row: Values, key: string): number | null {
  const value = row[key];
  if (typeof value === 'number' && Number.isFinite(value)) return value;
  if (typeof value === 'string' && value.trim() !== '' && Number.isFinite(Number(value))) return Number(value);
  return null;
}

/** An x value as a label: dates by the chart's time unit. */
export function xLabelOf(value: unknown, xType: XType, timeUnit?: string): string {
  if (xType === 'time') {
    const time = timeOf(value);
    if (time !== null) {
      const date = new Date(time);
      const options: Intl.DateTimeFormatOptions =
        timeUnit === 'year' ? { year: 'numeric' }
          : timeUnit === 'month' ? { month: 'short', year: '2-digit' }
            : timeUnit === 'hour' || timeUnit === 'minute' ? { hour: '2-digit', minute: '2-digit' }
              : timeUnit === 'second' ? { hour: '2-digit', minute: '2-digit', second: '2-digit' }
                : { month: 'short', day: 'numeric' };
      return new Intl.DateTimeFormat(undefined, { ...options, timeZone: 'UTC' }).format(date);
    }
  }
  if (typeof value === 'number') return formatNumber(value);
  return value === null || value === undefined ? '' : String(value);
}

export function timeOf(value: unknown): number | null {
  if (typeof value === 'number' && Number.isFinite(value)) return value;
  if (typeof value === 'string') {
    const parsed = Date.parse(value);
    return Number.isNaN(parsed) ? null : parsed;
  }
  return null;
}

/** The value range the y axis must show: from zero for bars and areas,
 *  stacked sums when stacked. */
export function yDomain(model: ChartModel): [number, number] {
  let min = Infinity;
  let max = -Infinity;
  for (const row of model.rows) {
    if (model.stacked) {
      let positive = 0;
      let negative = 0;
      for (const series of model.series) {
        const value = cell(row, series.key) ?? 0;
        if (value >= 0) positive += value; else negative += value;
      }
      min = Math.min(min, negative);
      max = Math.max(max, positive);
    } else {
      for (const series of model.series) {
        const value = cell(row, series.key);
        if (value === null) continue;
        min = Math.min(min, value);
        max = Math.max(max, value);
      }
    }
  }
  if (!Number.isFinite(min)) return [0, 1];
  if (model.kind === 'bar' || model.kind === 'area') {
    min = Math.min(0, min);
    max = Math.max(0, max);
  }
  if (min === max) {
    return min === 0 ? [0, 1] : [Math.min(0, min), Math.max(0, max)];
  }
  return [min, max];
}

/** About `count` round ticks covering [min, max]; the domain widens to the outer ticks. */
export function niceTicks(min: number, max: number, count = 4): number[] {
  if (!(max > min)) return [min];
  const raw = (max - min) / count;
  const power = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].map((factor) => factor * power).find((candidate) => candidate >= raw) ?? raw;
  const start = Math.floor(min / step) * step;
  const end = Math.ceil(max / step) * step;
  const ticks: number[] = [];
  for (let value = start; value <= end + step / 2; value += step) ticks.push(Number(value.toFixed(10)));
  return ticks;
}

/** A pie's slices: the largest first, past the seventh folded into "Other",
 *  which takes the neutral colour (slot 0). */
export function pieSlices(model: ChartModel): { label: string; value: number; slot: number }[] {
  const key = model.series[0]?.key;
  if (!key) return [];
  const slices = model.rows
    .map((row) => ({ label: xLabelOf(row[model.xKey], model.xType, model.timeUnit), value: cell(row, key) ?? 0 }))
    .filter((slice) => slice.value > 0)
    .sort((a, b) => b.value - a.value);
  const kept = slices.slice(0, MAX_SLICES).map((slice, index) => ({ ...slice, slot: index + 1 }));
  const rest = slices.slice(MAX_SLICES).reduce((sum, slice) => sum + slice.value, 0);
  return rest > 0 ? [...kept, { label: 'Other', value: rest, slot: 0 }] : kept;
}
