import { describe, expect, it } from 'vitest';
import type { LabExtractedRow, LabScanLine } from '../../api';
import { emptyRow, flagOf, fromExtraction, locate, parseNum, pendingCount, saveBlocker, toSave } from './review';

const row = (over: Partial<LabExtractedRow>): LabExtractedRow => ({
  key: 'hb', name: 'Hemoglobin', value: 14.2, unit: 'g/dL', ref_low: 13, ref_high: 17, uncertain: false, reason: '', ...over,
});

describe('lab review', () => {
  it('parses typed numbers, Thai digits and decimal commas', () => {
    expect(parseNum('14.2')).toBe(14.2);
    expect(parseNum(' 1,234.5 ')).toBe(1234.5);
    expect(parseNum('5,6')).toBe(5.6);
    expect(parseNum('๑๓๑')).toBe(131);
    expect(parseNum('250,000')).toBe(250000);
    expect(parseNum('1l8')).toBeNull();
    expect(parseNum('<130')).toBeNull();
    expect(parseNum('')).toBeNull();
  });

  it('puts uncertain rows first and keeps report order otherwise', () => {
    const rows = fromExtraction([
      row({ key: 'hb' }),
      row({ key: 'fbs', name: 'FBS', value: 118, uncertain: true, reason: 'OCR read "1l8"' }),
      row({ key: 'ldl', name: 'LDL-C', value: null, uncertain: true, reason: 'unreadable' }),
      row({ key: 'k', name: 'Potassium', ref_low: null }),
    ]);
    expect(rows.map((r) => r.key)).toEqual(['fbs', 'ldl', 'hb', 'k']);
    expect(rows[1].value).toBe('');
    expect(rows[3].refLow).toBe('');
  });

  it('enables Save only when every uncertain row is confirmed and the rows are valid', () => {
    const rows = fromExtraction([row({}), row({ key: 'fbs', name: 'FBS', value: 118, uncertain: true, reason: 'x' })]);
    expect(pendingCount(rows)).toBe(1);
    expect(saveBlocker(rows, '2026-11-15')).toBe('pending');
    rows[0].confirmed = true;
    expect(saveBlocker(rows, '2026-11-15')).toBeNull();
    expect(saveBlocker(rows, '2026-02-30')).toBe('date');
    expect(saveBlocker(rows, '')).toBe('date');
    rows[1].value = '1l8';
    expect(saveBlocker(rows, '2026-11-15')).toBe('invalid');
    expect(saveBlocker([emptyRow()], '2026-11-15')).toBe('empty');
  });

  it('saves filled rows only, with numbers and nulls', () => {
    const manual = { ...emptyRow(), name: ' LDL-C ', value: '131', unit: 'mg/dL', refHigh: '130' };
    expect(toSave([emptyRow(), manual])).toEqual([
      { key: '', name: 'LDL-C', value: 131, unit: 'mg/dL', ref_low: null, ref_high: 130 },
    ]);
    expect(saveBlocker([emptyRow(), manual], '2026-11-15')).toBeNull();
    expect(flagOf(manual)).toBe('H');
  });

  it('locates the scanned line of a row by its name, then its value', () => {
    const lines: LabScanLine[] = [
      { page: 0, text: 'Collected: 15/11/2026', bbox: [0, 0, 1, 0.02] },
      { page: 0, text: 'ฮีโมโกลบิน (HemOglobin)\t14.2\tg/dL\t13.0-17.0', bbox: [0.1, 0.3, 0.8, 0.02] },
      { page: 1, text: 'TSH\t2.35\tuIU/mL', bbox: [0.1, 0.5, 0.6, 0.02] },
    ];
    const [hb, tsh, other] = fromExtraction([row({}), row({ key: 'tsh', name: 'TSH', value: 2.35 }), row({ name: 'Ferritin', value: 99 })]);
    expect(locate(hb, lines)?.bbox).toEqual([0.1, 0.3, 0.8, 0.02]);
    expect(locate(tsh, lines)?.page).toBe(1);
    expect(locate(other, lines)).toBeNull();
  });
});
