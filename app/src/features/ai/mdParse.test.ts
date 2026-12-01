import { describe, expect, it } from 'vitest';
import { parseInline, parseMarkdown } from './mdParse';

describe('parseMarkdown', () => {
  it('parses headings, paragraphs and lists', () => {
    const b = parseMarkdown('### ภาพรวม\nวิ่ง **3 ครั้ง**\nต่อบรรทัด\n\n- ข้อ 1\n- ข้อ *2*\n\n1. หนึ่ง\n2) สอง');
    expect(b.map((x) => x.t)).toEqual(['h', 'p', 'ul', 'ol']);
    expect(b[1]).toEqual({ t: 'p', c: [{ t: 'text', v: 'วิ่ง ' }, { t: 'strong', c: [{ t: 'text', v: '3 ครั้ง' }] }, { t: 'text', v: ' ต่อบรรทัด' }] });
    expect(b[2]).toEqual({ t: 'ul', items: [[{ t: 'text', v: 'ข้อ 1' }], [{ t: 'text', v: 'ข้อ ' }, { t: 'em', c: [{ t: 'text', v: '2' }] }]] });
    expect(b[3].t === 'ol' && b[3].items.length).toBe(2);
  });

  it('keeps raw HTML as literal text and drops link targets', () => {
    const c = parseInline('<img src=x onerror=alert(1)> ดู [ที่นี่](javascript:alert(1))');
    expect(c).toEqual([{ t: 'text', v: '<img src=x onerror=alert(1)> ดู ' }, { t: 'text', v: 'ที่นี่' }]);
  });

  it('leaves lone asterisks and HR ranges alone', () => {
    expect(parseInline('HR 115*128 และ 2 * 3')).toEqual([{ t: 'text', v: 'HR 115*128 และ 2 * 3' }]);
    expect(parseInline('`rw3x7`')).toEqual([{ t: 'code', v: 'rw3x7' }]);
  });

  it('parses GFM tables, padding short rows to the header width', () => {
    const b = parseMarkdown('| ค่า | 22 พ.ย. | 26 พ.ย. |\n|---|:---:|---:|\n| Cadence | 165 | **178** |\n| L/R | ไม่มีข้อมูล |\n\nหลังตาราง');
    expect(b.map((x) => x.t)).toEqual(['table', 'p']);
    const t = b[0];
    if (t.t !== 'table') throw new Error('not a table');
    expect(t.align).toEqual([null, 'center', 'right']);
    expect(t.head[0]).toEqual([{ t: 'text', v: 'ค่า' }]);
    expect(t.rows[0][2]).toEqual([{ t: 'strong', c: [{ t: 'text', v: '178' }] }]);
    expect(t.rows[1]).toHaveLength(3);
  });

  it('keeps a pipe line without a separator as a paragraph', () => {
    expect(parseMarkdown('| not | a table |').map((x) => x.t)).toEqual(['p']);
  });
});
