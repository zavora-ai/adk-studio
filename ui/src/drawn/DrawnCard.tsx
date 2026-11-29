import { useId, useMemo, useState, type ReactNode } from 'react';
import '../drawn.css';
import {
  actionOf, childrenOf, firstProblem, getPath, modelOf, sendPayload, setPath, textOf,
  type A2uiComponent, type DrawnEnvelope, type DrawnModel, type FormSendPayload, type Values,
} from './drawnModel';
import { Badge, Chart, KeyValue, Metric, Progress, Sparkline } from './Insight';

export interface DrawnCardProps {
  envelope: DrawnEnvelope;
  /** Send the form. The promise rejects with the host's reason when the send
   *  does not fit. Left out, the drawing is read only. */
  onSend?: (payload: FormSendPayload) => Promise<void>;
  /** A newer version of the same surface is in the conversation. */
  superseded?: boolean;
  /** Set once sent: what was sent, shown instead of the buttons. */
  sent?: string | null;
  /** The agent that drew it, for the caption. */
  agent?: string;
}

/** A form or card an agent drew, in Studio's own look (A2UI v0.9.1: `forms`
 *  1.0, and adk-ui's insight catalog of charts and metrics). */
export function DrawnCard({ envelope, onSend, superseded = false, sent = null, agent }: DrawnCardProps) {
  const model = useMemo(() => modelOf(envelope), [envelope]);
  const [values, setValues] = useState<Values>(model.data);
  const [problem, setProblem] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const [sentHere, setSentHere] = useState<string | null>(null);
  const scope = useId();
  const done = sent ?? sentHere;
  const locked = superseded || !!done || sending || !onSend;

  const send = async (actionId: string) => {
    if (!onSend || locked) return;
    const wrong = firstProblem(model, values);
    if (wrong) {
      setProblem(wrong.message);
      return;
    }
    setProblem(null);
    setSending(true);
    try {
      await onSend(sendPayload(model, actionId, values));
      setSentHere(model.actions.find((action) => action.id === actionId)?.label ?? 'Sent');
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    } finally {
      setSending(false);
    }
  };

  const caption = [
    `drawn ${model.kind}`,
    agent ? `by ${agent}` : null,
    model.version > 1 ? `version ${model.version}` : null,
  ].filter(Boolean).join(' · ');

  if (model.deleted) {
    return <div className="drawn removed" role="note">{model.title} was removed by the agent.</div>;
  }

  const body = (
    <div className="drawn-body">
      <Node id="root" model={model} values={values} scope={scope} locked={locked}
        onChange={(path, value) => { setValues((current) => setPath(current, path, value)); setProblem(null); }}
        onAction={(id) => void send(id)} />
      {problem && <p className="drawn-problem" role="alert">{problem}</p>}
      {done && (
        <p className="drawn-sent" role="status">
          {/^(send|submit)$/i.test(done.trim()) ? 'Sent.' : `Sent: ${done}.`} The agent answers next.
        </p>
      )}
      {sending && <p className="drawn-sent" role="status">Sending…</p>}
    </div>
  );

  if (superseded) {
    return (
      <details className="drawn superseded">
        <summary>Earlier version of {model.title}</summary>
        {body}
      </details>
    );
  }
  return (
    <section className="drawn" aria-label={`${model.title}, drawn by the agent`}>
      <div className="drawn-caption">{caption}</div>
      {body}
    </section>
  );
}

interface NodeProps {
  id: string;
  model: DrawnModel;
  values: Values;
  scope: string;
  locked: boolean;
  onChange: (path: string, value: unknown) => void;
  onAction: (actionId: string) => void;
}

/** One component and its children. Depth-limited so a cycle cannot hang the page. */
function Node(props: NodeProps & { depth?: number }): ReactNode {
  const { id, model, values, scope, locked, onChange, onAction, depth = 0 } = props;
  const component = model.components.get(id);
  if (!component || depth > 24) return null;
  const kids = () => childrenOf(component).map((child) => (
    <Node key={child} {...props} id={child} depth={depth + 1} />
  ));
  const fieldId = `${scope}-${id}`;
  const label = typeof component.label === 'string' ? component.label : '';
  const path = bindingPath(component);
  const current = path ? getPath(values, path) : undefined;

  switch (component.component) {
    case 'Card':
      return <div className="dw-card">{kids()}</div>;
    case 'Column':
      return <div className="dw-col">{kids()}</div>;
    case 'Row':
      return <div className="dw-row">{kids()}</div>;
    case 'List':
      return <ul className="dw-list">{childrenOf(component).map((child) => (
        <li key={child}><Node {...props} id={child} depth={depth + 1} /></li>
      ))}</ul>;
    case 'Divider':
      return <hr className="dw-divider" />;
    case 'Tabs':
      return <Tabs component={component} render={(child) => <Node {...props} id={child} depth={depth + 1} />} model={model} values={values} />;
    case 'Text': {
      const text = textOf(component.text, values);
      const variant = typeof component.variant === 'string' ? component.variant : 'body';
      if (/^h[1-5]$/.test(variant)) {
        const Heading = (`h${Math.min(6, Number(variant[1]) + 2)}`) as 'h3';
        return <Heading className={`dw-text dw-${variant}`}>{text}</Heading>;
      }
      return <p className={`dw-text dw-${variant}`}>{text}</p>;
    }
    case 'Button': {
      const action = actionOf(component, model);
      const primary = component.variant === 'primary';
      return (
        <button type="button" className={primary ? 'dw-button primary' : 'dw-button'} disabled={locked || !action}
          title={action ? `Sends to the agent, which runs ${action.tool}` : undefined}
          onClick={() => action && onAction(action.id)}>
          {childrenOf(component).map((child) => textOf(model.components.get(child)?.text, values)).join(' ') || action?.label || 'Send'}
        </button>
      );
    }
    case 'TextField': {
      const variant = typeof component.variant === 'string' ? component.variant : 'shortText';
      const value = current === undefined || current === null ? '' : String(current);
      return (
        <div className="dw-field">
          <label htmlFor={fieldId}>{label}{required(component) && <span className="dw-required" aria-hidden="true"> *</span>}</label>
          {variant === 'longText'
            ? <textarea id={fieldId} rows={3} value={value} disabled={locked} aria-required={required(component)}
                onChange={(event) => path && onChange(path, event.target.value)} />
            : <input id={fieldId} type={variant === 'obscured' ? 'password' : 'text'} inputMode={variant === 'number' ? 'decimal' : undefined}
                value={value} disabled={locked} aria-required={required(component)}
                onChange={(event) => path && onChange(path, event.target.value)} />}
        </div>
      );
    }
    case 'CheckBox':
      return (
        <div className="dw-check">
          <input id={fieldId} type="checkbox" checked={current === true} disabled={locked}
            onChange={(event) => path && onChange(path, event.target.checked)} />
          <label htmlFor={fieldId}>{label}</label>
        </div>
      );
    case 'ChoicePicker': {
      const options = Array.isArray(component.options) ? component.options as { label?: unknown; value?: unknown }[] : [];
      const chosen = Array.isArray(current) ? current.map(String) : typeof current === 'string' ? [current] : [];
      const single = component.variant !== 'multipleSelection';
      return (
        <fieldset className="dw-choice">
          <legend>{label}{required(component) && <span className="dw-required" aria-hidden="true"> *</span>}</legend>
          {options.map((option, index) => {
            const value = String(option.value ?? '');
            const optionId = `${fieldId}-${index}`;
            return (
              <div className="dw-check" key={optionId}>
                <input id={optionId} type={single ? 'radio' : 'checkbox'} name={fieldId} value={value}
                  checked={chosen.includes(value)} disabled={locked}
                  onChange={(event) => path && onChange(path, single
                    ? [value]
                    : event.target.checked ? [...chosen, value] : chosen.filter((item) => item !== value))} />
                <label htmlFor={optionId}>{textOf(option.label, values) || value}</label>
              </div>
            );
          })}
        </fieldset>
      );
    }
    case 'Slider': {
      const min = typeof component.minValue === 'number' ? component.minValue : 0;
      const max = typeof component.maxValue === 'number' ? component.maxValue : 100;
      const value = typeof current === 'number' ? current : Number(current ?? min) || min;
      return (
        <div className="dw-field">
          <label htmlFor={fieldId}>{label} <span className="dw-value">{value}</span></label>
          <input id={fieldId} type="range" min={min} max={max} value={value} disabled={locked}
            onChange={(event) => path && onChange(path, Number(event.target.value))} />
        </div>
      );
    }
    case 'DateTimeInput': {
      const date = component.enableDate !== false;
      const time = component.enableTime === true;
      const type = date && time ? 'datetime-local' : time ? 'time' : 'date';
      return (
        <div className="dw-field">
          <label htmlFor={fieldId}>{label}{required(component) && <span className="dw-required" aria-hidden="true"> *</span>}</label>
          <input id={fieldId} type={type} value={current === undefined || current === null ? '' : String(current)} disabled={locked}
            onChange={(event) => path && onChange(path, event.target.value)} />
        </div>
      );
    }
    // adk-ui's insight catalog.
    case 'Metric':
      return <Metric component={component} values={values} />;
    case 'Badge':
      return <Badge component={component} values={values} />;
    case 'KeyValue':
      return <KeyValue component={component} values={values} />;
    case 'Progress':
      return <Progress component={component} values={values} />;
    case 'Sparkline':
      return <Sparkline component={component} values={values} />;
    case 'Chart':
      return <Chart component={component} values={values} />;
    case 'VegaLite':
      return <Chart component={component} values={values} vega />;
    default:
      return <p className="dw-text dw-caption">({component.component} is not shown here)</p>;
  }
}

function bindingPath(component: A2uiComponent): string | null {
  const value = component.value as { path?: unknown } | undefined;
  return value && typeof value.path === 'string' ? value.path : null;
}

function required(component: A2uiComponent): boolean {
  return Array.isArray(component.checks)
    && (component.checks as { condition?: { call?: unknown } }[]).some((check) => check.condition?.call === 'required');
}

function Tabs({ component, render, values }: { component: A2uiComponent; render: (child: string) => ReactNode; model: DrawnModel; values: Values }) {
  const items = Array.isArray(component.tabItems)
    ? (component.tabItems as { title?: unknown; child?: unknown }[]).filter((item) => typeof item.child === 'string')
    : [];
  const [selected, setSelected] = useState(0);
  const current = items[selected];
  return (
    <div className="dw-tabs">
      <div role="tablist" className="dw-tablist">
        {items.map((item, index) => (
          <button key={String(item.child)} type="button" role="tab" aria-selected={index === selected} onClick={() => setSelected(index)}>
            {textOf(item.title, values) || `Tab ${index + 1}`}
          </button>
        ))}
      </div>
      <div role="tabpanel">{current ? render(String(current.child)) : null}</div>
    </div>
  );
}
