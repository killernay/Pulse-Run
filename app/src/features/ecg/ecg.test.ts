import { describe, expect, it } from 'vitest';
import { LEAD_MM, MM_PER_S, ROW_MM, buildStrip, ecgGroup, ecgId, ecgSourceLabel, ecgStyle, gridPaths, millivoltsPerUnit } from './ecg';

describe('ecg paper geometry', () => {
  it('maps units to millivolts', () => {
    expect(millivoltsPerUnit('µV')).toBe(0.001);
    expect(millivoltsPerUnit('μV')).toBe(0.001); // Greek mu
    expect(millivoltsPerUnit('mV')).toBe(1);
    expect(millivoltsPerUnit('furlong')).toBeNull();
  });

  it('draws 30 s at 512 Hz as three 10 s rows at 25 mm/s and 10 mm/mV', () => {
    const rate = 512;
    const samples = Array.from({ length: 30 * rate }, (_, i) => (i === 0 ? 1000 : i === 1 ? -500 : 0));
    const s = buildStrip(samples, rate, 'µV')!;
    expect(s.rows).toBe(3);
    expect(s.seconds).toBe(30);
    expect(s.heightMm).toBe(3 * ROW_MM);
    // 1000 µV = 1 mV = 10 mm above the first baseline (y = 20), at x = LEAD_MM.
    expect(s.traces[0].startsWith(`M${LEAD_MM.toFixed(2)},10.00 `)).toBe(true);
    // the second sample is 0.5 mV below it, one sample (25 / 512 mm) later.
    expect(s.traces[0].split(' ')[1]).toBe(`${(LEAD_MM + MM_PER_S / rate).toFixed(2)},25.00`);
    // each row has 10 s × 512 points; the second row's baseline is one row lower.
    expect(s.traces[1].split(' ')).toHaveLength(5120);
    expect(s.baselines).toEqual([20, 60, 100]);
  });

  it('keeps a short last row and rejects unusable input', () => {
    expect(buildStrip(new Array(5120 + 100).fill(0), 512, 'µV')!.rows).toBe(2);
    expect(buildStrip([], 512, 'µV')).toBeNull();
    expect(buildStrip([1], 0, 'µV')).toBeNull();
    expect(buildStrip([1], 512, 'furlong')).toBeNull();
  });

  it('puts a major line every 5 mm', () => {
    const g = gridPaths(10, 5);
    expect(g.major).toBe('M0,0V5M5,0V5M10,0V5M0,0H10M0,5H10');
    expect(g.minor.split('M').filter(Boolean)).toHaveLength(8 + 4);
  });

  it('groups Apple classifications', () => {
    expect(ecgGroup('Sinus Rhythm')).toBe('sinus');
    expect(ecgGroup('Atrial Fibrillation')).toBe('af');
    expect(ecgGroup('Inconclusive')).toBe('other');
    expect(ecgStyle('Atrial Fibrillation')).toEqual({ short: 'AF', color: 'var(--bad)' });
    expect(ecgStyle('Heart Rate Over 120').color).toBe('var(--warn)');
  });
});

describe('ecg sources', () => {
  it('keeps the same second on two devices apart', () => {
    expect(ecgId('apple', '2026-12-17T13:15:03')).not.toBe(ecgId('garmin', '2026-12-17T13:15:03'));
  });

  it('labels the badge with the watch', () => {
    expect(ecgSourceLabel('apple', 'Watch7,9')).toBe('Apple Watch');
    expect(ecgSourceLabel('garmin', 'fenix 9 Pro - 51 mm')).toBe('fenix 9 Pro - 51 mm');
    expect(ecgSourceLabel('garmin', null)).toBe('Garmin');
    expect(ecgSourceLabel('garmin', '  ')).toBe('Garmin');
  });
});
