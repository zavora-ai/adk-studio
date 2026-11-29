/** The little markdown models write in replies, read into blocks and inline
 *  runs for rendering as React elements. No HTML is ever produced from the
 *  text, so a reply cannot inject markup: a `<script>` in a reply is shown as
 *  the characters it is.
 *
 *  Covers what agent replies use: headings, paragraphs with line breaks,
 *  bullet and numbered lists, fenced code, inline code, bold, italic and
 *  links. Anything else is shown as written. */

export type Inline =
  | { kind: 'text'; text: string }
  | { kind: 'code'; text: string }
  | { kind: 'strong'; children: Inline[] }
  | { kind: 'em'; children: Inline[] }
  | { kind: 'link'; href: string; children: Inline[] };

export type Block =
  | { kind: 'heading'; level: 1 | 2 | 3; content: Inline[] }
  | { kind: 'paragraph'; lines: Inline[][] }
  | { kind: 'list'; ordered: boolean; items: Inline[][] }
  | { kind: 'code'; text: string }
  | { kind: 'table'; header: Inline[][]; rows: Inline[][][]; align: ('left' | 'right' | 'center' | null)[] };

/** The cells of a table row: `| a | b |` or `a | b`. */
function cells(line: string): string[] {
  let body = line.trim();
  if (body.startsWith('|')) body = body.slice(1);
  if (body.endsWith('|') && !body.endsWith('\\|')) body = body.slice(0, -1);
  return body.split(/(?<!\\)\|/).map((cell) => cell.trim().replace(/\\\|/g, '|'));
}

/** A table's separator row: `|---|:--:|--:|`. */
const SEPARATOR = /^\s*\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)*\|?\s*$/;

/** Only these leave the page: anything else (javascript:, data:) stays text. */
export function safeHref(href: string): string | null {
  const trimmed = href.trim();
  return /^(https?:|mailto:)/i.test(trimmed) ? trimmed : null;
}

export function parseInline(text: string): Inline[] {
  const out: Inline[] = [];
  let plain = '';
  const flush = () => {
    if (plain) out.push({ kind: 'text', text: plain });
    plain = '';
  };
  let index = 0;
  while (index < text.length) {
    const rest = text.slice(index);
    const code = /^`([^`\n]+)`/.exec(rest);
    if (code) {
      flush();
      out.push({ kind: 'code', text: code[1]! });
      index += code[0].length;
      continue;
    }
    const strong = /^(\*\*|__)(?=\S)([\s\S]*?\S)\1/.exec(rest);
    if (strong) {
      flush();
      out.push({ kind: 'strong', children: parseInline(strong[2]!) });
      index += strong[0].length;
      continue;
    }
    const em = /^(\*|_)(?=\S)([^*_\n]*?\S)\1(?![*_\w])/.exec(rest);
    if (em && (index === 0 || !/\w/.test(text[index - 1]!))) {
      flush();
      out.push({ kind: 'em', children: parseInline(em[2]!) });
      index += em[0].length;
      continue;
    }
    const link = /^\[([^\]\n]+)\]\(([^)\s]+)\)/.exec(rest);
    if (link) {
      const href = safeHref(link[2]!);
      flush();
      if (href) out.push({ kind: 'link', href, children: parseInline(link[1]!) });
      else out.push({ kind: 'text', text: link[1]! });
      index += link[0].length;
      continue;
    }
    plain += text[index];
    index += 1;
  }
  flush();
  return out;
}

const BULLET = /^\s*[-*•]\s+(.*)$/;
const NUMBERED = /^\s*\d+[.)]\s+(.*)$/;
const HEADING = /^(#{1,6})\s+(.*?)\s*#*\s*$/;

export function parseMarkdown(text: string): Block[] {
  const blocks: Block[] = [];
  const lines = text.replace(/\r\n?/g, '\n').split('\n');
  let paragraph: Inline[][] = [];
  let list: { ordered: boolean; items: Inline[][] } | null = null;
  const endParagraph = () => {
    if (paragraph.length) blocks.push({ kind: 'paragraph', lines: paragraph });
    paragraph = [];
  };
  const endList = () => {
    if (list) blocks.push({ kind: 'list', ordered: list.ordered, items: list.items });
    list = null;
  };
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index]!;
    if (/^\s*```/.test(line)) {
      endParagraph();
      endList();
      const body: string[] = [];
      index += 1;
      while (index < lines.length && !/^\s*```/.test(lines[index]!)) {
        body.push(lines[index]!);
        index += 1;
      }
      blocks.push({ kind: 'code', text: body.join('\n') });
      continue;
    }
    if (line.trim() === '') {
      endParagraph();
      endList();
      continue;
    }
    // A table: a row of cells, then a separator row, then rows until a line
    // that has no `|`.
    if (line.includes('|') && index + 1 < lines.length && SEPARATOR.test(lines[index + 1]!)) {
      endParagraph();
      endList();
      const header = cells(line);
      const align = cells(lines[index + 1]!).map((cell) => {
        const left = cell.startsWith(':');
        const right = cell.endsWith(':');
        return left && right ? 'center' : right ? 'right' : left ? 'left' : null;
      });
      const rows: Inline[][][] = [];
      index += 2;
      while (index < lines.length && lines[index]!.includes('|') && lines[index]!.trim() !== '') {
        const row = cells(lines[index]!);
        rows.push(header.map((_, at) => parseInline(row[at] ?? '')));
        index += 1;
      }
      index -= 1;
      blocks.push({ kind: 'table', header: header.map(parseInline), rows, align: header.map((_, at) => align[at] ?? null) });
      continue;
    }
    const heading = HEADING.exec(line);
    if (heading) {
      endParagraph();
      endList();
      const level = Math.min(3, heading[1]!.length) as 1 | 2 | 3;
      blocks.push({ kind: 'heading', level, content: parseInline(heading[2]!) });
      continue;
    }
    const bullet = BULLET.exec(line);
    const numbered = bullet ? null : NUMBERED.exec(line);
    if (bullet || numbered) {
      endParagraph();
      const ordered = !!numbered;
      if (list && list.ordered !== ordered) endList();
      if (!list) list = { ordered, items: [] };
      list.items.push(parseInline((bullet ?? numbered)![1]!));
      continue;
    }
    if (list && /^\s{2,}\S/.test(line)) {
      // A wrapped list item: more of the last one.
      const items: Inline[][] = list.items;
      items[items.length - 1] = [...items[items.length - 1]!, { kind: 'text', text: ' ' }, ...parseInline(line.trim())];
      continue;
    }
    endList();
    paragraph.push(parseInline(line));
  }
  endParagraph();
  endList();
  return blocks;
}
