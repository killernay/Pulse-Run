/**
 * A tiny markdown subset for model answers: headings, paragraphs, bullet and numbered lists,
 * GFM pipe tables, bold, italic and inline code. Output is plain data rendered as React
 * elements, so raw HTML in the text stays literal text (never parsed), and links render as
 * their text only.
 */

export type Inline =
  | { t: 'text'; v: string }
  | { t: 'strong'; c: Inline[] }
  | { t: 'em'; c: Inline[] }
  | { t: 'code'; v: string };

export type Align = 'left' | 'center' | 'right' | null;

export type Block =
  | { t: 'h'; level: 1 | 2 | 3; c: Inline[] }
  | { t: 'p'; c: Inline[] }
  | { t: 'ul' | 'ol'; items: Inline[][] }
  | { t: 'table'; align: Align[]; head: Inline[][]; rows: Inline[][][] };

/** Bold `**x**`/`__x__`, italic `*x*`/`_x_`, code `` `x` ``, links `[x](url)` → text x. */
export function parseInline(src: string): Inline[] {
  const out: Inline[] = [];
  let text = '';
  const flush = () => {
    if (text) out.push({ t: 'text', v: text });
    text = '';
  };
  let i = 0;
  while (i < src.length) {
    const rest = src.slice(i);
    let m: RegExpMatchArray | null;
    if ((m = rest.match(/^`([^`]+)`/))) {
      flush();
      out.push({ t: 'code', v: m[1] });
    } else if ((m = rest.match(/^(\*\*|__)(?=\S)([\s\S]*?\S)\1/))) {
      flush();
      out.push({ t: 'strong', c: parseInline(m[2]) });
    } else if ((m = rest.match(/^(\*|_)(?=\S)([^*_]*?\S)\1(?![*_])/))) {
      flush();
      out.push({ t: 'em', c: parseInline(m[2]) });
    } else if ((m = rest.match(/^\[([^\]]+)\]\((?:[^()]|\([^()]*\))*\)/))) {
      flush();
      out.push(...parseInline(m[1]));
    } else {
      text += src[i];
      i += 1;
      continue;
    }
    i += m[0].length;
  }
  flush();
  return out;
}

const HEADING = /^(#{1,6})\s+(.*)$/;
const BULLET = /^\s*[-*•]\s+(.*)$/;
const NUMBERED = /^\s*\d+[.)]\s+(.*)$/;
const TABLE_ROW = /^\s*\|.*\|\s*$/;
const TABLE_SEPARATOR = /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$/;

/** Cells of a `| a | b |` row; `\|` stays a literal pipe inside a cell. */
function splitRow(line: string): string[] {
  const inner = line.trim().replace(/^\|/, '').replace(/\|$/, '');
  return inner.split(/(?<!\\)\|/).map((c) => c.replace(/\\\|/g, '|').trim());
}

function alignOf(cell: string): Align {
  const left = cell.startsWith(':');
  const right = cell.endsWith(':');
  return left && right ? 'center' : right ? 'right' : left ? 'left' : null;
}

export function parseMarkdown(src: string): Block[] {
  const blocks: Block[] = [];
  let para: string[] = [];
  let list: { t: 'ul' | 'ol'; items: Inline[][] } | null = null;
  const endPara = () => {
    if (para.length) blocks.push({ t: 'p', c: parseInline(para.join(' ')) });
    para = [];
  };
  const endList = () => {
    if (list) blocks.push(list);
    list = null;
  };
  const lines = src.replace(/\r\n?/g, '\n').split('\n');
  for (let i = 0; i < lines.length; i += 1) {
    const raw = lines[i];
    const line = raw.trimEnd();
    let m: RegExpMatchArray | null;
    if (!line.trim()) {
      endPara();
      endList();
    } else if (TABLE_ROW.test(line) && i + 1 < lines.length && TABLE_SEPARATOR.test(lines[i + 1])) {
      endPara();
      endList();
      const head = splitRow(line);
      const align = splitRow(lines[i + 1]).map(alignOf);
      const rows: Inline[][][] = [];
      i += 2;
      while (i < lines.length && TABLE_ROW.test(lines[i])) {
        const cells = splitRow(lines[i]);
        // Pad or trim to the header width so every row renders the same columns.
        rows.push(head.map((_, j) => parseInline(cells[j] ?? '')));
        i += 1;
      }
      i -= 1;
      blocks.push({ t: 'table', align: head.map((_, j) => align[j] ?? null), head: head.map(parseInline), rows });
    } else if ((m = line.match(HEADING))) {
      endPara();
      endList();
      blocks.push({ t: 'h', level: Math.min(m[1].length, 3) as 1 | 2 | 3, c: parseInline(m[2].replace(/#+\s*$/, '').trim()) });
    } else if ((m = line.match(BULLET)) || (m = line.match(NUMBERED))) {
      endPara();
      const kind = BULLET.test(line) ? 'ul' : 'ol';
      if (list && list.t !== kind) endList();
      list ??= { t: kind, items: [] };
      list.items.push(parseInline(m[1]));
    } else if (list && /^\s{2,}\S/.test(raw)) {
      // Continuation of the previous list item.
      const items: Inline[][] = list.items;
      items[items.length - 1].push({ t: 'text', v: ` ${line.trim()}` });
    } else {
      endList();
      para.push(line.trim());
    }
  }
  endPara();
  endList();
  return blocks;
}
