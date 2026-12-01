import ts from 'typescript';
import { describe, expect, it } from 'vitest';
import th from '../locales/th.json';
import en from '../locales/en.json';

type Tree = { [k: string]: string | Tree };

/** `a.b.c` → value for every leaf. */
function leaves(tree: Tree, prefix = ''): Map<string, unknown> {
  const out = new Map<string, unknown>();
  for (const [k, v] of Object.entries(tree)) {
    const key = prefix + k;
    if (v && typeof v === 'object') for (const [lk, lv] of leaves(v, `${key}.`)) out.set(lk, lv);
    else out.set(key, v);
  }
  return out;
}

const placeholders = (s: string) => [...s.matchAll(/\{\{\s*(\w+)\s*\}\}/g)].map((m) => m[1]).sort();

describe('locales', () => {
  const thLeaves = leaves(th as Tree);
  const enLeaves = leaves(en as Tree);

  it('th.json and en.json have identical key sets', () => {
    expect([...enLeaves.keys()].filter((k) => !thLeaves.has(k))).toEqual([]);
    expect([...thLeaves.keys()].filter((k) => !enLeaves.has(k))).toEqual([]);
  });

  it('every value is a non-empty string', () => {
    for (const [lang, map] of [['th', thLeaves], ['en', enLeaves]] as const) {
      const bad = [...map].filter(([, v]) => typeof v !== 'string' || v.trim() === '').map(([k]) => `${lang}:${k}`);
      expect(bad).toEqual([]);
    }
  });

  it('both languages use the same {{placeholders}}', () => {
    const mismatched = [...thLeaves.keys()].filter(
      (k) => JSON.stringify(placeholders(String(thLeaves.get(k)))) !== JSON.stringify(placeholders(String(enLeaves.get(k) ?? ''))),
    );
    expect(mismatched).toEqual([]);
  });
});

const THAI = /[\u0E00-\u0E7F]/;

/** Every .ts/.tsx under src except locales, tests, fixtures and declarations, as raw text by path. */
const SOURCES = import.meta.glob<string>(
  ['../**/*.{ts,tsx}', '!../**/*.test.{ts,tsx}', '!../**/*.d.ts', '!../locales/**', '!../**/__fixtures__/**'],
  { query: '?raw', import: 'default', eager: true },
);

/** Lines of `file` with Thai outside comments (comments are trivia or JSDoc nodes, never leaf tokens). */
function thaiOutsideComments([file, text]: [string, string]): string[] {
  const sf = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true, file.endsWith('.tsx') ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const hits: string[] = [];
  const visit = (node: ts.Node) => {
    // JSDoc comments show up as child nodes; they are comments, so skip them.
    if (node.kind >= ts.SyntaxKind.FirstJSDocNode && node.kind <= ts.SyntaxKind.LastJSDocNode) return;
    if (node.getChildCount(sf) === 0) {
      // A leaf token: its own text (no leading trivia) is code, a string or JSX text.
      const tokenText = text.slice(node.getStart(sf), node.getEnd());
      if (THAI.test(tokenText)) {
        const { line } = sf.getLineAndCharacterOfPosition(node.getStart(sf));
        hits.push(`${file}:${line + 1}: ${tokenText.trim().slice(0, 60)}`);
      }
    }
    node.getChildren(sf).forEach(visit);
  };
  visit(sf);
  return hits;
}

describe('no hard-coded Thai in UI source', () => {
  it('keeps every Thai string in the locale files', () => {
    const files = Object.entries(SOURCES);
    expect(files.length).toBeGreaterThan(20);
    expect(files.flatMap(thaiOutsideComments)).toEqual([]);
  });
});
