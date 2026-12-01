import { Suspense, lazy, useState } from 'react';
import { ArrowDown, ArrowUp, Minus, PersonStanding } from 'lucide-react';
import type {
  ExerciseDashboard, ExerciseWorkout, FormTrendPoint, FormZone, FormZoneColor, FormZoneMetric, RunForm,
} from '../../api';
import { PlotlyChart } from '../PlotlyChart';
import { THEMES, type ThemeName, type ThemeTokens } from '../../theme/tokens';
import { useCountUp } from '../../hooks/useCountUp';
import { useTranslation } from 'react-i18next';
import { fmtBalance, reviewForm, zoneLabel, zoneOf, type FormFocus } from '../../lib/formReview';
import { FormReviewPanel } from './FormReviewPanel';
import { vars, Empty, CountUp, CardHeader } from './shared';
import { fmtDate, fmtPace } from '../../i18n/format';
import i18n from '../../i18n';

// three.js lives in its own lazy chunk.
const RunnerForm3D = lazy(() => import('./three/RunnerForm3D'));

type FormZones = ExerciseDashboard['form_zones'];

// ── Zones ────────────────────────────────────────────────────────────────────

type Quality = 'good' | 'average' | 'warn' | 'bad';

/** Garmin form band → Pulse Run state (MASTER): purple/blue good, green average, orange fair, red poor. */
const ZONE_QUALITY: Record<FormZoneColor, Quality> = {
  purple: 'good',
  blue: 'good',
  green: 'average',
  orange: 'warn',
  red: 'bad',
};

const QUALITY_VAR: Record<Quality, string> = {
  good: 'var(--good)',
  average: 'var(--data-neutral)',
  warn: 'var(--warn)',
  bad: 'var(--bad)',
};

/** CSS colour for a Garmin band (DOM). */
const zoneVar = (color: FormZoneColor) => QUALITY_VAR[ZONE_QUALITY[color]];

/** Theme colour for a Garmin band (Plotly). */
function zoneColor(t: ThemeTokens, color: FormZoneColor): string {
  const q = ZONE_QUALITY[color];
  return q === 'average' ? t.dataNeutral : t[q];
}

const sortedZones = (zones: FormZones | undefined, metric: FormZoneMetric) =>
  [...(zones?.[metric] ?? [])].sort((a, b) => (a.min ?? -Infinity) - (b.min ?? -Infinity));

/** Zone-colored dot + formatted value (lap table cells). */
export function ZoneValue({ zones, metric, value, text }: {
  zones: FormZones | undefined; metric: FormZoneMetric; value: number; text: string;
}) {
  const zone = zoneOf(zones, metric, value);
  return (
    <span className="ex-zval" title={zone ? `${zoneLabel(metric, zone)} · ${zone.label}` : undefined}>
      {zone && <span className="ex-zdot" style={vars({ '--dot': zoneVar(zone.color) })} aria-hidden />}
      {text}
    </span>
  );
}

// ── Metric definitions ───────────────────────────────────────────────────────

interface MetricDef {
  key: keyof RunForm;
  unit: string;
  digits: number;
  zone?: FormZoneMetric;
  /** Which direction is an improvement; null = neutral (context-dependent). */
  better: 'up' | 'down' | 'center' | null;
  /** Only comparable when both runs used a chest strap. */
  needsStrap: boolean;
}

/** Localized metric name / hint, read at render time. */
const labelOf = (def: MetricDef) => i18n.t(`form.metric.${def.key}.label`);
const hintOf = (def: MetricDef) => i18n.t(`form.metric.${def.key}.hint`);

const METRICS: MetricDef[] = [
  { key: 'cadence', unit: 'spm', digits: 0, zone: 'cadence', better: 'up', needsStrap: false },
  { key: 'stride_cm', unit: 'cm', digits: 0, better: null, needsStrap: false },
  { key: 'gct_ms', unit: 'ms', digits: 0, zone: 'gct_ms', better: 'down', needsStrap: true },
  { key: 'vo_cm', unit: 'cm', digits: 1, zone: 'vo_cm', better: 'down', needsStrap: true },
  { key: 'vr_pct', unit: '%', digits: 1, zone: 'vr_pct', better: 'down', needsStrap: true },
  { key: 'balance_left', unit: '', digits: 1, zone: 'balance', better: 'center', needsStrap: true },
  { key: 'power_w', unit: 'W', digits: 0, better: null, needsStrap: false },
];

// Trend small multiples: cadence, stride, VO, VR, GCT; balance is appended when any run has it.
const TREND_METRICS = (['cadence', 'stride_cm', 'vo_cm', 'vr_pct', 'gct_ms'] as const).map((k) => METRICS.find((m) => m.key === k)!);
const BALANCE_METRIC = METRICS.find((m) => m.key === 'balance_left')!;

const fmtValue = (def: MetricDef, v: number) => (def.key === 'balance_left' ? fmtBalance(v) : v.toFixed(def.digits));

// ── Zone gauge ───────────────────────────────────────────────────────────────

interface Seg { color: FormZoneColor; label: string; lo: number | null; hi: number | null }

/** Gauge segments, low → high. Balance is mirrored around 50/50 on the axis (50 − balance_left). */
function gaugeSegments(zones: FormZones | undefined, metric: FormZoneMetric): Seg[] {
  const list = sortedZones(zones, metric);
  const seg = (z: FormZone, lo: number | null, hi: number | null): Seg => ({ color: z.color, label: zoneLabel(metric, z), lo, hi });
  if (metric !== 'balance') return list.map((z) => seg(z, z.min, z.max));
  if (list.length === 0) return [];
  const [inner, ...outer] = list;
  const center = seg(inner, inner.max == null ? null : -inner.max, inner.max);
  const left = [...outer].reverse().map((z) => seg(z, z.max == null ? null : -z.max, z.min == null ? null : -z.min));
  const right = outer.map((z) => seg(z, z.min, z.max));
  return [...left, center, ...right];
}

/** Marker position (0–100%) with equal-width segments. */
function gaugePos(segs: Seg[], v: number): number {
  const n = segs.length;
  const width = (s: Seg | undefined) => (s && s.lo != null && s.hi != null ? s.hi - s.lo : null);
  let i = segs.findIndex((s) => (s.lo == null || v >= s.lo) && (s.hi == null || v < s.hi));
  if (i < 0) {
    // Value in a gap between bands: snap to the nearest band.
    const dist = (s: Seg) => Math.min(s.lo == null ? Infinity : Math.abs(v - s.lo), s.hi == null ? Infinity : Math.abs(v - s.hi));
    i = segs.reduce((best, s, k) => (dist(s) < dist(segs[best]) ? k : best), 0);
  }
  const s = segs[i];
  const span = width(s) ?? width(segs[i + 1]) ?? width(segs[i - 1]) ?? Math.max(Math.abs(v) * 0.1, 1);
  let frac = 0.5;
  if (s.lo != null || s.hi != null) {
    const lo = s.lo ?? (s.hi as number) - span;
    const hi = s.hi ?? lo + span;
    frac = (v - lo) / (hi - lo);
  }
  return ((i + Math.min(0.95, Math.max(0.05, frac))) / n) * 100;
}

function ZoneGauge({ metric, zones, value, index }: { metric: FormZoneMetric; zones: FormZones | undefined; value: number; index: number }) {
  const { t } = useTranslation();
  const segs = gaugeSegments(zones, metric);
  if (segs.length === 0) return null;
  // Balance axis is 50 − balance_left so a left-heavy stride sits on the left half.
  const pos = gaugePos(segs, metric === 'balance' ? 50 - value : value);
  return (
    <div>
      <div className="ex-fg" role="img" aria-label={t('form.gauge.aria', { pct: Math.round(pos) })}>
        {segs.map((s, k) => (
          <span key={k} className="ex-fg-seg" style={vars({ '--seg': zoneVar(s.color) })} title={s.label} />
        ))}
        <span className="ex-fg-mk" style={vars({ '--x': `${pos.toFixed(1)}%`, '--i': index })} />
      </div>
      <div className="ex-fg-ends">
        {metric === 'balance' ? (
          <><span>{t('form.gauge.leanLeft')}</span><span>50/50</span><span>{t('form.gauge.leanRight')}</span></>
        ) : (
          <><span>{t('form.gauge.low')}</span><span>{t('form.gauge.high')}</span></>
        )}
      </div>
    </div>
  );
}

// ── Tiles ────────────────────────────────────────────────────────────────────

function BalanceCount({ value }: { value: number }) {
  const v = useCountUp(value);
  return <>{v == null ? '—' : fmtBalance(v)}</>;
}

function Delta({ def, cur, prev }: { def: MetricDef; cur: number | null; prev: FormTrendPoint | null }) {
  const { t } = useTranslation();
  const pv = prev?.[def.key];
  if (cur == null || prev == null || pv == null) {
    return <span className="ex-delta" title={t('form.tile.noPrev')}>—</span>;
  }
  const diff = cur - pv;
  const shown = Number(diff.toFixed(def.digits));
  const title = t('form.tile.vs', { name: prev.name, date: fmtDate(prev.date), value: `${fmtValue(def, pv)}${def.unit ? ` ${def.unit}` : ''}` });
  if (shown === 0) {
    return <span className="ex-delta" title={title}><Minus size={12} />{t('form.delta.same')}</span>;
  }
  let good: boolean | null = null;
  if (def.better === 'up') good = diff > 0;
  else if (def.better === 'down') good = diff < 0;
  else if (def.better === 'center') good = Math.abs(cur - 50) < Math.abs(pv - 50);
  const color = good == null ? 'var(--text-muted)' : good ? 'var(--good)' : 'var(--bad)';
  return (
    <span className="ex-delta" style={{ color }} title={title}>
      {diff > 0 ? <ArrowUp size={12} /> : <ArrowDown size={12} />}
      {shown > 0 ? '+' : '−'}{Math.abs(shown).toFixed(def.digits)}
    </span>
  );
}

function FormTile({ def, value, zones, prev, index }: {
  def: MetricDef; value: number | null; zones: FormZones | undefined; prev: FormTrendPoint | null; index: number;
}) {
  const { t } = useTranslation();
  const zone = def.zone ? zoneOf(zones, def.zone, value) : null;
  const color = zone ? zoneVar(zone.color) : 'var(--data-neutral)';
  return (
    <div className="ex-tile ex-ftile" style={vars({ '--tile-color': color })}>
      <div className="ex-ftile-top">
        <span className="ex-tile-head">{labelOf(def)}</span>
        <Delta def={def} cur={value} prev={prev} />
      </div>
      <div className="ex-tile-val num">
        <span>{value != null && def.key === 'balance_left' ? <BalanceCount value={value} /> : <CountUp value={value} digits={def.digits} />}</span>
        {value != null && def.unit && <span className="ex-tile-unit">{def.unit}</span>}
      </div>
      {zone && def.zone && (
        <span className="chip ex-zchip" style={vars({ '--z': color })} title={zone.label}>
          {zoneLabel(def.zone, zone)}
        </span>
      )}
      {value != null && def.zone && <ZoneGauge metric={def.zone} zones={zones} value={value} index={index} />}
      <p className="ex-ftile-hint">
        {value == null && def.key === 'balance_left' ? t('form.tile.needsStrap') : hintOf(def)}
      </p>
    </div>
  );
}

// ── Trend small multiples ────────────────────────────────────────────────────

function FormTrendChart({ def, points, zones, currentId, theme }: {
  def: MetricDef; points: FormTrendPoint[]; zones: FormZones | undefined; currentId: string | null; theme: ThemeName;
}) {
  const { t: tr } = useTranslation();
  const t = THEMES[theme];
  const label = labelOf(def);
  const pts = points.filter((p) => p[def.key] != null);
  const isBalance = def.key === 'balance_left';
  const dirHint = def.better == null ? '' : tr(`form.trend.dir.${def.better}`);
  const title = (
    <div className="ex-ftrend-title">
      <span>{label}{def.unit && ` (${def.unit})`}</span>
      <span>{dirHint}</span>
    </div>
  );
  if (pts.length === 0) {
    return <div className="ex-ftrend">{title}<p className="ex-ftrend-empty">{tr('form.trend.noData')}</p></div>;
  }

  const ys = pts.map((p) => p[def.key] as number);
  let lo = Math.min(...ys);
  let hi = Math.max(...ys);
  const pad = Math.max(hi - lo, Math.abs(hi) * 0.04, def.digits ? 0.5 : 2) * 0.25;
  lo -= pad;
  hi += pad;

  const shapes: object[] = [];
  const band = (color: FormZoneColor, y0: number, y1: number) => {
    const a = Math.max(y0, lo);
    const b = Math.min(y1, hi);
    if (b > a) {
      shapes.push({ type: 'rect', xref: 'paper', yref: 'y', x0: 0, x1: 1, y0: a, y1: b, fillcolor: zoneColor(t, color), opacity: 0.14, line: { width: 0 }, layer: 'below' });
    }
  };
  if (isBalance) {
    const green = sortedZones(zones, 'balance').find((z) => z.color === 'green');
    if (green?.max != null && pts.some((p) => p.chest_strap)) {
      lo = Math.min(lo, 50 - green.max * 1.6);
      hi = Math.max(hi, 50 + green.max * 1.6);
      band('green', 50 - green.max, 50 + green.max);
    }
  } else if (def.zone) {
    for (const z of sortedZones(zones, def.zone)) band(z.color, z.min ?? -Infinity, z.max ?? Infinity);
  }

  const markerColor = pts.map((p) => {
    const z = def.zone ? zoneOf(zones, def.zone, p[def.key]) : null;
    return z ? zoneColor(t, z.color) : t.brand;
  });

  return (
    <div className="ex-ftrend">
      {title}
      <PlotlyChart
        theme={theme}
        height={170}
        data={[
          {
            type: 'scatter',
            mode: 'lines+markers',
            name: label,
            x: pts.map((p) => p.date),
            y: ys,
            customdata: pts.map((p) => [
              p.date,
              p.name,
              fmtPace(p.pace_sec_per_km),
              `${label} ${fmtValue(def, p[def.key] as number)}${def.unit ? ` ${def.unit}` : ''}${p.chest_strap ? '' : ` · ${tr('form.strap.no')}`}`,
            ]),
            line: { color: t.textSubtle, width: 1.2 },
            marker: {
              size: pts.map((p) => (p.activity_id === currentId ? 12 : 7)),
              color: markerColor,
              symbol: pts.map((p) => (p.chest_strap ? 'circle' : 'circle-open')),
              line: { width: 2, color: markerColor },
            },
            hovertemplate: `%{customdata[0]} · %{customdata[1]}<br>${tr('form.trend.hoverPace', { pace: '%{customdata[2]}' })}<br><b>%{customdata[3]}</b><extra></extra>`,
          },
        ]}
        layout={{
          hovermode: 'closest',
          showlegend: false,
          margin: { l: 40, r: 10, t: 8, b: 26 },
          xaxis: { type: 'date', gridcolor: t.grid, tickfont: { size: 10, color: t.textMuted }, nticks: 4, fixedrange: true, zeroline: false, showline: false },
          yaxis: { gridcolor: t.grid, tickfont: { size: 10, color: t.textMuted }, range: [lo, hi], nticks: 4, fixedrange: true, zeroline: false, showline: false },
          shapes,
        }}
      />
    </div>
  );
}

// ── Card ─────────────────────────────────────────────────────────────────────

interface FormSource { id: string; name: string; date: string; form: RunForm; strap: boolean; fallback: boolean }

const hasForm = (f: RunForm | undefined | null): f is RunForm =>
  f != null && METRICS.some((m) => f[m.key] != null);

/** The selected workout's form if it is a run, else the latest run with form data. */
function pickSource(selected: ExerciseWorkout | null, workouts: ExerciseWorkout[], trend: FormTrendPoint[]): FormSource | null {
  const fromWorkout = (w: ExerciseWorkout, fallback: boolean): FormSource => {
    const form = w.run_summary!.form;
    const tp = trend.find((p) => p.activity_id === w.id);
    return { id: w.id, name: w.name, date: w.start_time.slice(0, 10), form, strap: tp?.chest_strap ?? form.balance_left != null, fallback };
  };
  if (selected && hasForm(selected.run_summary?.form)) return fromWorkout(selected, false);
  const latest = workouts.find((w) => hasForm(w.run_summary?.form));
  if (latest) return fromWorkout(latest, selected != null);
  const last = trend[trend.length - 1];
  if (!last) return null;
  return { id: last.activity_id, name: last.name, date: last.date, form: last, strap: last.chest_strap, fallback: selected != null };
}

export function RunFormCard({ data, theme, workout }: { data: ExerciseDashboard; theme: ThemeName; workout: ExerciseWorkout | null }) {
  const { t } = useTranslation();
  const trend = data.form_trend ?? [];
  const zones = data.form_zones;
  const src = pickSource(workout, data.workouts, trend);

  // Earlier runs in the trend (before the shown run) for the per-metric comparison.
  const idx = src ? trend.findIndex((p) => p.activity_id === src.id) : -1;
  const before = !src ? [] : idx >= 0 ? trend.slice(0, idx) : trend.filter((p) => p.date < src.date);
  const prevFor = (def: MetricDef): FormTrendPoint | null => {
    if (!src || (def.needsStrap && !src.strap)) return null;
    for (let i = before.length - 1; i >= 0; i--) {
      if (before[i].chest_strap && before[i][def.key] != null) return before[i];
    }
    return null;
  };

  // Latest chest-strap run before the shown one: the 3D ghost and the review's comparison run.
  const ghostPt = [...before].reverse().find((p) => p.chest_strap) ?? null;
  const reviewPrev = src?.strap ? ghostPt : null;
  const review = src ? reviewForm(src.form, zones, reviewPrev) : null;
  const [focus, setFocus] = useState<FormFocus | null>(null);

  const showBalanceTrend = trend.some((p) => p.balance_left != null);

  return (
    <div className="chart-card reveal" style={vars({ '--i': 4 })}>
      <CardHeader
        icon={<PersonStanding size={18} color="var(--text-muted)" />}
        title={t('form.card.title')}
        subtitle={t('form.card.subtitle')}
        right={src && (
          <span className={`chip${src.strap ? ' ex-zchip' : ''}`} style={src.strap ? vars({ '--z': 'var(--good)' }) : undefined}>
            {t(src.strap ? 'form.strap.yes' : 'form.strap.no')}
          </span>
        )}
      />

      {src ? (
        <>
          <p className="chart-subtitle" style={{ marginBottom: 8 }}>
            {src.name} · {fmtDate(src.date)}
            {src.fallback && ` · ${t('form.card.fallback')}`}
            {' '}· {t('form.card.arrows')}
          </p>
          <div className="ex-fview">
            <div className="ex-fview-3d">
              <Suspense fallback={<div className="skeleton r3d-skel" aria-label={t('form.card.loading3d')} />}>
                <RunnerForm3D
                  form={src.form}
                  ghost={ghostPt && { form: ghostPt, dateLabel: fmtDate(ghostPt.date) }}
                  zones={zones}
                  theme={theme}
                  focus={focus}
                />
              </Suspense>
            </div>
            {review && (
              <FormReviewPanel
                review={review}
                prevLabel={reviewPrev && fmtDate(reviewPrev.date)}
                onFocus={setFocus}
              />
            )}
          </div>
          <div className="ex-ftiles">
            {METRICS.map((def, i) => (
              <FormTile key={def.key} def={def} value={src.form[def.key]} zones={zones} prev={prevFor(def)} index={i} />
            ))}
          </div>
        </>
      ) : (
        <Empty>{t('form.card.empty')}</Empty>
      )}

      <div className="ex-fsec">{t('form.card.trendTitle')}</div>
      {trend.length === 0 ? (
        <Empty>{t('form.card.trendEmpty')}</Empty>
      ) : (
        <>
          <div className="ex-flegend">
            <span><span className="ex-mk ex-mk--filled" />{t('form.strap.yes')}</span>
            <span><span className="ex-mk" />{t('form.strap.no')}</span>
            <span>{t('form.card.legend')}</span>
          </div>
          <div className="ex-ftrends">
            {(showBalanceTrend ? [...TREND_METRICS, BALANCE_METRIC] : TREND_METRICS).map((def) => (
              <FormTrendChart key={def.key} def={def} points={trend} zones={zones} currentId={src?.id ?? null} theme={theme} />
            ))}
          </div>
        </>
      )}
    </div>
  );
}
