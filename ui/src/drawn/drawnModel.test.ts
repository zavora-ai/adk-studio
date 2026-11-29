import { describe, expect, it } from 'vitest';
import {
  actionOf, childrenOf, envelopeIn, fieldsOf, firstProblem, getPath, isSuperseded, modelOf,
  newestBySurface, sendPayload, setPath, textOf,
} from './drawnModel';
import { refundForm } from './fixtures';

describe('a drawing read from a draw tool result', () => {
  it('finds the envelope under drawn, and nothing elsewhere', () => {
    expect(envelopeIn({ drawn: refundForm() })?.surfaceId).toBe('form-refund');
    expect(envelopeIn({ rows: [] })).toBeNull();
    expect(envelopeIn('text')).toBeNull();
    expect(envelopeIn({ drawn: { messages: [] } })).toBeNull();
  });

  it('replays the messages into components, data and actions', () => {
    const model = modelOf(refundForm());
    expect(model.title).toBe('Refund request');
    expect(model.components.size).toBe(9);
    expect(childrenOf(model.components.get('root')!)).toEqual(['body']);
    expect(childrenOf(model.components.get('body')!)).toHaveLength(5);
    expect(model.data).toEqual({ amount: '', email: '', copy: false });
    expect(actionOf(model.components.get('action-send')!, model)?.tool).toBe('issue_refund');
    expect(actionOf(model.components.get('title')!, model)).toBeNull();
  });

  it('applies a data update at a path', () => {
    const envelope = refundForm();
    envelope.messages.push({ updateDataModel: { surfaceId: 'form-refund', path: '/amount', value: '12' } });
    expect(modelOf(envelope).data.amount).toBe('12');
  });

  it('lists the fields with their checks', () => {
    const fields = fieldsOf(modelOf(refundForm()));
    expect(fields.map((field) => [field.path, field.component, field.variant])).toEqual([
      ['/amount', 'TextField', 'number'],
      ['/email', 'TextField', 'shortText'],
      ['/copy', 'CheckBox', ''],
    ]);
    expect(fields[0]!.checks).toEqual([{ call: 'required', message: 'Fill this in' }]);
  });
});

describe('versions of a surface', () => {
  it('collapses an older drawing under the newer one', () => {
    const newest = newestBySurface([refundForm(1), refundForm(2)]);
    expect(isSuperseded(refundForm(1), newest)).toBe(true);
    expect(isSuperseded(refundForm(2), newest)).toBe(false);
  });
});

describe('values and sending', () => {
  const model = modelOf(refundForm());

  it('reads and writes paths without changing the original', () => {
    const data = { a: { b: 1 } };
    const changed = setPath(data, '/a/c', 2);
    expect(changed).toEqual({ a: { b: 1, c: 2 } });
    expect(data).toEqual({ a: { b: 1 } });
    expect(getPath(changed, '/a/c')).toBe(2);
    expect(getPath(changed, '/x/y')).toBeUndefined();
  });

  it('resolves bound text', () => {
    expect(textOf('plain', {})).toBe('plain');
    expect(textOf({ path: '/amount' }, { amount: 40 })).toBe('40');
    expect(textOf({ call: 'now' }, {})).toBe('');
  });

  it('says what is wrong before sending, as the host would', () => {
    expect(firstProblem(model, model.data)).toEqual({ path: '/amount', message: 'Amount: Fill this in' });
    expect(firstProblem(model, { ...model.data, amount: 'forty' })).toEqual({ path: '/amount', message: 'Amount: expects a number' });
    expect(firstProblem(model, { ...model.data, amount: '40', email: 'nope' })?.message).toBe('Email: Enter an email address');
    expect(firstProblem(model, { ...model.data, amount: '40' })).toBeNull();
  });

  it('sends values by field name with the version seen', () => {
    expect(sendPayload(model, 'send', { amount: '40', email: '', copy: true })).toEqual({
      surface_id: 'form-refund', version: 1, action_id: 'send', values: { amount: '40', email: '', copy: true },
    });
  });
});
