import React, { Suspense, lazy, useEffect, useRef, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  RefreshCw, Gauge, BatteryCharging, Heart, Activity as ActivityIcon, HeartPulse, Moon,
  Footprints, TrendingDown, BarChart3, CalendarDays, Flame, Target, Check, Trophy,
} from 'lucide-react';
import {
  api, errorText, kindSport, PLAN_KINDS, type EfficiencySession, type EfficiencyTest, type ExerciseDashboard, type ExerciseLap, type ExerciseWorkout, type FormZoneMetric,
  type PlanKind,
} from '../api';
import { syncMessageText, syncStartText, useSyncNow, useSyncStatus } from '../sync';
import { useTranslation } from 'react-i18next';
import i18n from '../i18n';
import {
  fmtDate, fmtDateTime, fmtDayMonth, fmtDuration, fmtMinSec, fmtPace, fmtPaceUnit, fmtStamp, fmtTimeAgo, fmtWeekday, pad2, unit,
} from '../i18n/format';
import { PlotlyChart } from './PlotlyChart';
import { THEMES, type ThemeName } from '../theme/tokens';
import { useCountUp } from '../hooks/useCountUp';
import { vars, Empty, CountUp, CardHeader } from './exercise/shared';
import { ecgId, ecgSourceLabel, ecgStyle } from '../features/ecg/ecg';
import { RunFormCard, ZoneValue } from './exercise/RunFormCard';
import { fmtBalance } from '../lib/formReview';
import './exercise/exercise.css';
import { AiCoachCard } from '../features/ai/AiCoachCard';
import { ScreeningBanner } from './ScreeningForm';

// three.js lives in its own lazy chunk.
const PulseTrack3D = lazy(() => import('./exercise/three/PulseTrack3D'));

const isPlanKind = (k: string): k is PlanKind => (PLAN_KINDS as readonly string[]).includes(k);
/** Localized plan-kind label; unknown kinds show as-is. */
const kindLabel = (k: string) => (isPlanKind(k) ? i18n.t(`today.kind.${k}`) : k);

const LAP_KINDS: readonly ExerciseLap['kind'][] = ['warmup', 'run', 'walk', 'ride', 'cooldown', 'other'];
const lapKindLabel = (k: string) => ((LAP_KINDS as readonly string[]).includes(k) ? i18n.t(`today.lapKind.${k as ExerciseLap['kind']}`) : k);
/** km/h from a pace in seconds per km. */
const speedKmh = (pace: number | null) => (pace ? (3600 / pace).toFixed(1) : '—');

// HR zones Z1→Z5 on the effort ramp.
const ZONE_COLORS = ['var(--effort-1)', 'var(--effort-2)', 'var(--effort-3)', 'var(--effort-4)', 'var(--effort-5)'];

// ── Formatting ───────────────────────────────────────────────────────────────

function parseDay(date: string): Date {
  const [y, m, d] = date.split('-').map(Number);
  return new Date(y, m - 1, d);
}

const round = (v: number | null | undefined, digits = 0) => (v == null ? null : Number(v.toFixed(digits)));

// Readiness status colour by level (no gradient).
function readinessColor(level: string | undefined): string {
  switch ((level ?? '').toUpperCase()) {
    case 'HIGH':
    case 'PRIME':
      return 'var(--good)';
    case 'MODERATE':
      return 'var(--warn)';
    case 'LOW':
    case 'POOR':
      return 'var(--bad)';
    default:
      return 'var(--data-neutral)';
  }
}

// ── Sync header ──────────────────────────────────────────────────────────────

function SyncBar() {
  const { data: status, isError } = useSyncStatus();
  const { t } = useTranslation();
  const run = useSyncNow();
  const [flash, setFlash] = useState(false);
  const prevOk = useRef<string | null | undefined>(undefined);

  // A new last_ok while this page is open means a sync just finished.
  useEffect(() => {
    if (!status) return;
    const p = prevOk.current;
    prevOk.current = status.last_ok;
    if (p !== undefined && status.last_ok && status.last_ok !== p && !status.running) setFlash(true);
  }, [status]);

  useEffect(() => {
    if (!flash) return;
    const id = window.setTimeout(() => setFlash(false), 2500);
    return () => window.clearTimeout(id);
  }, [flash]);

  const busy = run.isPending || !!status?.running;
  const notice = run.isError ? errorText(run.error) : run.data ? syncStartText(run.data) : null;

  return (
    <div className="chart-card ex-sync reveal" style={vars({ '--i': 0 })}>
      <div>
        <div style={{ fontWeight: 700, fontSize: '0.95rem' }}>
          {t('today.sync.lastUpdate')}{' '}
          {status?.last_ok ? (
            <span>
              <span className="num">{fmtDateTime(status.last_ok)}</span>{' '}
              <span className="chart-subtitle" style={{ display: 'inline' }}>({fmtTimeAgo(status.last_ok)})</span>
            </span>
          ) : (
            <span style={{ color: 'var(--text-muted)' }}>{t(isError ? 'today.sync.statusError' : 'today.sync.never')}</span>
          )}
        </div>
        {status && (
          <p className="chart-subtitle">
            {t('today.sync.auto')}{status.next_run && ` · ${t('today.sync.next', { time: fmtStamp(status.next_run) })}`}
            {syncMessageText(status.message) && ` · ${syncMessageText(status.message)}`}
          </p>
        )}
        {notice && <p className="chart-subtitle" style={{ color: 'var(--warn)' }}>{notice}</p>}
      </div>
      <div style={{ display: 'flex', alignItems: 'center', gap: 12, flexWrap: 'wrap' }}>
        <span aria-live="polite">
          {flash && !busy && (
            <span className="ex-success"><Check size={18} strokeWidth={3} />{t('today.sync.done')}</span>
          )}
        </span>
        <button className="btn-primary ex-sync-btn" disabled={busy} aria-busy={busy} onClick={() => run.mutate()}>
          <RefreshCw size={16} className={busy ? 'ex-spin' : ''} />
          {t(busy ? 'today.sync.busy' : 'today.sync.now')}
        </button>
      </div>
    </div>
  );
}

// ── Today hero ───────────────────────────────────────────────────────────────

const RING_R = 88;
const RING_C = 2 * Math.PI * RING_R;

function ReadinessGauge({ readiness }: { readiness: ExerciseDashboard['today']['readiness'] }) {
  const score = readiness ? Math.max(0, Math.min(100, readiness.score)) : 0;
  const [drawn, setDrawn] = useState(false);
  const num = useCountUp(readiness ? Math.round(readiness.score) : null, 1200);
  const color = readinessColor(readiness?.level);
  const { t } = useTranslation();

  useEffect(() => {
    const id = requestAnimationFrame(() => requestAnimationFrame(() => setDrawn(true)));
    return () => cancelAnimationFrame(id);
  }, []);

  const offset = RING_C * (1 - (drawn ? score : 0) / 100);
  return (
    <div
      className="ex-gauge"
      role="img"
      aria-label={readiness ? `Training Readiness ${Math.round(readiness.score)} ${readiness.level}` : t('today.readiness.noDataAria')}
    >
      <svg viewBox="0 0 200 200">
        <circle className="ex-gauge-track" cx="100" cy="100" r={RING_R} fill="none" strokeWidth="14" />
        <circle
          className="ex-gauge-arc"
          cx="100" cy="100" r={RING_R} fill="none" strokeWidth="14" strokeLinecap="round"
          style={{ stroke: color }} strokeDasharray={RING_C} strokeDashoffset={offset}
        />
      </svg>
      <div className="ex-gauge-center">
        <span className="ex-gauge-label">Readiness</span>
        <span className="ex-gauge-num">{num == null ? '—' : Math.round(num)}</span>
        {readiness ? (
          <span className="chip" style={{ color, borderColor: color }}>{readiness.level}</span>
        ) : (
          <span className="ex-gauge-sub">{t('today.noData')}</span>
        )}
        {readiness?.recovery_hours != null && (
          <span className="ex-gauge-sub">{t('today.readiness.recoveryPre')}<span className="num">{Math.round(readiness.recovery_hours)}</span> {unit('h')}</span>
        )}
      </div>
    </div>
  );
}

function StatTile({ icon, label, color, value, digits, unit, sub, title, lead }: {
  icon: React.ReactNode; label: string; color: string; value: number | null; digits?: number;
  unit?: string; sub?: React.ReactNode; title?: string; lead?: React.ReactNode;
}) {
  return (
    <div className="ex-tile" title={title} style={vars({ '--tile-color': color })}>
      <div className="ex-tile-head">{icon}{label}</div>
      <div className="ex-tile-val">
        {lead}
        <span><CountUp value={value} digits={digits} /></span>
        {value != null && unit && <span className="ex-tile-unit">{unit}</span>}
      </div>
      {sub && <div className="ex-tile-sub">{sub}</div>}
    </div>
  );
}

/** Latest ECG; opens the ECG card on that recording when there is one. */
function EcgTile({ ecg, onOpen }: { ecg: ExerciseDashboard['today']['latest_ecg']; onOpen: (ecgId: string) => void }) {
  const { t } = useTranslation();
  const style = ecg ? ecgStyle(ecg.classification) : null;
  const body = (
    <>
      <div className="ex-tile-head"><HeartPulse size={14} />{t('today.tiles.ecg')}</div>
      <div className="ex-tile-val">
        <span className={`ex-dot${style?.short === 'AF' ? ' ex-dot--alert' : ''}`} style={vars({ '--dot': style?.color ?? 'var(--data-neutral)' })} aria-hidden />
        <span>{style ? style.short : '—'}</span>
      </div>
      <div className="ex-tile-sub">
        {ecg ? `${fmtDateTime(ecg.recorded_at)} (${fmtTimeAgo(ecg.recorded_at)})` : t('today.noData')}
      </div>
      {ecg && <div className="ex-tile-sub">{ecgSourceLabel(ecg.source, ecg.device)}</div>}
    </>
  );
  const color = vars({ '--tile-color': style?.color ?? 'var(--data-neutral)' });
  if (!ecg) return <div className="ex-tile" style={color}>{body}</div>;
  return (
    <button
      type="button"
      className="ex-tile ex-tile--link"
      title={ecg.classification}
      aria-label={`${t('today.tiles.ecg')}: ${style?.short}, ${fmtDateTime(ecg.recorded_at)}, ${ecgSourceLabel(ecg.source, ecg.device)}. ${t('today.tiles.ecgOpen')}`}
      style={color}
      onClick={() => onOpen(ecgId(ecg.source, ecg.recorded_at))}
    >
      {body}
    </button>
  );
}

function TodayCard({ data, onOpenEcg }: { data: ExerciseDashboard; onOpenEcg: (ecgId: string) => void }) {
  const today = data.today;
  const { t } = useTranslation();
  const plan = today.planned;
  const planLabel = plan ? kindLabel(plan.kind) : null;
  const sleep = today.last_sleep;

  return (
    <section className="chart-card reveal" style={vars({ '--i': 1 })} aria-labelledby="ex-today-title">
      <div className="chart-header">
        <div className="chart-title-group">
          <h2 id="ex-today-title"><Gauge size={18} color="var(--text-muted)" />{t('today.title')} · <span className="num">{fmtDate(today.date)}</span></h2>
          <p className="chart-subtitle">
            Easy HR <span className="num">{data.easy_hr[0]}–{data.easy_hr[1]}</span> bpm
            {data.ride_hr && <> · {t('today.rideHr')} <span className="num">{data.ride_hr[0]}–{data.ride_hr[1]}</span> bpm</>}
          </p>
        </div>
      </div>
      <div className="ex-hero">
        <ReadinessGauge readiness={today.readiness} />
        <div className="ex-tiles">
          <StatTile icon={<BatteryCharging size={14} />} label="Body Battery" color="var(--data-recovery)" value={today.body_battery_high != null ? Math.round(today.body_battery_high) : null} sub={t('today.tiles.bbSub')} />
          <StatTile icon={<Heart size={14} />} label="RHR" color="var(--data-recovery)" value={round(today.rhr)} unit="bpm" />
          <StatTile icon={<ActivityIcon size={14} />} label="HRV" color="var(--data-recovery)" value={round(today.hrv)} unit="ms" sub={t('today.tiles.hrvAf')} title={t('today.tiles.hrvAf')} />
          <EcgTile ecg={today.latest_ecg} onOpen={onOpenEcg} />
          <StatTile
            icon={<Moon size={14} />} label={t('today.tiles.sleep')} color="var(--data-recovery)"
            value={sleep ? sleep.hours : null} digits={1} unit={unit('h')}
            sub={sleep ? `${sleep.score != null ? `Sleep score ${sleep.score} · ` : ''}${fmtDate(sleep.date)} · ${sleep.source}` : t('today.noData')}
          />
          <StatTile icon={<Moon size={14} />} label="Sleep score" color="var(--data-recovery)" value={sleep?.score ?? null} />
        </div>
      </div>
      <div className={`ex-mission${plan ? ' ex-mission--active' : ''}`}>
        <span className="ex-mission-icon" aria-hidden><Target size={22} /></span>
        {plan ? (
          <div className="ex-mission-body">
            <div className="ex-mission-eyebrow">{t('today.mission.eyebrow')} · {planLabel}</div>
            <div className="ex-mission-title">{plan.title}</div>
            {plan.detail && <div className="ex-mission-detail">{plan.detail}</div>}
          </div>
        ) : (
          <div className="ex-mission-body">
            <div className="ex-mission-eyebrow">{t('today.mission.eyebrow')}</div>
            <div className="ex-mission-title">{t('today.mission.none')}</div>
          </div>
        )}
        {plan?.workout_key && <span className="chip">{plan.workout_key}</span>}
      </div>
    </section>
  );
}

// ── Weekly gamification ──────────────────────────────────────────────────────

function mondayOf(date: string): string {
  const d = parseDay(date);
  d.setDate(d.getDate() - ((d.getDay() + 6) % 7));
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
}

function WeekStrip({ data }: { data: ExerciseDashboard }) {
  const { t } = useTranslation();
  const today = data.today.date;
  const monday = mondayOf(today);
  const sunday = (() => {
    const d = parseDay(monday);
    d.setDate(d.getDate() + 6);
    return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
  })();
  const runs = data.plan.filter((p) => isPlanKind(p.kind) && kindSport(p.kind) != null).sort((a, b) => a.date.localeCompare(b.date));
  const week = runs.filter((p) => p.date >= monday && p.date <= sunday);
  const doneCount = week.filter((p) => p.done === true).length;

  // Streak: consecutive done=true run sessions ending at the latest past session with a verdict.
  const past = runs.filter((p) => p.date <= today && p.done !== null);
  let streak = 0;
  for (let i = past.length - 1; i >= 0 && past[i].done === true; i--) streak++;

  const last = data.weekly[data.weekly.length - 1];
  const lastIsThisWeek = last?.week_start === monday;

  return (
    <section className="chart-card reveal" style={vars({ '--i': 2 })} aria-label={t('today.week.aria')}>
      <div className="ex-week">
        <div>
          <div className="ex-week-label"><Trophy size={12} /> {t('today.week.label')}</div>
          <div className="ex-week-big">
            <CountUp value={doneCount} /><span className="ex-tile-unit"> {t('today.week.ofRuns', { n: week.length })}</span>
          </div>
          {week.length > 0 ? (
            <div className="ex-pills" role="progressbar" aria-valuemin={0} aria-valuemax={week.length} aria-valuenow={doneCount}>
              {week.map((p, i) => (
                <div
                  key={p.date}
                  className={`ex-pill${p.done === false ? ' ex-pill--missed' : ''}`}
                  title={`${fmtDate(p.date)} · ${p.title}`}
                >
                  {p.done === true && <div className="ex-pill-fill" style={vars({ '--i': i })} />}
                </div>
              ))}
            </div>
          ) : (
            <div className="ex-tile-sub">{t('today.week.noRuns')}</div>
          )}
        </div>
        <div>
          <div className="ex-week-label">{t('today.week.runKm')} {lastIsThisWeek ? '' : `(${last ? fmtDate(last.week_start) : '—'})`}</div>
          <div className="ex-week-big"><CountUp value={last ? last.run_km : null} digits={1} /></div>
        </div>
        <div>
          <div className="ex-week-label">Load</div>
          <div className="ex-week-big"><CountUp value={last ? Math.round(last.load) : null} /></div>
        </div>
        <div>
          <div className="ex-week-label">Streak</div>
          <div className="ex-week-big ex-streak">
            {streak >= 2 && <Flame size={26} className="ex-flame" aria-hidden />}
            <CountUp value={streak} /><span className="ex-tile-unit">{t('today.week.streakUnit')}</span>
          </div>
        </div>
      </div>
    </section>
  );
}

// ── Workout detail ───────────────────────────────────────────────────────────

const cell: React.CSSProperties = { padding: '6px 8px', borderBottom: '1px solid var(--border)', textAlign: 'right', whiteSpace: 'nowrap' };

function HeroStat({ label, value, unit }: { label: string; value: string | number | null; unit?: string }) {
  return (
    <div className="hero-stat-block">
      <span className="hero-stat-label">{label}</span>
      <span className="hero-stat-val num">
        {value ?? '—'}
        {value != null && unit && <span className="kpi-unit" style={{ marginLeft: 4 }}>{unit}</span>}
      </span>
    </div>
  );
}

// Running-dynamics lap columns (after stride); a column shows only when some lap has the value.
const LAP_DYNAMICS: {
  key: 'gct_ms' | 'vo_cm' | 'vr_pct' | 'balance_left'; metric: FormZoneMetric; head: string; fmt: (v: number) => string;
}[] = [
  { key: 'gct_ms', metric: 'gct_ms', head: 'GCT ms', fmt: (v) => String(Math.round(v)) },
  { key: 'vo_cm', metric: 'vo_cm', head: 'VO cm', fmt: (v) => v.toFixed(1) },
  { key: 'vr_pct', metric: 'vr_pct', head: 'VR %', fmt: (v) => v.toFixed(1) },
  { key: 'balance_left', metric: 'balance', head: 'L/R', fmt: fmtBalance },
];

/** `cap` null: a ride without ride zones (no lap check); `ride`: speed instead of pace. */
function LapTable({ laps, cap, ride, zones }: { laps: ExerciseLap[]; cap: number | null; ride: boolean; zones: ExerciseDashboard['form_zones'] }) {
  const { t } = useTranslation();
  if (laps.length === 0) return <Empty>{t('today.lap.empty')}</Empty>;
  const scaleMax = Math.max((cap ?? 0) + 20, ...laps.map((l) => l.avg_hr ?? 0));
  const capPct = cap == null ? null : (cap / scaleMax) * 100;
  const head = [t('today.lap.col.lap'), t('today.lap.col.kind'), t('today.lap.col.time'), ride ? 'km/h' : 'pace /km', 'HR avg', '', 'HR max', 'cadence', 'stride'];
  const dyn = LAP_DYNAMICS.filter((c) => laps.some((l) => l[c.key] != null));
  return (
    <div className="ex-table-wrap">
      <table className="ex-table">
        <thead>
          <tr>
            {head.map((h, i) => (
              <th key={i} className={i < 2 ? 'l' : i === 5 ? 'l' : undefined}>{i === 5 && cap != null ? t('today.cap', { cap }) : h}</th>
            ))}
            {dyn.map((c) => <th key={c.key} title={t(`today.lap.dynTitle.${c.key}`)}>{c.head}</th>)}
          </tr>
        </thead>
        <tbody>
          {laps.map((lap, i) => {
            const isRun = lap.kind === 'run' || lap.kind === 'ride';
            const avgOver = isRun && cap != null && lap.avg_hr != null && lap.avg_hr > cap;
            const maxOver = isRun && cap != null && lap.max_hr != null && lap.max_hr > cap + 10;
            const rowCls = [maxOver ? 'ex-row--red' : avgOver ? 'ex-row--amber' : '', isRun ? '' : 'ex-row--dim'].join(' ').trim();
            const bar = maxOver ? 'var(--bad)' : avgOver ? 'var(--warn)' : 'var(--good)';
            return (
              <tr key={lap.index} className={rowCls || undefined}>
                <td className="l">{lap.index}</td>
                <td className="l" style={{ fontWeight: isRun ? 700 : 400 }}>{lapKindLabel(lap.kind)}</td>
                <td>{fmtMinSec(lap.minutes)}</td>
                <td>{ride ? speedKmh(lap.pace_sec_per_km) : fmtPace(lap.pace_sec_per_km)}</td>
                <td className={avgOver ? 'ex-amber' : undefined}>{round(lap.avg_hr) ?? '—'}</td>
                <td className="l">
                  <div className="ex-hrbar" aria-hidden>
                    {lap.avg_hr != null && (
                      <div className="ex-hrbar-fill" style={vars({ '--s': Math.min(1, lap.avg_hr / scaleMax), '--bar': bar, '--i': i })} />
                    )}
                    {capPct != null && <div className="ex-hrbar-cap" style={{ left: `${capPct}%` }} />}
                  </div>
                </td>
                <td className={maxOver ? 'ex-red' : undefined}>{round(lap.max_hr) ?? '—'}</td>
                <td>{round(lap.cadence) ?? '—'}</td>
                <td>{lap.stride_cm != null ? `${Math.round(lap.stride_cm)} cm` : '—'}</td>
                {dyn.map((c) => {
                  const v = lap[c.key];
                  return (
                    <td key={c.key}>
                      {v == null ? '—' : <ZoneValue zones={zones} metric={c.metric} value={v} text={c.fmt(v)} />}
                    </td>
                  );
                })}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

function ZoneBars({ workout }: { workout: ExerciseWorkout }) {
  const { t } = useTranslation();
  if (workout.zones.length === 0) return <Empty>{t('today.zones.empty')}</Empty>;
  const zones = [...workout.zones].sort((a, b) => a.zone - b.zone);
  const max = Math.max(...zones.map((z) => z.minutes), 0.001);
  return (
    <div className="ex-zones">
      {zones.map((z, i) => (
        <div key={z.zone} className="ex-zone" title={`Z${z.zone}${z.low_bpm != null ? ` ≥${Math.round(z.low_bpm)} bpm` : ''} · ${z.minutes.toFixed(1)} ${unit('min')}`}>
          <span className="ex-zone-name">Z{z.zone}{z.low_bpm != null && <small>≥{Math.round(z.low_bpm)}</small>}</span>
          <div className="ex-zone-track">
            <div
              className="ex-zone-fill"
              style={vars({
                '--s': z.minutes / max,
                '--i': i,
                '--bar': ZONE_COLORS[Math.min(Math.max(z.zone - 1, 0), ZONE_COLORS.length - 1)],
              })}
            />
          </div>
          <span className="ex-zone-min">{z.minutes > 0 ? fmtMinSec(z.minutes) : '—'}</span>
        </div>
      ))}
    </div>
  );
}

function WorkoutCard({ data, selectedId, onSelect }: {
  data: ExerciseDashboard; selectedId: string | null; onSelect: (id: string) => void;
}) {
  const { t } = useTranslation();
  const cap = data.easy_hr[1];
  const workouts = data.workouts;
  const w = workouts.find((x) => x.id === selectedId) ?? workouts[0];

  if (!w) {
    return (
      <div className="chart-card reveal" style={vars({ '--i': 3 })}>
        <CardHeader icon={<Footprints size={18} color="var(--text-muted)" />} title={t('today.workout.latest')} />
        <Empty>{t('today.workout.empty')}</Empty>
      </div>
    );
  }

  const s = w.run_summary;
  const rs = w.ride_summary;
  const ride = w.activity_type === 'cycling';
  const lapCap = ride ? w.hr_cap : (w.hr_cap ?? cap);
  return (
    <div className="chart-card reveal" style={vars({ '--i': 3 })}>
      <CardHeader
        icon={<Footprints size={18} color="var(--text-muted)" />}
        title={w.name}
        subtitle={`${fmtDateTime(w.start_time)} · ${w.activity_type}`}
        right={
          <select
            className="form-input ex-select"
            aria-label={t('today.workout.select')}
            value={w.id}
            onChange={(e) => onSelect(e.target.value)}
          >
            {workouts.map((x) => (
              <option key={x.id} value={x.id}>{fmtStamp(x.start_time)} · {x.name}</option>
            ))}
          </select>
        }
      />
      <div className="hero-stats-banner" style={{ padding: '16px', boxShadow: 'none' }}>
        <HeroStat label={t('today.workout.time')} value={fmtDuration(w.duration_min)} />
        <HeroStat label={t('today.workout.distance')} value={w.distance_km != null ? w.distance_km.toFixed(2) : null} unit="km" />
        <HeroStat label="HR avg" value={round(w.avg_hr)} unit="bpm" />
        <HeroStat label="HR max" value={round(w.max_hr)} unit="bpm" />
        <HeroStat label="Load" value={round(w.training_load)} />
        <HeroStat label="Aerobic TE" value={round(w.aerobic_te, 1)} />
        <HeroStat label="Cadence" value={round(w.avg_cadence)} unit="spm" />
      </div>
      {s && (
        <p style={{ fontSize: '0.88rem', fontWeight: 600 }}>
          {t('today.workout.summary', { laps: s.run_laps, pace: fmtPace(s.avg_pace_sec_per_km) })} · HR {round(s.avg_hr) ?? '—'}
          {s.max_hr != null && ` (max ${Math.round(s.max_hr)})`} ·{' '}
          <span style={{ color: s.laps_over_cap > 0 ? 'var(--warn)' : 'var(--good)' }}>
            {s.laps_over_cap > 0 ? t('today.workout.overCap', { n: s.laps_over_cap }) : t('today.workout.underCap', { cap: lapCap })}
          </span>
        </p>
      )}
      {rs && (
        <p style={{ fontSize: '0.88rem', fontWeight: 600 }}>
          {t('today.workout.rideSummary', { laps: rs.ride_laps, speed: rs.avg_speed_kmh ?? '—' })} · HR {round(rs.avg_hr) ?? '—'}
          {rs.max_hr != null && ` (max ${Math.round(rs.max_hr)})`}
          {rs.power_w != null && ` · ${Math.round(rs.power_w)} W`} ·{' '}
          <span style={{ color: rs.laps_over_cap > 0 ? 'var(--warn)' : 'var(--good)' }}>
            {rs.laps_over_cap > 0 ? t('today.workout.overCap', { n: rs.laps_over_cap }) : t('today.workout.underCap', { cap: lapCap })}
          </span>
        </p>
      )}
      {ride && lapCap == null && (
        <p className="chart-subtitle" role="status">
          {w.id.startsWith('garmin:') ? t('today.workout.rideNoZones') : t('today.workout.rideAppleOnly')}
        </p>
      )}
      <div className="grid-2col">
        <div style={{ minWidth: 0 }}>
          {lapCap != null && (
            <p className="chart-subtitle" style={{ marginBottom: 6 }}>
              {t(ride ? 'today.workout.legendAvgRide' : 'today.workout.legendAvg', { cap: lapCap })} = <span className="ex-amber">{t('today.workout.yellow')}</span> · {t('today.workout.legendMax', { max: lapCap + 10 })} = <span className="ex-red">{t('today.workout.red')}</span> · {t('today.workout.legendCap')}
            </p>
          )}
          <LapTable key={w.id} laps={w.laps} cap={lapCap} ride={ride} zones={data.form_zones} />
        </div>
        <div style={{ minWidth: 0 }}>
          <p className="chart-subtitle" style={{ marginBottom: 6 }}>{t('today.workout.zoneTime')}</p>
          <ZoneBars key={w.id} workout={w} />
        </div>
      </div>
    </div>
  );
}

// ── Pace at reference HR ─────────────────────────────────────────────────────

type EffRow = { kind: 'est'; s: EfficiencySession } | { kind: 'test'; t: EfficiencyTest };

/** Pace axis ticks every 15 s (30 s over wide ranges) covering `paces`. */
function paceTicks(paces: number[]) {
  const lo = Math.min(...paces), hi = Math.max(...paces);
  const step = hi - lo > 150 ? 30 : 15;
  const vals: number[] = [];
  for (let v = Math.floor(lo / step) * step; v <= Math.ceil(hi / step) * step; v += step) vals.push(v);
  return { tickvals: vals, ticktext: vals.map((v) => fmtPace(v)) };
}

function EfficiencyCard({ data, theme }: { data: ExerciseDashboard; theme: ThemeName }) {
  const { t: tr } = useTranslation();
  const t = THEMES[theme];
  const qc = useQueryClient();
  const eff = data.efficiency;
  const ref = eff.ref_hr;
  const cap = data.easy_hr[1];
  const ok = eff.state === 'ok';
  const est = eff.sessions.filter((s): s is EfficiencySession & { pace_sec_per_km: number } => s.pace_sec_per_km != null);
  const tests = eff.tests.filter((x): x is EfficiencyTest & { pace_sec_per_km: number } => x.pace_sec_per_km != null);
  const base = est[0];
  const [view, setView] = useState<'3d' | 'graph'>('3d');
  const [noGL, setNoGL] = useState(false);
  const show3d = view === '3d' && !noGL;

  const tag = useMutation({
    mutationFn: ({ id, strength }: { id: string; strength: boolean | null }) => api.efficiencyTagSet(id, strength),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['exerciseDashboard'] }),
  });
  /** Flips the effective strength tag; matching the automatic rule clears the override. */
  const toggleStrength = (s: EfficiencySession) => {
    const next = !s.strength_same_day;
    tag.mutate({ id: s.activity_id, strength: next === s.strength_auto ? null : next });
  };

  const rows: EffRow[] = [
    ...(ok ? eff.sessions.map((s) => ({ kind: 'est' as const, s })) : []),
    ...eff.tests.map((x) => ({ kind: 'test' as const, t: x })),
  ].sort((a, b) => (b.kind === 'est' ? b.s.date : b.t.date).localeCompare(a.kind === 'est' ? a.s.date : a.t.date));

  const vsFirst = (s: EfficiencySession) => {
    if (s.pace_sec_per_km == null || !base) return { text: '—', color: undefined, label: undefined };
    if (s.activity_id === base.activity_id) return { text: tr('form.track.base'), color: 'var(--text-muted)', label: tr('form.track.baseLabel') };
    const d = s.pace_sec_per_km - base.pace_sec_per_km;
    if (d === 0) return { text: tr('form.track.same'), color: 'var(--text-muted)', label: tr('form.track.sameLabel') };
    const amount = fmtPace(Math.abs(d));
    return d < 0
      ? { text: `−${amount}`, color: 'var(--good)', label: tr('form.track.faster', { d: amount }) }
      : { text: `+${amount}`, color: 'var(--bad)', label: tr('form.track.slower', { d: amount }) };
  };

  const table = rows.length > 0 && (
    <table className="ex-table r3d-lanes">
      <caption className="r3d-sr">{tr('form.track.tableCaption')}</caption>
      <thead>
        <tr>
          <th className="l">{tr('form.track.col.date')}</th>
          <th>{tr('form.track.col.pace', { hr: ref })}</th>
          <th>{tr('form.track.col.vsFirst')}</th>
          <th>{tr('form.track.col.interval')}</th>
          <th className="l">{tr('form.track.col.tags')}</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((r) => {
          if (r.kind === 'test') {
            return (
              <tr key={`test-${r.t.activity_id}`}>
                <td className="l">{fmtDayMonth(r.t.date)}</td>
                <td><b>{fmtPace(r.t.pace_sec_per_km)}</b></td>
                <td>—</td>
                <td>—</td>
                <td className="l">
                  <span className="chip-row" style={{ gap: 4 }}>
                    <span className="badge" style={{ color: 'var(--brand)', borderColor: 'var(--brand)' }}>{tr('form.track.tag.test')}</span>
                    <span className="muted">{tr('form.track.tag.testMeasured', { hr: r.t.avg_hr ?? '—' })}</span>
                  </span>
                </td>
              </tr>
            );
          }
          const s = r.s;
          const vs = vsFirst(s);
          return (
            <tr key={s.activity_id} style={s.strength_same_day || s.low_readiness ? { color: 'var(--text-muted)' } : undefined}>
              <td className="l">{fmtDayMonth(s.date)}</td>
              <td>{fmtPace(s.pace_sec_per_km)}</td>
              <td style={{ color: vs.color }} aria-label={vs.label}>{vs.text}</td>
              <td>{s.interval_min == null ? '—' : `${s.interval_min}′`}</td>
              <td className="l">
                <span className="chip-row" style={{ gap: 4 }}>
                  <button
                    type="button"
                    className={`preset-btn${s.strength_same_day ? ' active' : ''}`}
                    aria-pressed={s.strength_same_day}
                    disabled={tag.isPending}
                    title={tr('form.track.tag.strengthHint')}
                    onClick={() => toggleStrength(s)}
                  >
                    {tr('form.track.tag.strength')}
                    {s.strength_override != null && ` · ${tr('form.track.tag.manual')}`}
                  </button>
                  {s.low_readiness && <span className="chip">{tr('form.track.tag.lowReadiness')}</span>}
                </span>
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );

  return (
    <div className="chart-card reveal" style={vars({ '--i': 4 })}>
      <CardHeader
        icon={<TrendingDown size={18} color="var(--text-muted)" />}
        title={tr('form.track.title', { hr: ref })}
        subtitle={tr('form.track.subtitle', { hr: ref })}
        right={ok && est.length > 0 && !noGL && (
          <div className="r3d-view" role="group" aria-label={tr('today.eff.viewGroup')}>
            {([['3d', tr('today.eff.view3d')], ['graph', tr('today.eff.viewGraph')]] as const).map(([k, label]) => (
              <button key={k} type="button" className={`preset-btn${view === k ? ' active' : ''}`} aria-pressed={view === k} onClick={() => setView(k)}>
                {label}
              </button>
            ))}
          </div>
        )}
      />
      {!ok || est.length === 0 ? (
        <Empty>{tr('form.track.notEnough', { n: eff.qualifying_sessions, min: eff.min_sessions })}</Empty>
      ) : (
        <>
          <p className="chart-subtitle" style={{ marginBottom: 4 }}>
            {eff.trend_pace_sec_per_km != null
              ? <>{tr('form.track.trend', { n: eff.trend_sessions })} <b className="num">{fmtPaceUnit(eff.trend_pace_sec_per_km)}</b></>
              : tr('form.track.trendNone')}
          </p>
          <p className="r3d-note" style={{ marginBottom: 8 }}>{tr('form.track.estimateNote')}</p>
          {show3d ? (
            <Suspense fallback={<div className="skeleton r3d-skel r3d-stage--track" aria-label={tr('form.card.loading3d')} />}>
              <PulseTrack3D lanes={est} refHr={ref} cap={cap} theme={theme} onUnavailable={() => setNoGL(true)} />
            </Suspense>
          ) : (
            <>
              {noGL && <p className="r3d-nogl">{tr('form.track.noGL')}</p>}
              <PlotlyChart
                theme={theme}
                height={280}
                data={[
                  {
                    type: 'scatter',
                    mode: 'lines+markers',
                    name: tr('form.track.trace', { hr: ref }),
                    x: est.map((s) => s.date),
                    y: est.map((s) => s.pace_sec_per_km),
                    customdata: est.map((s) => fmtPace(s.pace_sec_per_km)),
                    line: { color: t.brand, width: 1, dash: 'dot' },
                    marker: { size: 9, color: t.brand, symbol: est.map((s) => (s.strength_same_day || s.low_readiness ? 'circle-open' : 'circle')) },
                    hovertemplate: `%{x}<br>${tr('form.trend.hoverPace', { pace: '%{customdata}' })}<extra></extra>`,
                  },
                  {
                    type: 'scatter',
                    mode: 'markers',
                    name: tr('form.track.tag.test'),
                    x: tests.map((x) => x.date),
                    y: tests.map((x) => x.pace_sec_per_km),
                    customdata: tests.map((x) => fmtPace(x.pace_sec_per_km)),
                    marker: { size: 11, color: t.good, symbol: 'diamond' },
                    hovertemplate: `%{x}<br>${tr('form.track.tag.test')} · ${tr('form.trend.hoverPace', { pace: '%{customdata}' })}<extra></extra>`,
                  },
                ]}
                layout={{
                  hovermode: 'closest',
                  showlegend: false,
                  yaxis: {
                    gridcolor: t.grid,
                    tickfont: { size: 10, color: t.textMuted },
                    title: { text: unit('perKm'), font: { size: 10 } },
                    autorange: 'reversed', // faster (lower) pace on top
                    ...paceTicks([...est, ...tests].map((x) => x.pace_sec_per_km)),
                  },
                  shapes: eff.trend_pace_sec_per_km == null ? [] : [
                    { type: 'line', xref: 'paper', x0: 0, x1: 1, y0: eff.trend_pace_sec_per_km, y1: eff.trend_pace_sec_per_km, line: { color: t.textMuted, width: 1.5, dash: 'dash' } },
                  ],
                  annotations: eff.trend_pace_sec_per_km == null ? [] : [
                    { xref: 'paper', x: 1, y: eff.trend_pace_sec_per_km, yanchor: 'bottom', xanchor: 'right', text: tr('form.track.trendLine', { pace: fmtPace(eff.trend_pace_sec_per_km) }), showarrow: false, font: { size: 10, color: t.textMuted } },
                  ],
                }}
              />
            </>
          )}
        </>
      )}
      {table}
      {tag.isError && <p className="r3d-note" role="alert" style={{ color: 'var(--bad)' }}>{tr('form.track.tagError', { error: errorText(tag.error) })}</p>}
      {rows.length > 0 && <p className="r3d-note">{tr('form.track.note')}</p>}
    </div>
  );
}

// ── Daily trends ─────────────────────────────────────────────────────────────

function DailyCard({ data, theme }: { data: ExerciseDashboard; theme: ThemeName }) {
  const { t: tr } = useTranslation();
  const t = THEMES[theme];
  const d = data.daily;
  const x = d.map((r) => r.date);
  const axis = { gridcolor: t.grid, tickfont: { size: 10, color: t.textMuted }, zerolinecolor: 'transparent' };
  const line = (name: string, y: (number | null)[], color: string, dash?: string) => ({
    type: 'scatter', mode: 'lines+markers', name, x, y, connectgaps: false,
    line: { color, width: 2, dash }, marker: { size: 5, color }, yaxis: 'y',
  });
  const hasAny = d.some((r) => r.readiness != null || r.rhr != null || r.hrv != null || r.sleep_hours != null || r.load != null);

  return (
    <div className="chart-card reveal" style={vars({ '--i': 5 })}>
      <CardHeader
        icon={<ActivityIcon size={18} color="var(--text-muted)" />}
        title={tr('today.daily.title', { n: d.length })}
        subtitle={tr('today.daily.subtitle')}
      />
      {!hasAny ? (
        <Empty>{tr('today.daily.empty')}</Empty>
      ) : (
        <PlotlyChart
          theme={theme}
          height={420}
          data={[
            line('Readiness', d.map((r) => r.readiness), t.dataNeutral),
            line('RHR', d.map((r) => r.rhr), t.dataRecovery),
            line('HRV', d.map((r) => r.hrv), t.dataRecovery, 'dot'),
            {
              type: 'bar', name: tr('today.daily.sleepTrace'), x, y: d.map((r) => r.sleep_hours), yaxis: 'y2', offsetgroup: 'sleep',
              marker: { color: t.dataRecovery, opacity: 0.75 },
            },
            {
              type: 'bar', name: 'Load', x, y: d.map((r) => r.load), yaxis: 'y3', offsetgroup: 'load',
              marker: { color: t.dataEffort, opacity: 0.8 },
            },
          ]}
          layout={{
            barmode: 'group',
            xaxis: { ...axis, type: 'date', anchor: 'y2', nticks: 10 },
            yaxis: { ...axis, domain: [0.45, 1], rangemode: 'normal', title: { text: 'score / bpm / ms', font: { size: 10 } } },
            yaxis2: { ...axis, domain: [0, 0.36], rangemode: 'tozero', title: { text: unit('h'), font: { size: 10 } } },
            yaxis3: { ...axis, overlaying: 'y2', side: 'right', rangemode: 'tozero', showgrid: false, title: { text: 'load', font: { size: 10 } } },
            margin: { l: 50, r: 46, t: 24, b: 38 },
          }}
        />
      )}
    </div>
  );
}

// ── Weekly ───────────────────────────────────────────────────────────────────

function whoStatus(min: number, t: ExerciseDashboard['who_targets']): { text: string; color: string } {
  if (min > t.too_much) return { text: i18n.t('today.who.status.tooMuch', { n: t.too_much }), color: 'var(--bad)' };
  if (min >= t.best) return { text: i18n.t('today.who.status.best'), color: 'var(--good)' };
  if (min >= t.good) return { text: i18n.t('today.who.status.good', { n: Math.round(t.best - min) }), color: 'var(--good)' };
  return { text: i18n.t('today.who.status.below', { n: Math.round(t.good - min) }), color: 'var(--warn)' };
}

function WhoMinutesCard({ data, theme }: { data: ExerciseDashboard; theme: ThemeName }) {
  const { t: tr } = useTranslation();
  const t = THEMES[theme];
  const targets = data.who_targets;
  const weeks = data.weekly;
  const current = weeks[weeks.length - 1];
  const status = current ? whoStatus(current.who_min, targets) : null;
  const labels = weeks.map((w) => fmtDayMonth(w.week_start));
  const line = (y: number, color: string, text: string, dash: 'dot' | 'dash') => ({
    shape: { type: 'line', xref: 'paper', x0: 0, x1: 1, y0: y, y1: y, line: { color, width: 1.5, dash } },
    annotation: { xref: 'paper', x: 0, y, xanchor: 'left', yanchor: 'bottom', text, showarrow: false, font: { size: 10, color } },
  });
  const lines = [line(targets.good, t.good, `Good ${targets.good}`, 'dot'), line(targets.best, t.good, `Best ${targets.best}`, 'dash'),
    line(targets.too_much, t.bad, tr('today.who.tooMuchLine', { n: targets.too_much }), 'dash')];
  return (
    <div className="chart-card reveal" style={vars({ '--i': 6 })}>
      <CardHeader
        icon={<Target size={18} color="var(--text-muted)" />}
        title={tr('today.who.title')}
        subtitle={tr('today.who.subtitle')}
      />
      {!current ? (
        <Empty>{tr('today.weekly.empty')}</Empty>
      ) : (
        <div className="grid-2col">
          <div style={{ display: 'flex', flexDirection: 'column', justifyContent: 'center', gap: 6 }}>
            <div className="ex-week-label">{tr('today.who.thisWeek', { date: fmtDate(current.week_start) })}</div>
            <div className="ex-week-big"><CountUp value={current.who_min} digits={0} /> <span style={{ fontSize: '1rem' }}>{unit('min')}</span></div>
            <div style={{ color: status!.color, fontWeight: 600 }}>{status!.text}</div>
            <div style={{ color: 'var(--text-muted)', fontSize: 13 }}>
              {tr('today.who.split', { mod: Math.round(current.moderate_min), vig: Math.round(current.vigorous_min) })}
            </div>
          </div>
          <PlotlyChart
            theme={theme}
            height={240}
            data={[
              { type: 'bar', name: tr('today.who.modTrace'), x: labels, y: weeks.map((w) => Math.round(w.moderate_min)), marker: { color: t.effortRamp[1] } },
              { type: 'bar', name: tr('today.who.vigTrace'), x: labels, y: weeks.map((w) => Math.round(2 * w.vigorous_min)), marker: { color: t.dataEffort } },
            ]}
            layout={{
              barmode: 'stack',
              xaxis: { gridcolor: t.grid, tickfont: { size: 10, color: t.textMuted }, type: 'category' },
              yaxis: { gridcolor: t.grid, tickfont: { size: 10, color: t.textMuted }, title: { text: unit('min'), font: { size: 10 } },
                range: [0, Math.max(targets.best * 1.15, ...weeks.map((w) => w.who_min * 1.1))] },
              shapes: lines.map((l) => l.shape),
              annotations: lines.map((l) => l.annotation),
              legend: { orientation: 'h', y: -0.2 },
            }}
          />
        </div>
      )}
    </div>
  );
}

function WeeklyCard({ data, theme }: { data: ExerciseDashboard; theme: ThemeName }) {
  const { t: tr } = useTranslation();
  const t = THEMES[theme];
  const weeks = data.weekly;
  const weekLabels = weeks.map((w) => fmtDayMonth(w.week_start));
  return (
    <div className="chart-card reveal" style={vars({ '--i': 6 })}>
      <CardHeader icon={<BarChart3 size={18} color="var(--text-muted)" />} title={tr('today.weekly.title')} subtitle={tr('today.weekly.subtitle')} />
      {weeks.length === 0 ? (
        <Empty>{tr('today.weekly.empty')}</Empty>
      ) : (
        <div className="grid-2col">
          <div className="ex-table-wrap" style={{ minWidth: 0 }}>
            <table style={{ width: '100%', borderCollapse: 'collapse', fontSize: 13, fontVariantNumeric: 'tabular-nums' }}>
              <thead>
                <tr>
                  {[tr('today.weekly.col.week'), tr('today.week.runKm'), tr('today.weekly.col.runs'), unit('min'), 'Load'].map((h, i) => (
                    <th key={i} style={{ ...cell, fontWeight: 600, color: 'var(--text-muted)', textAlign: i === 0 ? 'left' : 'right' }}>{h}</th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {[...weeks].reverse().map((w) => (
                  <tr key={w.week_start}>
                    <td style={{ ...cell, textAlign: 'left' }}>{fmtDate(w.week_start)}</td>
                    <td style={cell}>{w.run_km.toFixed(1)}</td>
                    <td style={cell}>{w.runs}</td>
                    <td style={cell}>{Math.round(w.minutes)}</td>
                    <td style={cell}>{Math.round(w.load)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <PlotlyChart
            theme={theme}
            height={240}
            data={[
              {
                type: 'bar', name: tr('today.week.runKm'), x: weekLabels, y: weeks.map((w) => Number(w.run_km.toFixed(1))),
                marker: { color: t.brand }, text: weeks.map((w) => w.run_km.toFixed(1)), textposition: 'outside',
              },
              {
                type: 'scatter', mode: 'lines+markers', name: 'Load', x: weekLabels,
                y: weeks.map((w) => Math.round(w.load)), yaxis: 'y2', line: { color: t.dataNeutral, width: 2 }, marker: { size: 6, color: t.dataNeutral },
              },
            ]}
            layout={{
              xaxis: { gridcolor: t.grid, tickfont: { size: 10, color: t.textMuted }, type: 'category' },
              yaxis: { gridcolor: t.grid, tickfont: { size: 10, color: t.textMuted }, title: { text: 'km', font: { size: 10 } } },
              yaxis2: { overlaying: 'y', side: 'right', showgrid: false, rangemode: 'tozero', tickfont: { size: 10, color: t.textMuted }, title: { text: 'load', font: { size: 10 } } },
              margin: { l: 46, r: 46, t: 24, b: 38 },
            }}
          />
        </div>
      )}
    </div>
  );
}

// ── Plan adherence ───────────────────────────────────────────────────────────

function PlanStrip({ data }: { data: ExerciseDashboard }) {
  const { t } = useTranslation();
  const today = data.today.date;
  const plan = data.plan;
  const counts = plan.reduce(
    (acc, p) => {
      if (p.date <= today && p.done === true) acc.done += 1;
      if (p.date <= today && p.done === false) acc.missed += 1;
      return acc;
    },
    { done: 0, missed: 0 },
  );
  return (
    <div className="chart-card reveal" style={vars({ '--i': 7 })}>
      <CardHeader
        icon={<CalendarDays size={18} color="var(--text-muted)" />}
        title={t('today.plan.title')}
        subtitle={
          <>
            <span className="ex-plan-key"><i className="ex-plan-dot ex-plan-dot--done" />{t('today.plan.done', { n: counts.done })}</span> ·{' '}
            <span className="ex-plan-key"><i className="ex-plan-dot ex-plan-dot--missed" />{t('today.plan.missed', { n: counts.missed })}</span> ·{' '}
            <span className="ex-plan-key"><i className="ex-plan-dot" />{t('today.plan.rest')}</span> ·{' '}
            <span className="ex-plan-key"><i className="ex-plan-dot ex-plan-dot--future" />{t('today.plan.future')}</span> · {t('today.plan.todayKey')}
          </>
        }
      />
      {plan.length === 0 ? (
        <Empty>{t('today.plan.empty')}</Empty>
      ) : (
        <div className="ex-plan">
          {plan.map((p) => {
            const future = p.date > today;
            const status = future ? ' ex-plan-dot--future' : p.done === true ? ' ex-plan-dot--done' : p.done === false ? ' ex-plan-dot--missed' : '';
            const chipCls = `ex-plan-chip${future ? ' ex-plan-chip--future' : ''}${p.date === today ? ' ex-plan-chip--today' : ''}`;
            const day = parseDay(p.date);
            return (
              <div
                key={p.date}
                className={chipCls}
                title={`${fmtDate(p.date)} · ${kindLabel(p.kind)} · ${p.title}${p.activity_ids.length ? ` · ${t('today.plan.activities', { n: p.activity_ids.length })}` : ''}`}
              >
                <div className="ex-plan-day">
                  <span className={`ex-plan-dot${status}`} aria-hidden />
                  {fmtWeekday(day)} {fmtDayMonth(p.date)}
                </div>
                <div className="ex-plan-title">{p.title}</div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

// ── Main ─────────────────────────────────────────────────────────────────────

function LoadingSkeleton() {
  const { t } = useTranslation();
  return (
    <div className="ex-stack" aria-busy="true" aria-label={t('today.loading')}>
      <div className="chart-card">
        <div className="skeleton ex-skel-line" style={{ width: '40%' }} />
        <div className="ex-hero">
          <div className="skeleton ex-skel-ring" />
          <div className="ex-tiles">
            {Array.from({ length: 6 }, (_, i) => <div key={i} className="skeleton ex-skel-tile" />)}
          </div>
        </div>
        <div className="skeleton ex-skel-tile" />
      </div>
      <div className="chart-card"><div className="skeleton ex-skel-tile" /></div>
      <div className="chart-card">
        {Array.from({ length: 5 }, (_, i) => <div key={i} className="skeleton ex-skel-line" />)}
      </div>
    </div>
  );
}

export function ExerciseTab({ theme, onOpenSettings, onOpenCoach, onOpenEcg }: {
  theme: ThemeName;
  onOpenSettings: (section?: string) => void;
  onOpenCoach: () => void;
  onOpenEcg: (ecgId: string) => void;
}) {
  const { t } = useTranslation();
  const { data, isLoading, isError, error } = useQuery({
    queryKey: ['exerciseDashboard', 28],
    queryFn: () => api.exerciseDashboard(28),
  });
  // Shared by the workout detail and running-form cards.
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const selected = data ? data.workouts.find((x) => x.id === selectedId) ?? data.workouts[0] ?? null : null;

  return (
    <div className="ex-stack">
      <SyncBar />
      <ScreeningBanner onOpen={() => onOpenSettings('screening')} />
      {isLoading && <LoadingSkeleton />}
      {isError && (
        <div className="chart-card" role="alert" style={{ color: 'var(--bad)' }}>{t('today.loadError', { error: errorText(error) })}</div>
      )}
      {data && (
        <>
          <TodayCard data={data} onOpenEcg={onOpenEcg} />
          <WeekStrip data={data} />
          <AiCoachCard onOpenSettings={onOpenSettings} onOpenCoach={onOpenCoach} />
          <WorkoutCard data={data} selectedId={selectedId} onSelect={setSelectedId} />
          <RunFormCard data={data} theme={theme} workout={selected} />
          <EfficiencyCard data={data} theme={theme} />
          <DailyCard data={data} theme={theme} />
          <WhoMinutesCard data={data} theme={theme} />
          <WeeklyCard data={data} theme={theme} />
          <PlanStrip data={data} />
        </>
      )}
    </div>
  );
}
