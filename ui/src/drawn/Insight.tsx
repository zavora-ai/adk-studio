/** adk-ui's insight components, drawn in Studio's own look: native SVG sized
 *  to the space it has, theme tokens only, a table view for every chart. The
 *  rules (data, scales, formats) live in insightModel.ts. */

import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react';
import type { A2uiComponent, Values } from './drawnModel';
import {
  cell, chartModel, compact, formatValue, keyValueItems, metricModel, niceTicks, pieSlices, sparkPath, sparkValues,
  stringOf, numberOf, timeOf, toneOf, vegaModel, xLabelOf, yDomain,
  type ChartModel, type MetricModel, type Tone,
} from './insightModel';

const series = (slot: number) => `var(--series-${slot})`;
const TONE_COLOUR: Record<Tone, string> = {
  neutral: 'var(--series-1)',
  info: 'var(--series-1)',
  success: 'var(--status-good)',
  warning: 'var(--status-warning)',
  danger: 'var(--status-critical)',
};

/** The width an element has, followed as it changes. `fallback` until measured
 *  (and on the server). */
function useWidth<T extends HTMLElement>(fallback: number) {
  const ref = useRef<T>(null);
  const [width, setWidth] = useState(fallback);
  useEffect(() => {
    const element = ref.current;
    if (!element || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver((entries) => {
      const measured = entries[0]?.contentRect.width;
      if (measured && measured > 0) setWidth(Math.round(measured));
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  return [ref, width] as const;
}

// ---- small pieces ---------------------------------------------------------

function StatusMark({ status }: { status: MetricModel['status'] }) {
  if (status === 'neutral') return null;
  const words = { ok: 'OK', warning: 'Warning', critical: 'Critical', info: 'Info' } as const;
  const colour = { ok: 'var(--status-good)', warning: 'var(--status-warning)', critical: 'var(--status-critical)', info: 'var(--series-1)' }[status];
  return (
    <span className="dw-status">
      <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
        {status === 'ok' && <path d="M2 5.2 4.2 7.4 8 3" fill="none" stroke={colour} strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />}
        {status === 'warning' && <path d="M5 1 9.2 8.6H.8z" fill={colour} />}
        {status === 'critical' && <rect x="1" y="1" width="8" height="8" rx="2" fill={colour} />}
        {status === 'info' && <circle cx="5" cy="5" r="4" fill={colour} />}
      </svg>
      {words[status]}
    </span>
  );
}

function Spark({ values, colour, width = 120, height = 28, label }: { values: number[]; colour: string; width?: number; height?: number; label: string }) {
  if (values.length < 2) return null;
  const path = sparkPath(values, width, height);
  const last = path.split(' ').at(-1)?.slice(1).split(',').map(Number) ?? [width, height / 2];
  return (
    <svg className="dw-spark" width={width} height={height} viewBox={`0 0 ${width} ${height}`} role="img" aria-label={label}>
      <path d={path} fill="none" stroke={colour} strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" />
      <circle cx={last[0]} cy={last[1]} r="2.5" fill={colour} />
    </svg>
  );
}

export function Metric({ component, values }: { component: A2uiComponent; values: Values }) {
  const metric = metricModel(component, values);
  const deltaWord = metric.delta?.good === true ? 'better' : metric.delta?.good === false ? 'worse' : 'unchanged';
  return (
    <div className="dw-metric">
      <div className="dw-metric-label">
        <span>{metric.label}</span>
        <StatusMark status={metric.status} />
      </div>
      <div className="dw-metric-value">{metric.value || '–'}</div>
      {(metric.delta || metric.trend.length > 1) && (
        <div className="dw-metric-foot">
          {metric.delta && (
            <span className="dw-delta" data-good={metric.delta.good === null ? undefined : String(metric.delta.good)}>
              <svg width="9" height="9" viewBox="0 0 10 10" aria-hidden="true">
                {metric.delta.direction === 'up' && <path d="M5 1.5 9 8H1z" />}
                {metric.delta.direction === 'down' && <path d="M5 8.5 1 2h8z" />}
                {metric.delta.direction === 'flat' && <rect x="1" y="4" width="8" height="2" rx="1" />}
              </svg>
              {metric.delta.text}
              <span className="dw-sr">, {deltaWord}</span>
            </span>
          )}
          {metric.trend.length > 1 && (
            <Spark values={metric.trend} colour={series(1)} width={84} height={22} label={`${metric.label} trend, ${metric.trend.length} points`} />
          )}
        </div>
      )}
      {metric.caption && <div className="dw-metric-caption">{metric.caption}</div>}
    </div>
  );
}

export function Badge({ component, values }: { component: A2uiComponent; values: Values }) {
  const tone = toneOf(component.tone);
  return <span className={`dw-badge tone-${tone}`}>{stringOf(component.text, values)}</span>;
}

export function KeyValue({ component, values }: { component: A2uiComponent; values: Values }) {
  const items = keyValueItems(component, values);
  const title = stringOf(component.title, values);
  return (
    <div className="dw-kv">
      {title && <p className="dw-insight-title">{title}</p>}
      <dl>
        {items.map((item, index) => (
          <div key={`${item.key}-${index}`}>
            <dt>{item.key}</dt>
            <dd>{item.value || '–'}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

export function Progress({ component, values }: { component: A2uiComponent; values: Values }) {
  const label = stringOf(component.label, values);
  const indeterminate = component.indeterminate === true;
  const raw = numberOf(component.value, values);
  const value = raw === null ? 0 : Math.max(0, Math.min(100, raw));
  const tone = toneOf(component.tone);
  return (
    <div className="dw-progress">
      <div className="dw-progress-head">
        <span>{label}</span>
        {!indeterminate && raw !== null && <span className="dw-progress-value">{formatValue(Math.round(value * 10) / 10, 'percent')}</span>}
      </div>
      <div className={indeterminate ? 'dw-progress-track busy' : 'dw-progress-track'} role="progressbar" aria-label={label || 'Progress'}
        aria-valuemin={0} aria-valuemax={100} {...(indeterminate ? {} : { 'aria-valuenow': value })}>
        <div className="dw-progress-fill" style={{ width: indeterminate ? undefined : `${value}%`, background: tone === 'neutral' ? 'var(--accent-primary)' : TONE_COLOUR[tone] }} />
      </div>
    </div>
  );
}

export function Sparkline({ component, values }: { component: A2uiComponent; values: Values }) {
  const numbers = sparkValues(component, values);
  const label = stringOf(component.label, values);
  const last = numbers.at(-1);
  return (
    <div className="dw-sparkline">
      {label && <span className="dw-sparkline-label">{label}</span>}
      <Spark values={numbers} colour={TONE_COLOUR[toneOf(component.tone)]} label={`${label || 'Trend'}, ${numbers.length} points`} />
      {last !== undefined && <span className="dw-sparkline-last">{formatValue(last)}</span>}
    </div>
  );
}

// ---- charts ---------------------------------------------------------------

export function Chart({ component, values, vega = false }: { component: A2uiComponent; values: Values; vega?: boolean }) {
  const model = useMemo(() => (vega ? vegaModel(component, values) : chartModel(component, values)), [component, values, vega]);
  const [table, setTable] = useState(false);
  const [ref, width] = useWidth<HTMLElement>(480);
  if (!model) {
    return (
      <p className="dw-text dw-caption">
        {vega ? '(This Vega-Lite chart uses more than Studio draws: one mark with x, y and color, or theta for a pie.)' : '(This chart is missing its x, its series or its kind.)'}
      </p>
    );
  }
  const empty = model.rows.length === 0;
  return (
    <figure className="dw-chart" ref={ref}>
      <div className="dw-chart-head">
        {model.title ? <figcaption className="dw-insight-title">{model.title}</figcaption> : <span />}
        {!empty && (
          <button type="button" className="dw-chart-toggle" aria-pressed={table} onClick={() => setTable((current) => !current)}>
            {table ? 'Chart' : 'Table'}
          </button>
        )}
      </div>
      {empty ? <p className="dw-text dw-caption">No data to draw yet.</p>
        : table ? <ChartTable model={model} />
          : model.kind === 'pie' ? <Pie model={model} width={width} />
            : <Cartesian model={model} width={width} />}
      {model.dropped > 0 && <p className="dw-text dw-caption">{model.dropped} more series not drawn: a chart shows at most 8.</p>}
    </figure>
  );
}

function Legend({ items }: { items: { label: string; slot: number; value?: string }[] }) {
  return (
    <ul className="dw-legend">
      {items.map((item) => (
        <li key={`${item.slot}-${item.label}`}>
          <span className="dw-swatch" style={{ background: series(item.slot) }} aria-hidden="true" />
          {item.label}
          {item.value && <span className="dw-legend-value">{item.value}</span>}
        </li>
      ))}
    </ul>
  );
}

function ChartTable({ model }: { model: ChartModel }) {
  return (
    <div className="dw-table-wrap">
      <table className="dw-table">
        <thead>
          <tr>
            <th scope="col">{model.xLabel || model.xKey}</th>
            {model.series.map((item) => <th scope="col" key={item.key}>{item.label}</th>)}
          </tr>
        </thead>
        <tbody>
          {model.rows.map((row, index) => (
            <tr key={index}>
              <th scope="row">{xLabelOf(row[model.xKey], model.xType, model.timeUnit)}</th>
              {model.series.map((item) => {
                const value = cell(row, item.key);
                return <td key={item.key}>{value === null ? '–' : formatValue(value, model.format, model.currency)}</td>;
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** A bar from `y0` (its baseline side) to `y1`; with `round`, the end away
 *  from the baseline is rounded (4px). */
function barPath(x: number, y0: number, y1: number, width: number, round = true): string {
  const top = Math.min(y0, y1);
  const bottom = Math.max(y0, y1);
  const r = round ? Math.max(0, Math.min(4, width / 2, bottom - top)) : 0;
  if (y1 <= y0) {
    return `M${x},${bottom}V${top + r}Q${x},${top} ${x + r},${top}H${x + width - r}Q${x + width},${top} ${x + width},${top + r}V${bottom}Z`;
  }
  return `M${x},${top}V${bottom - r}Q${x},${bottom} ${x + r},${bottom}H${x + width - r}Q${x + width},${bottom} ${x + width},${bottom - r}V${top}Z`;
}

const HEIGHT = 190;

function Cartesian({ model, width }: { model: ChartModel; width: number }) {
  const [hover, setHover] = useState<number | null>(null);
  const titleId = useId();
  const [low, high] = yDomain(model);
  const ticks = niceTicks(low, high, 4);
  const yMin = ticks[0] ?? low;
  const yMax = ticks.at(-1) ?? high;
  const tickLabels = ticks.map((tick) => compact(tick, model.format));
  const left = Math.max(...tickLabels.map((label) => label.length)) * 6.4 + 10;
  const top = 8;
  const bottom = 22;
  const right = 10;
  const plotWidth = Math.max(40, width - left - right);
  const plotHeight = HEIGHT - top - bottom;
  const y = (value: number) => top + plotHeight * (1 - (value - yMin) / (yMax - yMin || 1));
  const n = model.rows.length;
  const banded = model.kind === 'bar';
  const linearX = !banded && model.xType !== 'category';
  const xValues = model.rows.map((row) => (model.xType === 'time' ? timeOf(row[model.xKey]) : cell(row, model.xKey)));
  const numericX = linearX && xValues.every((value) => value !== null);
  const xMin = numericX ? Math.min(...(xValues as number[])) : 0;
  const xMax = numericX ? Math.max(...(xValues as number[])) : 0;
  const band = plotWidth / Math.max(1, n);
  const xAt = (index: number): number => {
    if (banded) return left + band * index + band / 2;
    if (numericX) return left + (xMax === xMin ? plotWidth / 2 : ((xValues[index] as number) - xMin) / (xMax - xMin) * plotWidth);
    return left + (n > 1 ? (plotWidth * index) / (n - 1) : plotWidth / 2);
  };
  const baseline = y(Math.max(yMin, Math.min(0, yMax)));

  // Which x labels fit: about one per 7px of label text plus a gap.
  const labels = model.rows.map((row) => xLabelOf(row[model.xKey], model.xType, model.timeUnit));
  const longest = Math.max(1, ...labels.map((label) => label.length));
  const fit = Math.max(1, Math.floor(plotWidth / (longest * 6.2 + 10)));
  const every = Math.max(1, Math.ceil(n / fit));

  const marks: ReactNode[] = [];
  if (banded) {
    const group = band * 0.72;
    const count = model.stacked ? 1 : model.series.length;
    const gap = count > 1 ? 2 : 0;
    const barWidth = Math.max(1, (group - gap * (count - 1)) / count);
    model.rows.forEach((row, index) => {
      const start = left + band * index + (band - group) / 2;
      let positive = 0;
      let negative = 0;
      const filled = model.series.map((item) => ({ item, value: cell(row, item.key) }));
      const lastUp = filled.map((entry) => (entry.value ?? 0) > 0).lastIndexOf(true);
      const lastDown = filled.map((entry) => (entry.value ?? 0) < 0).lastIndexOf(true);
      filled.forEach(({ item, value }, at) => {
        if (value === null || value === 0) return;
        if (model.stacked) {
          const from = value > 0 ? positive : negative;
          const to = from + value;
          if (value > 0) positive = to; else negative = to;
          // Segments above the first wear a surface ring: a 2px gap between them.
          marks.push(
            <path key={`${index}-${item.key}`} d={barPath(start, y(from), y(to), barWidth, at === lastUp || at === lastDown)}
              fill={series(item.slot)} stroke="var(--surface-card)" strokeWidth={from === 0 ? 0 : 4} paintOrder="stroke" />,
          );
        } else {
          marks.push(<path key={`${index}-${item.key}`} d={barPath(start + at * (barWidth + gap), baseline, y(value), barWidth)} fill={series(item.slot)} />);
        }
      });
    });
  } else {
    let below = model.rows.map(() => 0);
    model.series.forEach((item) => {
      const points: [number, number][] = [];
      const bases: number[] = [];
      model.rows.forEach((row, index) => {
        const value = cell(row, item.key);
        if (value === null) return;
        const base = model.stacked ? below[index] ?? 0 : 0;
        points.push([xAt(index), y(base + value)]);
        bases.push(y(base));
      });
      if (model.stacked) below = model.rows.map((row, index) => (below[index] ?? 0) + (cell(row, item.key) ?? 0));
      if (points.length === 0) return;
      const line = points.map(([px, py], index) => `${index === 0 ? 'M' : 'L'}${px.toFixed(1)},${py.toFixed(1)}`).join(' ');
      if (model.kind === 'scatter') {
        points.forEach(([px, py], index) => marks.push(
          <circle key={`${item.key}-${index}`} cx={px} cy={py} r="4" fill={series(item.slot)} stroke="var(--surface-card)" strokeWidth="2" paintOrder="stroke" />,
        ));
        return;
      }
      if (model.kind === 'area') {
        const floor = points.map(([px], index) => `L${px.toFixed(1)},${(model.stacked ? bases[index] ?? baseline : baseline).toFixed(1)}`).reverse().join(' ');
        marks.push(<path key={`${item.key}-fill`} d={`${line} ${floor} Z`} fill={series(item.slot)} opacity="0.18" />);
      }
      marks.push(<path key={`${item.key}-line`} d={line} fill="none" stroke={series(item.slot)} strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" />);
    });
  }

  const pick = (event: PointerEvent<SVGRectElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    const at = event.clientX - box.left + left;
    let best = 0;
    let distance = Infinity;
    for (let index = 0; index < n; index += 1) {
      const d = Math.abs(xAt(index) - at);
      if (d < distance) { distance = d; best = index; }
    }
    setHover(best);
  };
  const keys = (event: KeyboardEvent<SVGSVGElement>) => {
    if (event.key === 'ArrowRight' || event.key === 'ArrowLeft') {
      event.preventDefault();
      setHover((current) => {
        const from = current ?? (event.key === 'ArrowRight' ? -1 : n);
        return Math.max(0, Math.min(n - 1, from + (event.key === 'ArrowRight' ? 1 : -1)));
      });
    } else if (event.key === 'Escape') {
      setHover(null);
    }
  };
  const hovered = hover === null ? null : model.rows[hover];
  const tipX = hover === null ? 0 : xAt(hover);

  return (
    <div className="dw-plot">
      {model.series.length > 1 && <Legend items={model.series} />}
      {model.yLabel && <div className="dw-axis-title">{model.yLabel}</div>}
      <svg width={width} height={HEIGHT} viewBox={`0 0 ${width} ${HEIGHT}`} role="img" tabIndex={0} aria-labelledby={titleId}
        onKeyDown={keys} onBlur={() => setHover(null)}>
        <title id={titleId}>
          {`${model.title || 'Chart'}: ${model.kind} chart of ${model.series.map((item) => item.label).join(', ')} over ${n} ${n === 1 ? 'point' : 'points'}. Arrow keys read the values; the Table button shows them all.`}
        </title>
        {ticks.map((tick, index) => (
          <g key={tick}>
            <line x1={left} x2={left + plotWidth} y1={y(tick)} y2={y(tick)} className={tick === 0 ? 'dw-zero' : 'dw-grid'} />
            <text x={left - 6} y={y(tick)} dy="0.32em" textAnchor="end" className="dw-tick">{tickLabels[index]}</text>
          </g>
        ))}
        {hover !== null && banded && <rect x={left + band * hover} y={top} width={band} height={plotHeight} className="dw-hover-band" />}
        {marks}
        {hover !== null && !banded && <line x1={tipX} x2={tipX} y1={top} y2={top + plotHeight} className="dw-crosshair" />}
        {hover !== null && !banded && model.kind !== 'scatter' && hovered && model.series.map((item) => {
          const value = cell(hovered, item.key);
          if (value === null) return null;
          let stackedValue = value;
          if (model.stacked) {
            stackedValue = 0;
            for (const other of model.series) {
              stackedValue += cell(hovered, other.key) ?? 0;
              if (other.key === item.key) break;
            }
          }
          return <circle key={item.key} cx={tipX} cy={y(stackedValue)} r="4" fill={series(item.slot)} stroke="var(--surface-card)" strokeWidth="2" paintOrder="stroke" />;
        })}
        {labels.map((label, index) => (index % every === 0 ? (
          <text key={index} x={xAt(index)} y={top + plotHeight + 15} textAnchor={banded || n === 1 ? 'middle' : index === 0 ? 'start' : index === n - 1 ? 'end' : 'middle'} className="dw-tick">
            {label}
          </text>
        ) : null))}
        <rect x={left} y={top} width={plotWidth} height={plotHeight} fill="transparent"
          onPointerMove={pick} onPointerLeave={() => setHover(null)} />
      </svg>
      {hovered && hover !== null && (
        <div className="dw-tooltip" role="status" style={{ left: Math.min(Math.max(tipX, 70), width - 70) }}>
          <div className="dw-tooltip-x">{labels[hover]}</div>
          {model.series.map((item) => {
            const value = cell(hovered, item.key);
            return (
              <div key={item.key} className="dw-tooltip-row">
                <span className="dw-swatch" style={{ background: series(item.slot) }} aria-hidden="true" />
                <span>{item.label}</span>
                <b>{value === null ? '–' : formatValue(value, model.format, model.currency)}</b>
              </div>
            );
          })}
        </div>
      )}
      {model.xLabel && <div className="dw-axis-title x">{model.xLabel}</div>}
    </div>
  );
}

function Pie({ model, width }: { model: ChartModel; width: number }) {
  const slices = pieSlices(model);
  const total = slices.reduce((sum, slice) => sum + slice.value, 0);
  const size = Math.min(170, Math.max(110, width * 0.42));
  const radius = size / 2 - 2;
  const inner = radius * 0.58;
  const centre = size / 2;
  let angle = -Math.PI / 2;
  const arcs = slices.map((slice) => {
    const sweep = total > 0 ? (slice.value / total) * Math.PI * 2 : 0;
    const start = angle;
    angle += sweep;
    const end = angle;
    const large = sweep > Math.PI ? 1 : 0;
    const point = (r: number, a: number) => `${(centre + r * Math.cos(a)).toFixed(2)},${(centre + r * Math.sin(a)).toFixed(2)}`;
    const d = slices.length === 1
      ? `M${point(radius, 0)}A${radius},${radius} 0 1 1 ${point(radius, Math.PI)}A${radius},${radius} 0 1 1 ${point(radius, 0)}M${point(inner, 0)}A${inner},${inner} 0 1 0 ${point(inner, Math.PI)}A${inner},${inner} 0 1 0 ${point(inner, 0)}Z`
      : `M${point(radius, start)}A${radius},${radius} 0 ${large} 1 ${point(radius, end)}L${point(inner, end)}A${inner},${inner} 0 ${large} 0 ${point(inner, start)}Z`;
    return { ...slice, d };
  });
  const share = (value: number) => (total > 0 ? `${Math.round((value / total) * 1000) / 10}%` : '');
  return (
    <div className="dw-pie">
      <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} role="img"
        aria-label={`${model.title || 'Pie chart'}: ${arcs.map((arc) => `${arc.label} ${share(arc.value)}`).join(', ')}`}>
        {arcs.map((arc) => (
          <path key={`${arc.slot}-${arc.label}`} d={arc.d} fill={series(arc.slot)} fillRule="evenodd" stroke="var(--surface-card)" strokeWidth="2" strokeLinejoin="round">
            <title>{`${arc.label}: ${formatValue(arc.value, model.format, model.currency)} (${share(arc.value)})`}</title>
          </path>
        ))}
        <text x={centre} y={centre} dy="0.32em" textAnchor="middle" className="dw-pie-total">{compact(total, model.format)}</text>
      </svg>
      <Legend items={arcs.map((arc) => ({ label: arc.label, slot: arc.slot, value: `${formatValue(arc.value, model.format, model.currency)} · ${share(arc.value)}` }))} />
    </div>
  );
}
