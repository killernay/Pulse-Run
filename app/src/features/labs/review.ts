/** Pure helpers for the check-up report review table and manual form. */
import type { LabExtractedRow, LabReviewedRow, LabScanLine } from '../../api';

/** One editable row; numbers stay strings while the user types. */
export interface EditRow {
  id: string;
  key: string;
  name: string;
  value: string;
  unit: string;
  refLow: string;
  refHigh: string;
  /** AI or code marked the row as possibly misread. */
  uncertain: boolean;
  reason: string;
  /** The user pressed OK on an uncertain row. */
  confirmed: boolean;
}

let nextId = 0;
const newId = () => `r${++nextId}`;

/**
 * A number typed or read in a cell: Thai digits are accepted, a comma followed by one or two
 * digits is a decimal comma (`5,6`), other commas group thousands (`250,000`). Anything
 * else is `null`.
 */
export function parseNum(s: string): number | null {
  // Thai digits U+0E50..U+0E59 → 0..9.
  let t = s.trim().replace(/[\u0E50-\u0E59]/g, (d) => String(d.charCodeAt(0) - 0x0e50)).replace(/\s+/g, '');
  if (!t) return null;
  if (/^-?\d+,\d{1,2}$/.test(t)) t = t.replace(',', '.');
  else t = t.replace(/,/g, '');
  if (!/^-?(\d+\.?\d*|\.\d+)$/.test(t)) return null;
  const n = Number(t);
  return Number.isFinite(n) ? n : null;
}

const numText = (n: number | null) => (n == null ? '' : String(n));

/** Rows from the AI, uncertain ones first (report order otherwise). */
export function fromExtraction(rows: LabExtractedRow[]): EditRow[] {
  const edit = rows.map((r) => ({
    id: newId(),
    key: r.key,
    name: r.name,
    value: numText(r.value),
    unit: r.unit,
    refLow: numText(r.ref_low),
    refHigh: numText(r.ref_high),
    uncertain: r.uncertain,
    reason: r.reason,
    confirmed: false,
  }));
  return [...edit.filter((r) => r.uncertain), ...edit.filter((r) => !r.uncertain)];
}

export function emptyRow(): EditRow {
  return { id: newId(), key: '', name: '', value: '', unit: '', refLow: '', refHigh: '', uncertain: false, reason: '', confirmed: false };
}

/** Uncertain rows still waiting for the user's OK. */
export const pendingCount = (rows: EditRow[]) => rows.filter((r) => r.uncertain && !r.confirmed).length;

/** `YYYY-MM-DD` that is a real date. */
export function validDate(s: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(s)) return false;
  const d = new Date(`${s}T00:00:00Z`);
  return !Number.isNaN(d.getTime()) && d.toISOString().startsWith(s);
}

/** A row is filled when it has a name or a value; filled rows need both and numeric ranges. */
const filled = (r: EditRow) => r.name.trim() !== '' || r.value.trim() !== '';

export function rowValid(r: EditRow): boolean {
  if (!filled(r)) return true;
  const range = (s: string) => s.trim() === '' || parseNum(s) != null;
  return r.name.trim() !== '' && parseNum(r.value) != null && range(r.refLow) && range(r.refHigh);
}

/**
 * Why Save is disabled, or `null` when it may run: every uncertain row confirmed, a valid
 * date, at least one filled row, and every filled row valid.
 */
export function saveBlocker(rows: EditRow[], date: string): 'pending' | 'date' | 'empty' | 'invalid' | null {
  if (pendingCount(rows) > 0) return 'pending';
  if (!validDate(date)) return 'date';
  if (!rows.some(filled)) return 'empty';
  if (!rows.every(rowValid)) return 'invalid';
  return null;
}

/** The rows to save (empty rows dropped). Saving confirms every remaining row. */
export function toSave(rows: EditRow[]): LabReviewedRow[] {
  return rows.filter(filled).map((r) => ({
    key: r.key,
    name: r.name.trim(),
    value: parseNum(r.value) ?? NaN,
    unit: r.unit.trim(),
    ref_low: parseNum(r.refLow),
    ref_high: parseNum(r.refHigh),
  }));
}

/** `H` / `L` against the reference range, as the doctor report flags it. */
export function flagOf(r: EditRow): 'H' | 'L' | null {
  const v = parseNum(r.value);
  if (v == null) return null;
  const lo = parseNum(r.refLow);
  const hi = parseNum(r.refHigh);
  if (lo != null && v < lo) return 'L';
  if (hi != null && v > hi) return 'H';
  return null;
}

const squash = (s: string) => s.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');

/**
 * The scanned line a row most likely came from: the name (or its part in brackets) inside
 * the line counts most, the value text next. `null` when nothing matches.
 */
export function locate(row: EditRow, lines: LabScanLine[]): LabScanLine | null {
  const names = [row.name, ...(row.name.match(/\(([^)]+)\)/)?.slice(1) ?? []), row.name.split('(')[0]]
    .map(squash)
    .filter((n) => n.length >= 2);
  const value = row.value.trim();
  let best: LabScanLine | null = null;
  let bestScore = 0;
  for (const line of lines) {
    const text = squash(line.text);
    const score = (names.some((n) => text.includes(n)) ? 2 : 0) + (value && line.text.includes(value) ? 1 : 0);
    if (score > bestScore) {
      best = line;
      bestScore = score;
    }
  }
  return best;
}
