import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ModelList } from './api';
import { forgetModels, modelHint, modelsFor } from './modelsModel';

const own: ModelList = {
  endpoint: { provider: 'openai', url: 'https://api.openai.com/v1', custom: false },
  models: [{ id: 'gpt-5' }, { id: 'gpt-5-mini' }],
  hidden: 12,
};

const gateway: ModelList = {
  endpoint: { provider: 'openai', url: 'http://10.0.0.5:8000/v1', custom: true, variable: 'OPENAI_BASE_URL' },
  models: [{ id: 'qwen3-32b' }],
  hidden: 1,
};

describe('modelHint', () => {
  it('says nothing while the list is on its way, or when the model is offered', () => {
    expect(modelHint('openai', 'gpt-5', null, null)).toBeNull();
    expect(modelHint('openai', 'gpt-5', own, null)).toBeNull();
    expect(modelHint('openai', '', own, null)).toBeNull();
  });

  it('warns when the typed model is not one the endpoint offers', () => {
    expect(modelHint('openai', 'gpt-4-turbo', own, null)).toEqual({
      tone: 'warn',
      text: 'OpenAI does not list gpt-4-turbo. Pick one it offers, or check the id.',
    });
    expect(modelHint('openai', 'claude-opus-5-5', gateway, null)?.text)
      .toBe('http://10.0.0.5:8000/v1 (OPENAI_BASE_URL) does not list claude-opus-5-5. Pick one it offers, or check the id.');
  });

  it('names an endpoint the person set, so they know which one is asked', () => {
    expect(modelHint('openai', 'qwen3-32b', gateway, null)).toEqual({
      tone: 'note',
      text: '1 model at http://10.0.0.5:8000/v1 (OPENAI_BASE_URL).',
    });
  });

  it('keeps the field usable when the list cannot be read', () => {
    expect(modelHint('anthropic', 'claude-opus-5-5', null, 'the key was refused')).toEqual({
      tone: 'note',
      text: 'The Anthropic model list could not be read (the key was refused). Type the model\'s id.',
    });
  });

  it('does not warn about a list with nothing in it', () => {
    expect(modelHint('openai', 'anything', { ...gateway, models: [] }, null)?.tone).toBe('note');
  });
});

describe('modelsFor', () => {
  afterEach(() => forgetModels());

  it('asks once per provider and shares the answer', async () => {
    const fetchList = vi.fn(async () => own);
    await Promise.all([modelsFor('openai', fetchList), modelsFor('openai', fetchList)]);
    await modelsFor('openai', fetchList);
    expect(fetchList).toHaveBeenCalledTimes(1);
  });

  it('asks again after a failure', async () => {
    const fetchList = vi.fn()
      .mockRejectedValueOnce(new Error('offline'))
      .mockResolvedValueOnce(own);
    await expect(modelsFor('openai', fetchList)).rejects.toThrow('offline');
    await expect(modelsFor('openai', fetchList)).resolves.toBe(own);
    expect(fetchList).toHaveBeenCalledTimes(2);
  });
});
