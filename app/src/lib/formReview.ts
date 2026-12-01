/**
 * Running-form interpretation: Garmin running-dynamics bands → plain-language verdict, per-metric
 * meaning, what to look at in the 3D runner, and one actionable cue. No DOM, no React; text is
 * localized through i18n at call time.
 */
import i18n from '../i18n';
import type { FormZone, FormZoneColor, FormZoneMetric, FormZones, RunForm } from '../api';

// ── Garmin bands ─────────────────────────────────────────────────────────────

/**
 * Garmin color zone for a raw metric value. For 'balance', pass balance_left (% on the left foot);
 * zones are matched on |balance_left − 50|.
 */
export function zoneOf(zones: FormZones | undefined, metric: FormZoneMetric, value: number | null | undefined): FormZone | null {
  if (value == null || !isFinite(value)) return null;
  const v = metric === 'balance' ? Math.abs(value - 50) : value;
  return zones?.[metric]?.find((z) => (z.min == null || v >= z.min) && (z.max == null || v < z.max)) ?? null;
}

// Balance only has green/orange/red bands, measured as deviation from 50/50.
const isBalanceColor = (c: FormZoneColor): c is 'green' | 'orange' | 'red' => c === 'green' || c === 'orange' || c === 'red';

/** Localized band label (e.g. 'Good', 'Needs work'). */
export const zoneLabel = (metric: FormZoneMetric, zone: FormZone): string =>
  metric === 'balance' && isBalanceColor(zone.color) ? i18n.t(`form.balanceZone.${zone.color}`) : i18n.t(`form.zone.${zone.color}`);

export const fmtBalance = (left: number) => `${left.toFixed(1)}/${(100 - left).toFixed(1)}`;

// ── Review model ─────────────────────────────────────────────────────────────

export type ItemStatus = 'good' | 'neutral' | 'warn' | 'bad';
export type ReviewMetric = 'cadence' | 'stride_cm' | 'gct_ms' | 'vo_cm' | 'vr_pct' | 'balance_left';
/** What a review row points at in the 3D scene. */
export type FormFocus = 'cadence' | 'stride' | 'gct' | 'vo' | 'vr' | 'balance';

export interface FormDelta {
  /** 'changed' = moved, but the metric has no better direction (stride). */
  dir: 'better' | 'worse' | 'same' | 'changed';
  text: string;
  prev: number;
  prevText: string;
}

export interface ReviewItem {
  metric: ReviewMetric;
  focus: FormFocus;
  label: string;
  value: number;
  valueText: string;
  status: ItemStatus;
  zone: FormZone | null;
  /** Localized band label, null when the metric has no Garmin band. */
  zoneText: string | null;
  meaning: string;
  /** What this metric looks like in the 3D animation. */
  see: string;
  /** Actionable cue, or noAction(). */
  cue: string;
  actionable: boolean;
  /** Warn/bad band caused by slow base pace (short stride), not by form. */
  explained: boolean;
  delta: FormDelta | null;
}

export type VerdictLevel = 'good' | 'ok' | 'work';
export interface FormVerdict { level: VerdictLevel; title: string; summary: string }
export interface FormReview { verdict: FormVerdict; items: ReviewItem[] }

/** Cue text for a metric that needs no change. */
export const noAction = (): string => i18n.t('form.cue.none');
/** Below this cadence, cue quicker shorter steps. */
export const CADENCE_CUE_BELOW = 170;
/** Steps shorter than this are typical of an easy/base pace. */
export const SHORT_STRIDE_CM = 68;
/** |balance_left − 50| above this is uneven (Garmin's green band edge). */
export const BALANCE_TOLERANCE = 0.75;

export type CueKey = 'cadence' | 'gct' | 'vo' | 'vrPace';
/** Localized standard cue. */
export const cueText = (k: CueKey): string => i18n.t(`form.cue.${k}`);

const BAND_STATUS: Record<FormZoneColor, ItemStatus> = {
  purple: 'good',
  blue: 'good',
  green: 'neutral',
  orange: 'warn',
  red: 'bad',
};

interface Def {
  metric: ReviewMetric;
  focus: FormFocus;
  digits: number;
  fmt: (v: number) => string;
  better: 'up' | 'down' | 'center' | null;
}

const DEFS: Def[] = [
  { metric: 'cadence', focus: 'cadence', digits: 0, fmt: (v) => `${Math.round(v)} spm`, better: 'up' },
  { metric: 'stride_cm', focus: 'stride', digits: 0, fmt: (v) => `${Math.round(v)} cm`, better: null },
  { metric: 'gct_ms', focus: 'gct', digits: 0, fmt: (v) => `${Math.round(v)} ms`, better: 'down' },
  { metric: 'vo_cm', focus: 'vo', digits: 1, fmt: (v) => `${v.toFixed(1)} cm`, better: 'down' },
  { metric: 'vr_pct', focus: 'vr', digits: 1, fmt: (v) => `${v.toFixed(1)}%`, better: 'down' },
  { metric: 'balance_left', focus: 'balance', digits: 1, fmt: fmtBalance, better: 'center' },
];

const ZONE_METRIC: Partial<Record<ReviewMetric, FormZoneMetric>> = {
  cadence: 'cadence', gct_ms: 'gct_ms', vo_cm: 'vo_cm', vr_pct: 'vr_pct', balance_left: 'balance',
};

const labelOf = (m: ReviewMetric): string => i18n.t(`form.review.label.${m}`);

const isIssue = (s: ItemStatus) => s === 'warn' || s === 'bad';

/** Side whose foot stays on the ground longer, or null when within tolerance. */
export function longerStanceSide(balanceLeft: number | null | undefined): 'left' | 'right' | null {
  if (balanceLeft == null || Math.abs(balanceLeft - 50) <= BALANCE_TOLERANCE) return null;
  return balanceLeft > 50 ? 'left' : 'right';
}

/** Localized side name ('ซ้าย' / 'left'). */
export const sideText = (side: 'left' | 'right'): string => i18n.t(`form.side.${side}`);

function deltaOf(def: Def, cur: number, prev: number | null | undefined): FormDelta | null {
  if (prev == null || !isFinite(prev)) return null;
  const k = 10 ** def.digits;
  const shown = Math.round(cur * k) / k - Math.round(prev * k) / k;
  const base = { prev, prevText: def.fmt(prev) };
  let better: boolean | null = null;
  if (def.better === 'up') better = shown > 0;
  else if (def.better === 'down') better = shown < 0;
  else if (def.better === 'center') {
    const a = Math.abs(cur - 50), b = Math.abs(prev - 50);
    if (Math.abs(a - b) >= 0.5 / k) better = a < b;
    else return { ...base, dir: 'same', text: i18n.t('form.delta.same') };
  }
  if (Math.abs(shown) < 0.5 / k) return { ...base, dir: 'same', text: i18n.t('form.delta.same') };
  if (better == null) return { ...base, dir: 'changed', text: i18n.t(shown > 0 ? 'form.delta.longer' : 'form.delta.shorter') };
  return { ...base, dir: better ? 'better' : 'worse', text: i18n.t(better ? 'form.delta.better' : 'form.delta.worse') };
}

const joinList = (xs: string[]) =>
  xs.length <= 1 ? xs.join('') : i18n.t('form.verdict.join', { head: xs.slice(0, -1).join(', '), last: xs[xs.length - 1] });

/** Band tier of a status, for the good/neutral/bad meaning texts. */
const tier = (s: ItemStatus): 'good' | 'neutral' | 'bad' => (s === 'good' ? 'good' : s === 'neutral' ? 'neutral' : 'bad');

/**
 * Review one run's form against Garmin bands. `prev` is the previous chest-strap run; pass it only when
 * the reviewed run also used a chest strap (GCT/VO/VR/balance are not comparable otherwise).
 */
export function reviewForm(form: RunForm, zones: FormZones | undefined, prev?: RunForm | null): FormReview {
  const base = new Map<ReviewMetric, { def: Def; value: number; zone: FormZone | null; status: ItemStatus }>();
  for (const def of DEFS) {
    const value = form[def.metric];
    if (value == null || !isFinite(value)) continue;
    const zm = ZONE_METRIC[def.metric];
    const zone = zm ? zoneOf(zones, zm, value) : null;
    let status: ItemStatus = zone ? BAND_STATUS[zone.color] : 'neutral';
    if (def.metric === 'balance_left') {
      // Balance bands are green/orange/red only: green (within ±0.75) is the best band, i.e. good.
      const off = Math.abs(value - 50) > BALANCE_TOLERANCE;
      status = zone ? (zone.color === 'green' ? 'good' : BAND_STATUS[zone.color]) : off ? 'warn' : 'good';
    }
    base.set(def.metric, { def, value, zone, status });
  }

  const voGood = base.get('vo_cm')?.status === 'good';
  const stride = form.stride_cm;
  const items: ReviewItem[] = [];

  for (const [metric, { def, value, zone, status }] of base) {
    const zm = ZONE_METRIC[metric];
    let meaning: string;
    let see: string;
    let cue: string = noAction();
    let actionable = false;
    let explained = false;

    switch (metric) {
      case 'cadence':
        meaning = i18n.t(`form.meaning.cadence.${tier(status)}`);
        see = i18n.t('form.see.cadence');
        if (value < CADENCE_CUE_BELOW) { cue = cueText('cadence'); actionable = true; }
        break;
      case 'stride_cm':
        meaning = i18n.t('form.meaning.stride');
        see = i18n.t('form.see.stride');
        break;
      case 'gct_ms':
        meaning = i18n.t(`form.meaning.gct.${tier(status)}`);
        see = i18n.t('form.see.gct');
        if (isIssue(status)) { cue = cueText('gct'); actionable = true; }
        break;
      case 'vo_cm':
        meaning = i18n.t(`form.meaning.vo.${tier(status)}`);
        see = i18n.t('form.see.vo');
        if (isIssue(status)) { cue = cueText('vo'); actionable = true; }
        break;
      case 'vr_pct':
        see = i18n.t('form.see.vr');
        if (isIssue(status) && voGood && stride != null && stride < SHORT_STRIDE_CM) {
          explained = true;
          meaning = i18n.t('form.meaning.vr.explained');
          cue = cueText('vrPace');
        } else {
          meaning = i18n.t(`form.meaning.vr.${tier(status)}`);
          if (isIssue(status)) { cue = cueText('vo'); actionable = true; }
        }
        break;
      case 'balance_left': {
        const side = longerStanceSide(value);
        if (side && isIssue(status)) {
          const s = sideText(side);
          meaning = i18n.t('form.meaning.balance.side', { side: s });
          see = i18n.t('form.see.balanceSide', { side: s });
          cue = i18n.t('form.cue.balance', { side: s });
          actionable = true;
        } else {
          meaning = i18n.t('form.meaning.balance.even');
          see = i18n.t('form.see.balanceEven');
        }
        break;
      }
    }

    items.push({
      metric, focus: def.focus, label: labelOf(metric), value, valueText: def.fmt(value),
      status, zone, zoneText: zone && zm ? zoneLabel(zm, zone) : null,
      meaning, see, cue, actionable, explained,
      delta: prev ? deltaOf(def, value, prev[metric]) : null,
    });
  }

  return { verdict: verdictOf(items), items };
}

function verdictOf(items: ReviewItem[]): FormVerdict {
  const issues = items
    .filter((i) => isIssue(i.status) && !i.explained)
    .sort((a, b) => (a.status === b.status ? 0 : a.status === 'bad' ? -1 : 1));

  if (issues.length === 0) {
    const strengths = items.filter((i) => i.status === 'good').map((i) => i.label);
    const paceVr = items.some((i) => i.explained);
    const tip = items.find((i) => i.actionable);
    const head = strengths.length ? i18n.t('form.verdict.strengths', { list: joinList(strengths) }) : i18n.t('form.verdict.allInRange');
    const why = paceVr ? i18n.t('form.verdict.paceVr') : '';
    const tail = tip ? i18n.t('form.verdict.tip', { cue: tip.cue }) : i18n.t('form.verdict.keep');
    return { level: 'good', title: i18n.t('form.verdict.title.good'), summary: `${head}${why}${tail}` };
  }
  if (issues.length === 1 && issues[0].actionable) {
    const i = issues[0];
    return { level: 'ok', title: i18n.t('form.verdict.title.ok'), summary: i18n.t('form.verdict.one', { label: i.label, cue: i.cue }) };
  }
  const first = issues.find((i) => i.actionable) ?? issues[0];
  return {
    level: 'work',
    title: i18n.t('form.verdict.title.work'),
    summary: i18n.t('form.verdict.many', { n: issues.length, list: joinList(issues.map((i) => i.label)), label: first.label, cue: first.cue }),
  };
}

// ── Reference runner ─────────────────────────────────────────────────────────

/** Garmin 'blue' band (70–95%) targets; stride stays the user's own so pace is comparable. */
export const REFERENCE_FORM = { cadence: 180, gct_ms: 240, vo_cm: 7.0, vr_pct: 7.0, balance_left: 50 } as const;

export function referenceForm(form: RunForm): RunForm {
  return { ...REFERENCE_FORM, stride_cm: form.stride_cm, power_w: null };
}
