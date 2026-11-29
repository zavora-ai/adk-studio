import { describe, expect, it } from 'vitest';
import { agent, book, desk } from './libraryFixtures';
import { findTemplates, flowSentence, flowsInOrder, modelLabel, shapeLine } from './libraryModel';

describe('finding a template', () => {
  const all = [desk, book];
  it('matches every word against names, summaries, tags and agents', () => {
    expect(findTemplates(all, '', null)).toEqual(all);
    expect(findTemplates(all, 'charged', null)).toEqual([]);
    expect(findTemplates(all, 'Line EDITOR', null)).toEqual([book]);
    expect(findTemplates(all, 'routing specialist', null)).toEqual([desk]);
    expect(findTemplates(all, '', 'writing')).toEqual([book]);
    expect(findTemplates(all, 'helpdesk', 'writing')).toEqual([]);
  });

  it('puts a match in the name before one only in an agent description', () => {
    const checker = { ...desk, id: 'research-fact-checker', name: 'Fact-checker', summary: 'Checks claims.', agents: [agent('c', 'Checker')] };
    const social = { ...book, id: 'marketing-social', name: 'Social studio', agents: [agent('e', 'Editor', 'checks consistent facts')] };
    expect(findTemplates([social, checker], 'fact', null).map((template) => template.id)).toEqual(['research-fact-checker', 'marketing-social']);
  });
});

describe('saying what a template is', () => {
  it('names its shape and size', () => {
    expect(shapeLine(desk)).toBe('Team · 3 agents');
    expect(shapeLine(book)).toBe('Workflow · 4 agents');
    expect(shapeLine({ ...book, shape: 'agent', agents: [agent('a', 'A')] })).toBe('One agent');
  });

  it('describes each flow in words, outermost first', () => {
    expect(flowsInOrder(book).map((flow) => flow.key)).toEqual(['book', 'drafting']);
    expect(flowSentence(book, book.flows![1]!)).toBe('Development editor, Outliner and Write and edit work in turn, each reading what came before.');
    expect(flowSentence(book, book.flows![0]!)).toBe('Chapter writer and Line editor take turns, up to 3 rounds.');
    expect(flowSentence(desk, desk.flows![0]!)).toBe('Each message goes to one of Billing specialist and Technical specialist. Anything else goes to General support.');
  });

  it('shortens model ids', () => {
    expect(modelLabel(undefined)).toBe('Opus');
    expect(modelLabel('claude-haiku-5-5')).toBe('Haiku');
    expect(modelLabel('gpt-5-mini')).toBe('gpt-5-mini');
  });
});
