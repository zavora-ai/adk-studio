/** The model field's suggestions and the line under it: which models the
 *  provider offers at the endpoint Studio reaches it at, and whether the one
 *  typed is among them. Pure, so it is tested without a DOM. */

import type { ModelList } from './api';

const PROVIDER_NAMES: Record<string, string> = { anthropic: 'Anthropic', gemini: 'Gemini', openai: 'OpenAI' };

export function providerName(provider: string): string {
  return PROVIDER_NAMES[provider] ?? provider;
}

/** What the person sees under the model field.
 *  - `null` while the list is being fetched, or when there is nothing to say;
 *  - `note` for where the list came from;
 *  - `warn` when the typed model is not one the endpoint offers. */
export function modelHint(
  provider: string,
  model: string,
  list: ModelList | null,
  problem: string | null,
): { tone: 'note' | 'warn'; text: string } | null {
  if (problem) {
    return { tone: 'note', text: `The ${providerName(provider)} model list could not be read (${problem}). Type the model's id.` };
  }
  if (!list) return null;
  const where = list.endpoint.custom
    ? `${list.endpoint.url}${list.endpoint.variable ? ` (${list.endpoint.variable})` : ''}`
    : providerName(provider);
  const typed = model.trim();
  if (typed && list.models.length > 0 && !list.models.some((offered) => offered.id === typed)) {
    return { tone: 'warn', text: `${where} does not list ${typed}. Pick one it offers, or check the id.` };
  }
  if (list.endpoint.custom) {
    return { tone: 'note', text: `${list.models.length} model${list.models.length === 1 ? '' : 's'} at ${where}.` };
  }
  return null;
}

/** One provider's list, asked once per page and shared by every field that
 *  needs it. A failure is not kept, so the next field asks again. */
const asked = new Map<string, Promise<ModelList>>();

export function modelsFor(provider: string, fetchList: (provider: string) => Promise<ModelList>): Promise<ModelList> {
  let pending = asked.get(provider);
  if (!pending) {
    pending = fetchList(provider);
    asked.set(provider, pending);
    pending.catch(() => asked.delete(provider));
  }
  return pending;
}

/** Forget the kept lists, so the next field asks the endpoint again. */
export function forgetModels(): void {
  asked.clear();
}
