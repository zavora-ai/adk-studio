import { describe, expect, it } from 'vitest';
import { parseInline, parseMarkdown, safeHref } from './markdownModel';

describe('markdown in replies', () => {
  it('reads headings, paragraphs, lists and code', () => {
    const blocks = parseMarkdown([
      '## 3. Other options',
      'Contact the **manufacturer** first.',
      'Then the store.',
      '',
      '- The `receipt`',
      '- Photos of any defect,',
      '  taken in daylight',
      '1. Ask',
      '2. Wait',
      '```',
      'let x = 1;',
      '```',
    ].join('\n'));
    expect(blocks.map((block) => block.kind)).toEqual(['heading', 'paragraph', 'list', 'list', 'code']);
    expect(blocks[1]).toMatchObject({ kind: 'paragraph', lines: [[{ kind: 'text', text: 'Contact the ' }, { kind: 'strong' }, { kind: 'text', text: ' first.' }], [{ kind: 'text', text: 'Then the store.' }]] });
    expect(blocks[2]).toMatchObject({ kind: 'list', ordered: false });
    expect((blocks[2] as { items: unknown[] }).items).toHaveLength(2);
    expect(JSON.stringify(blocks[2])).toContain('taken in daylight');
    expect(blocks[3]).toMatchObject({ kind: 'list', ordered: true });
    expect(blocks[4]).toEqual({ kind: 'code', text: 'let x = 1;' });
  });

  it('keeps markup as text and links only where they are safe', () => {
    expect(parseInline('<script>alert(1)</script>')).toEqual([{ kind: 'text', text: '<script>alert(1)</script>' }]);
    // Never a link; the stray bracket stays as the text it is.
    expect(parseInline('[go](javascript:alert(1))')).toEqual([{ kind: 'text', text: 'go' }, { kind: 'text', text: ')' }]);
    expect(parseInline('[docs](https://example.com/a)')).toEqual([{ kind: 'link', href: 'https://example.com/a', children: [{ kind: 'text', text: 'docs' }] }]);
    expect(safeHref('mailto:a@b.c')).toBe('mailto:a@b.c');
    expect(safeHref('data:text/html,x')).toBeNull();
  });

  it('does not italicise snake_case or a lone star', () => {
    expect(parseInline('call issue_refund_now please')).toEqual([{ kind: 'text', text: 'call issue_refund_now please' }]);
    expect(parseInline('5 * 3 = 15')).toEqual([{ kind: 'text', text: '5 * 3 = 15' }]);
    expect(parseInline('an *important* word')).toEqual([
      { kind: 'text', text: 'an ' }, { kind: 'em', children: [{ kind: 'text', text: 'important' }] }, { kind: 'text', text: ' word' },
    ]);
  });
});

describe('tables in a reply', () => {
  it('reads a header, a separator and rows, with alignment and inline marks', async () => {
    const { parseMarkdown } = await import('./markdownModel');
    const blocks = parseMarkdown([
      '**Key ratios**',
      '| Ratio | Q3 | Q2 |',
      '|---|---:|:---:|',
      '| Revenue growth | 16.7% | 15.0% |',
      '| Cost growth | **7.9%** | 6.3% |',
      '',
      'After.',
    ].join('\n'));
    expect(blocks.map((block) => block.kind)).toEqual(['paragraph', 'table', 'paragraph']);
    const table = blocks[1] as Extract<(typeof blocks)[number], { kind: 'table' }>;
    expect(table.header.map((cell) => cell.map((run) => (run.kind === 'text' ? run.text : '')).join(''))).toEqual(['Ratio', 'Q3', 'Q2']);
    expect(table.align).toEqual([null, 'right', 'center']);
    expect(table.rows).toHaveLength(2);
    expect(table.rows[1]![1]![0]!.kind).toBe('strong');
  });

  it('leaves a line with a pipe but no separator as text', async () => {
    const { parseMarkdown } = await import('./markdownModel');
    expect(parseMarkdown('a | b\nnext line').map((block) => block.kind)).toEqual(['paragraph']);
  });
});
