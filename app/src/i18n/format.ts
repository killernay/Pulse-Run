/**
 * Locale-aware formatting for the current UI language. Every helper reads the language at call
 * time, so call them during render (components re-render on language change through
 * `useTranslation`/`useLang`); memoized values must list the language in their deps.
 *
 * Thai uses `th-TH` (Buddhist era, e.g. `26 พ.ย. 69`); English uses `en-GB` (`26 Nov 2026`).
 */
import i18n, { currentLang, type Lang } from './index';

const LOCALE: Record<Lang, string> = { th: 'th-TH', en: 'en-GB' };

/** BCP 47 locale for `Intl` / `toLocale*` calls. */
export const locale = (): string => LOCALE[currentLang()];

const cache = new Map<string, Intl.DateTimeFormat | Intl.NumberFormat | Intl.RelativeTimeFormat>();
function memo<T extends Intl.DateTimeFormat | Intl.NumberFormat | Intl.RelativeTimeFormat>(kind: string, opts: object, make: (loc: string) => T): T {
  const loc = locale();
  const key = `${kind}|${loc}|${JSON.stringify(opts)}`;
  let f = cache.get(key) as T | undefined;
  if (!f) {
    f = make(loc);
    cache.set(key, f);
  }
  return f;
}
const dtf = (o: Intl.DateTimeFormatOptions) => memo('d', o, (l) => new Intl.DateTimeFormat(l, o));
const nf = (o: Intl.NumberFormatOptions) => memo('n', o, (l) => new Intl.NumberFormat(l, o));

export const pad2 = (n: number) => String(n).padStart(2, '0');

/**
 * `YYYY-MM-DD` → local midnight; full ISO date-times parse as given. `null` for anything else.
 * (Bare dates must not go through `new Date('YYYY-MM-DD')`, which is UTC midnight.)
 */
export function toDate(v: string | Date | null | undefined): Date | null {
  if (v == null) return null;
  if (v instanceof Date) return isNaN(v.getTime()) ? null : v;
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(v);
  const d = m ? new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])) : new Date(v);
  return isNaN(d.getTime()) ? null : d;
}

const DASH = '—';

/** `26 พ.ย. 69` / `26 Nov 2026`. */
export function fmtDate(v: string | Date | null | undefined): string {
  const d = toDate(v);
  if (!d) return typeof v === 'string' && v ? v : DASH;
  return dtf({ day: 'numeric', month: 'short', year: currentLang() === 'th' ? '2-digit' : 'numeric' }).format(d);
}

/** `26 พ.ย.` / `26 Nov`. */
export function fmtDayMonth(v: string | Date | null | undefined): string {
  const d = toDate(v);
  if (!d) return typeof v === 'string' && v ? v : DASH;
  return dtf({ day: 'numeric', month: 'short' }).format(d);
}

/** `พฤ.` / `Thu` (or the long form). */
export function fmtWeekday(v: string | Date | null | undefined, width: 'short' | 'long' = 'short'): string {
  const d = toDate(v);
  if (!d) return '';
  return dtf({ weekday: width }).format(d);
}

/** `พฤ. 26 พ.ย.` / `Thu 26 Nov`. */
export function fmtWeekdayDayMonth(v: string | Date | null | undefined): string {
  const d = toDate(v);
  if (!d) return typeof v === 'string' && v ? v : DASH;
  return dtf({ weekday: 'short', day: 'numeric', month: 'short' }).format(d);
}

/** `พ.ย. 69` / `Nov 2026`. */
export function fmtMonthYear(v: string | Date | null | undefined): string {
  const d = toDate(v);
  if (!d) return typeof v === 'string' && v ? v : DASH;
  return dtf({ month: 'short', year: currentLang() === 'th' ? '2-digit' : 'numeric' }).format(d);
}

/** Date and time without year: `26 พ.ย. 08:00` / `26 Nov, 08:00`. */
export function fmtStamp(v: string | Date | null | undefined): string {
  const d = toDate(v);
  if (!d) return typeof v === 'string' && v ? v : DASH;
  return dtf({ day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit', hour12: false }).format(d);
}

/** Date and time with year: `26 พ.ย. 69 08:00` / `26 Nov 2026, 08:00`. */
export function fmtDateTime(v: string | Date | null | undefined): string {
  const d = toDate(v);
  if (!d) return typeof v === 'string' && v ? v : DASH;
  return dtf({
    day: 'numeric',
    month: 'short',
    year: currentLang() === 'th' ? '2-digit' : 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(d);
}

/** `08:00`. */
export function fmtTime(v: string | Date | null | undefined): string {
  const d = toDate(v);
  if (!d) return DASH;
  return dtf({ hour: '2-digit', minute: '2-digit', hour12: false }).format(d);
}

/** `5 นาทีที่แล้ว` / `5 minutes ago`; empty for an unparsable time. */
export function fmtTimeAgo(v: string | Date | null | undefined, now = Date.now()): string {
  const d = toDate(v);
  if (!d) return '';
  const mins = Math.round((now - d.getTime()) / 60000);
  if (mins < 1) return i18n.t('common.time.justNow');
  const rtf = memo('r', {}, (l) => new Intl.RelativeTimeFormat(l, { numeric: 'always', style: 'long' }));
  if (mins < 60) return rtf.format(-mins, 'minute');
  const h = Math.floor(mins / 60);
  if (h < 24) return rtf.format(-h, 'hour');
  return rtf.format(-Math.floor(h / 24), 'day');
}

/** Grouped number with fixed digits; `—` for null/NaN. */
export function fmtNum(v: number | null | undefined, digits = 0): string {
  if (v == null || !isFinite(v)) return DASH;
  return nf({ minimumFractionDigits: digits, maximumFractionDigits: digits }).format(v);
}

/** Grouped number keeping up to `maxDigits` decimals (`1,240`, `20.8`). */
export function fmtNumMax(v: number | null | undefined, maxDigits = 1): string {
  if (v == null || !isFinite(v)) return DASH;
  return nf({ maximumFractionDigits: maxDigits }).format(v);
}

/** `m:ss` from seconds (no unit); `—` when missing. */
export function fmtPace(sec: number | null | undefined): string {
  if (sec == null || !isFinite(sec) || sec <= 0) return DASH;
  const s = Math.round(sec);
  return `${Math.floor(s / 60)}:${pad2(s % 60)}`;
}

/** `8:30/กม.` / `8:30/km`. */
export function fmtPaceUnit(sec: number | null | undefined): string {
  const p = fmtPace(sec);
  return p === DASH ? p : `${p}${unit('perKm')}`;
}

/** `m:ss` from minutes. */
export function fmtMinSec(minutes: number): string {
  const s = Math.round(minutes * 60);
  return `${Math.floor(s / 60)}:${pad2(s % 60)}`;
}

/** `45 นาที` / `45 min`; from an hour up `1:05 ชม.` / `1:05 h`. */
export function fmtDuration(minutes: number | null | undefined): string {
  if (minutes == null || !isFinite(minutes)) return DASH;
  const m = Math.round(minutes);
  return m >= 60 ? `${Math.floor(m / 60)}:${pad2(m % 60)} ${unit('h')}` : `${m} ${unit('min')}`;
}

/** `7.5 ชม.` / `7.5 h`. */
export function fmtHours(h: number | null | undefined, digits = 1): string {
  if (h == null || !isFinite(h)) return DASH;
  return `${fmtNum(h, digits)} ${unit('h')}`;
}

/** Workout step length in seconds: `5′`, `3′30″`. */
export function fmtSeconds(s: number): string {
  return s % 60 === 0 ? `${s / 60}′` : `${Math.floor(s / 60)}′${pad2(s % 60)}″`;
}

export type Unit = 'perKm' | 'km' | 'kmh' | 'h' | 'min' | 'spm' | 'bpm' | 'ms' | 'cm' | 'days' | 'kg' | 'steps';

/** Localized unit label (`common.units.*`): `/กม.` vs `/km`, `ครั้ง/นาที` vs `spm`, `ชม.` vs `h`. */
export function unit(u: Unit): string {
  return i18n.t(`common.units.${u}`);
}
