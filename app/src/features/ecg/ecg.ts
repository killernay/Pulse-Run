/** ECG strip geometry on standard paper (25 mm/s, 10 mm/mV) and Apple's classification styling. */

export const MM_PER_S = 25;
export const MM_PER_MV = 10;
/** Seconds drawn on one row; a 30 s Apple Watch recording is three rows. */
export const ROW_SECONDS = 10;
/** Row height: ±2 mV around the baseline. */
export const ROW_MM = 40;
/** Left margin of every row, holding the 1 mV calibration pulse. */
export const LEAD_MM = 10;
export const ROW_WIDTH_MM = ROW_SECONDS * MM_PER_S;
export const STRIP_WIDTH_MM = LEAD_MM + ROW_WIDTH_MM;

/** Calibration pulse: 1 mV tall (10 mm), 0.2 s wide (5 mm), flat lead-in and lead-out. */
const CAL_IN_MM = 2;
const CAL_WIDTH_MM = 5;

export type EcgGroup = 'af' | 'sinus' | 'other';

export function ecgGroup(classification: string): EcgGroup {
  const c = classification.toLowerCase();
  if (c.includes('sinus')) return 'sinus';
  if (c.includes('atrial fibrillation') || c === 'af') return 'af';
  return 'other';
}

/** Identity of a recording across sources: the same second on an Apple Watch and a Garmin is two recordings. */
export function ecgId(source: string, recordedAt: string): string {
  return `${source}|${recordedAt}`;
}

/** Where a recording came from, for the badge: "Apple Watch", or the Garmin watch model ("Garmin" when unknown). */
export function ecgSourceLabel(source: string, device: string | null): string {
  if (source === 'garmin') return device?.trim() || 'Garmin';
  if (source === 'apple') return 'Apple Watch';
  return source;
}

/** The device's classification as a short label and a status color (Today's ECG tile and the ECG list). */
export function ecgStyle(classification: string): { short: string; color: string } {
  const g = ecgGroup(classification);
  if (g === 'sinus') return { short: 'Sinus', color: 'var(--good)' };
  if (g === 'af') return { short: 'AF', color: 'var(--bad)' };
  return { short: classification, color: 'var(--warn)' };
}

/** Millivolts in one unit of the file's `Unit` line; null for a unit this viewer does not know. */
export function millivoltsPerUnit(unit: string): number | null {
  switch (unit.trim().replace('μ', 'µ')) {
    case 'µV':
    case 'uV':
      return 0.001;
    case 'mV':
      return 1;
    case 'V':
      return 1000;
    default:
      return null;
  }
}

export interface Strip {
  rows: number;
  seconds: number;
  /** Total height in mm (`rows × ROW_MM`). */
  heightMm: number;
  /** One SVG path per row, in mm, starting at `LEAD_MM`. */
  traces: string[];
  /** Calibration pulse path per row. */
  calibration: string[];
  /** Y of each row's baseline, mm. */
  baselines: number[];
}

const mm = (n: number) => n.toFixed(2);

/** Lays `samples` out on paper; null when the unit or sample rate cannot be used. */
export function buildStrip(samples: readonly number[], rateHz: number, unit: string): Strip | null {
  const mvPer = millivoltsPerUnit(unit);
  if (mvPer == null || !(rateHz > 0) || samples.length === 0) return null;
  const perRow = Math.round(ROW_SECONDS * rateHz);
  const rows = Math.ceil(samples.length / perRow);
  const mmPerSample = MM_PER_S / rateHz;
  const k = mvPer * MM_PER_MV;
  const traces: string[] = [];
  const calibration: string[] = [];
  const baselines: number[] = [];
  for (let r = 0; r < rows; r++) {
    const y0 = r * ROW_MM + ROW_MM / 2;
    baselines.push(y0);
    const start = r * perRow;
    const end = Math.min(start + perRow, samples.length);
    const pts: string[] = [];
    for (let i = start; i < end; i++) {
      pts.push(`${mm(LEAD_MM + (i - start) * mmPerSample)},${mm(y0 - samples[i] * k)}`);
    }
    traces.push(`M${pts.join(' ')}`);
    calibration.push(
      `M0,${mm(y0)} H${CAL_IN_MM} V${mm(y0 - MM_PER_MV)} H${CAL_IN_MM + CAL_WIDTH_MM} V${mm(y0)} H${LEAD_MM}`,
    );
  }
  return { rows, seconds: samples.length / rateHz, heightMm: rows * ROW_MM, traces, calibration, baselines };
}

/** Grid lines for a `widthMm × heightMm` sheet: 1 mm squares (minor) and every 5 mm (major). */
export function gridPaths(widthMm: number, heightMm: number): { minor: string; major: string } {
  const minor: string[] = [];
  const major: string[] = [];
  for (let x = 0; x <= widthMm; x++) (x % 5 === 0 ? major : minor).push(`M${x},0V${heightMm}`);
  for (let y = 0; y <= heightMm; y++) (y % 5 === 0 ? major : minor).push(`M0,${y}H${widthMm}`);
  return { minor: minor.join(''), major: major.join('') };
}
