/** Forms and cards an agent drew (adk-surface's render tools, A2UI v0.9.1 on
 *  the `forms` 1.0 catalog), read into something a component can render.
 *
 *  A draw tool's result carries the whole surface under `drawn`: the A2UI
 *  messages that build it and the actions its buttons ask for. Pure, so the
 *  renderer stays thin and everything here is tested without a DOM. */

export interface A2uiMessage {
  version?: string;
  createSurface?: { surfaceId: string; catalogId?: string };
  updateComponents?: { surfaceId: string; components: A2uiComponent[] };
  updateDataModel?: { surfaceId: string; path?: string; value?: unknown };
  deleteSurface?: { surfaceId: string };
}

/** One component: `{ id, component, ...props }`. */
export interface A2uiComponent {
  id: string;
  component: string;
  [prop: string]: unknown;
}

export interface DrawnAction {
  id: string;
  label: string;
  tool: string;
  args?: Record<string, unknown>;
}

/** What a draw tool's result records under `drawn`. */
export interface DrawnEnvelope {
  surfaceId: string;
  version: number;
  kind: string;
  catalogId?: string;
  title?: string;
  messages: A2uiMessage[];
  actions?: DrawnAction[];
  deleted?: boolean;
}

export type Values = Record<string, unknown>;

export interface DrawnModel {
  surfaceId: string;
  version: number;
  kind: string;
  title: string;
  deleted: boolean;
  /** By id. */
  components: Map<string, A2uiComponent>;
  /** The data model the drawing starts with, keyed by top-level name. */
  data: Values;
  actions: DrawnAction[];
}

/** The `drawn` envelope inside a draw tool's result, if it has one. */
export function envelopeIn(result: unknown): DrawnEnvelope | null {
  if (!result || typeof result !== 'object') return null;
  const drawn = (result as { drawn?: unknown }).drawn;
  if (!drawn || typeof drawn !== 'object') return null;
  const envelope = drawn as Partial<DrawnEnvelope>;
  if (typeof envelope.surfaceId !== 'string' || !Array.isArray(envelope.messages)) return null;
  return {
    surfaceId: envelope.surfaceId,
    version: typeof envelope.version === 'number' ? envelope.version : 0,
    kind: typeof envelope.kind === 'string' ? envelope.kind : 'card',
    ...(typeof envelope.catalogId === 'string' ? { catalogId: envelope.catalogId } : {}),
    ...(typeof envelope.title === 'string' ? { title: envelope.title } : {}),
    messages: envelope.messages,
    actions: Array.isArray(envelope.actions) ? envelope.actions : [],
    deleted: envelope.deleted === true,
  };
}

/** Replay an envelope's messages into the components and data it shows. */
export function modelOf(envelope: DrawnEnvelope): DrawnModel {
  const components = new Map<string, A2uiComponent>();
  let data: Values = {};
  for (const message of envelope.messages) {
    if (message.updateComponents) {
      components.clear();
      for (const component of message.updateComponents.components) {
        if (component && typeof component.id === 'string') components.set(component.id, component);
      }
    }
    const update = message.updateDataModel;
    if (update) {
      if (!update.path || update.path === '/') {
        data = update.value && typeof update.value === 'object' ? { ...(update.value as Values) } : {};
      } else if (update.value !== undefined && update.value !== null) {
        data = setPath(data, update.path, update.value);
      }
    }
  }
  return {
    surfaceId: envelope.surfaceId,
    version: envelope.version,
    kind: envelope.kind,
    title: envelope.title ?? envelope.surfaceId,
    deleted: envelope.deleted === true,
    components,
    data,
    actions: envelope.actions ?? [],
  };
}

/** For each surface, the newest version among `envelopes`: an older drawing
 *  of the same surface is shown collapsed under the newer one. */
export function newestBySurface(envelopes: DrawnEnvelope[]): Map<string, number> {
  const newest = new Map<string, number>();
  for (const envelope of envelopes) {
    newest.set(envelope.surfaceId, Math.max(newest.get(envelope.surfaceId) ?? 0, envelope.version));
  }
  return newest;
}

export function isSuperseded(envelope: DrawnEnvelope, newest: Map<string, number>): boolean {
  return (newest.get(envelope.surfaceId) ?? envelope.version) > envelope.version;
}

const segments = (path: string) => path.split('/').filter(Boolean);

export function getPath(data: Values, path: string): unknown {
  let current: unknown = data;
  for (const segment of segments(path)) {
    if (!current || typeof current !== 'object') return undefined;
    current = (current as Values)[segment];
  }
  return current;
}

/** A copy of `data` with `value` at `path`. */
export function setPath(data: Values, path: string, value: unknown): Values {
  const [head, ...rest] = segments(path);
  if (head === undefined) return data;
  if (rest.length === 0) return { ...data, [head]: value };
  const inner = data[head] && typeof data[head] === 'object' ? (data[head] as Values) : {};
  return { ...data, [head]: setPath(inner, rest.join('/'), value) };
}

/** A data binding `{ path }`, or nothing. */
export function bindingOf(value: unknown): string | null {
  if (value && typeof value === 'object' && typeof (value as { path?: unknown }).path === 'string') {
    return (value as { path: string }).path;
  }
  return null;
}

/** A DynamicString: a literal, or a binding read from the data. */
export function textOf(value: unknown, data: Values): string {
  if (typeof value === 'string') return value;
  if (typeof value === 'number' || typeof value === 'boolean') return String(value);
  const path = bindingOf(value);
  if (path) {
    const bound = getPath(data, path);
    return bound === undefined || bound === null ? '' : typeof bound === 'object' ? JSON.stringify(bound) : String(bound);
  }
  return '';
}

/** The ids a component lays out inside it: `child`, or an explicit `children` list. */
export function childrenOf(component: A2uiComponent): string[] {
  if (typeof component.child === 'string') return [component.child];
  if (Array.isArray(component.children)) return component.children.filter((id): id is string => typeof id === 'string');
  return [];
}

const INPUTS = new Set(['TextField', 'CheckBox', 'ChoicePicker', 'Slider', 'DateTimeInput']);

export interface Field {
  path: string;
  label: string;
  component: string;
  variant: string;
  checks: { call: string; message: string }[];
}

/** Every input of the drawing, by the data path it writes. */
export function fieldsOf(model: DrawnModel): Field[] {
  const fields: Field[] = [];
  for (const component of model.components.values()) {
    if (!INPUTS.has(component.component)) continue;
    const path = bindingOf(component.value);
    if (!path) continue;
    const checks = Array.isArray(component.checks)
      ? (component.checks as { condition?: { call?: unknown }; message?: unknown }[]).map((check) => ({
          call: typeof check.condition?.call === 'string' ? check.condition.call : '',
          message: typeof check.message === 'string' ? check.message : 'This is not right',
        }))
      : [];
    fields.push({
      path,
      label: typeof component.label === 'string' ? component.label : path.replace(/^\//, ''),
      component: component.component,
      variant: typeof component.variant === 'string' ? component.variant : '',
      checks,
    });
  }
  return fields;
}

function filled(value: unknown): boolean {
  if (value === undefined || value === null || value === false) return false;
  if (typeof value === 'string') return value.trim() !== '';
  if (Array.isArray(value)) return value.length > 0;
  return true;
}

function looksLikeEmail(value: unknown): boolean {
  if (typeof value !== 'string') return false;
  const [local, domain] = value.trim().split('@');
  return !!local && !!domain && domain.includes('.') && !/\s/.test(value.trim());
}

/** The first check a value fails, the way the host checks a send (so a
 *  person sees it before sending, not after). */
export function firstProblem(model: DrawnModel, values: Values): { path: string; message: string } | null {
  for (const field of fieldsOf(model)) {
    const value = getPath(values, field.path);
    if (field.variant === 'number' && filled(value) && Number.isNaN(Number(value))) {
      return { path: field.path, message: `${field.label}: expects a number` };
    }
    for (const check of field.checks) {
      const holds = check.call === 'required' ? filled(value)
        : check.call === 'email' ? !filled(value) || looksLikeEmail(value)
        : true;
      if (!holds) return { path: field.path, message: `${field.label}: ${check.message}` };
    }
  }
  return null;
}

/** What the run's form route takes: values by field name. */
export interface FormSendPayload {
  surface_id: string;
  version: number;
  action_id: string;
  values: Values;
}

export function sendPayload(model: DrawnModel, actionId: string, values: Values): FormSendPayload {
  const out: Values = {};
  for (const field of fieldsOf(model)) {
    const value = getPath(values, field.path);
    if (value !== undefined) out[field.path.replace(/^\//, '')] = value;
  }
  return { surface_id: model.surfaceId, version: model.version, action_id: actionId, values: out };
}

/** The action a button's `{ event: { name } }` asks for. */
export function actionOf(component: A2uiComponent, model: DrawnModel): DrawnAction | null {
  const action = component.action as { event?: { name?: unknown } } | undefined;
  const name = action?.event?.name;
  if (typeof name !== 'string') return null;
  return model.actions.find((candidate) => candidate.id === name) ?? null;
}
