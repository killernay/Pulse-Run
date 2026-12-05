import React, { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { BatteryCharging, Heart, HeartPulse, Moon } from 'lucide-react';
import { api, errorText, type Recovery, type RecoveryDay } from '../api';
import { PlotlyChart } from '../components/PlotlyChart';
import { CardHeader, CountUp, Empty, vars } from '../components/exercise/shared';
import { fmtDayMonth, fmtNum, unit } from '../i18n/format';
import { THEMES, type ThemeName } from '../theme/tokens';
import { EcgCard, type EcgFocus } from '../features/ecg/EcgCard';

const PRESETS = [30, 90];

/** Latest non-null value and the mean of the 7 days before it. */
function latestWithBaseline(days: RecoveryDay[], key: keyof Omit<RecoveryDay, 'date'>) {
  let i = days.length - 1;
  while (i >= 0 && days[i][key] == null) i--;
  if (i < 0) return { value: null, date: null, baseline: null };
  const prior = days.slice(Math.max(0, i - 7), i).map((d) => d[key]).filter((v): v is number => v != null);
  return {
    value: days[i][key],
    date: days[i].date,
    baseline: prior.length ? prior.reduce((a, b) => a + b, 0) / prior.length : null,
  };
}

function Kpi({ icon, label, unit: u, keyName, days, digits = 0, index }: {
  icon: React.ReactNode; label: string; unit?: string; keyName: keyof Omit<RecoveryDay, 'date'>; days: RecoveryDay[]; digits?: number; index: number;
}) {
  const { t } = useTranslation();
  const k = latestWithBaseline(days, keyName);
  return (
    <div className="kpi reveal" style={vars({ '--i': index })}>
      <span className="eyebrow" style={{ display: 'flex', alignItems: 'center', gap: 6 }}>{icon}{label}</span>
      <span className="kpi-value">
        <CountUp value={k.value} digits={digits} />
        {k.value != null && u && <span className="kpi-unit"> {u}</span>}
      </span>
      <span className="kpi-sub">
        {k.value == null
          ? t('recovery.kpi.noData')
          : t('recovery.kpi.sub', { date: fmtDayMonth(k.date), avg: fmtNum(k.baseline, digits) })}
      </span>
    </div>
  );
}

function HeartSleepCard({ data, theme }: { data: Recovery; theme: ThemeName }) {
  const { t } = useTranslation();
  const tok = THEMES[theme];
  const d = data.daily;
  const x = d.map((r) => r.date);
  const has = d.some((r) => r.rhr != null || r.hrv != null || r.sleep_score != null);
  return (
    <section className="chart-card reveal" style={vars({ '--i': 5 })}>
      <CardHeader
        icon={<HeartPulse size={18} color="var(--text-muted)" />}
        title={t('recovery.heart.title')}
        subtitle={t('recovery.heart.subtitle')}
      />
      {!has ? (
        <Empty>{t('recovery.heart.empty')}</Empty>
      ) : (
        <PlotlyChart
          theme={theme}
          height={300}
          label={t('recovery.heart.chart')}
          data={[
            { type: 'scatter', mode: 'lines+markers', name: `RHR (${unit('bpm')})`, x, y: d.map((r) => r.rhr), line: { color: tok.dataRecovery, width: 2 }, marker: { size: 5 } },
            { type: 'scatter', mode: 'lines+markers', name: `HRV (${unit('ms')})`, x, y: d.map((r) => r.hrv), line: { color: tok.dataRecovery, width: 2, dash: 'dot' }, marker: { size: 5, symbol: 'circle-open' } },
            { type: 'scatter', mode: 'lines+markers', name: 'Sleep score', x, y: d.map((r) => r.sleep_score), yaxis: 'y2', line: { color: tok.dataNeutral, width: 1.5, dash: 'dash' }, marker: { size: 4 } },
          ]}
          layout={{
            xaxis: { type: 'date' },
            yaxis: { title: { text: `${unit('bpm')} / ${unit('ms')}` }, rangemode: 'normal' },
            yaxis2: { overlaying: 'y', side: 'right', range: [0, 100], showgrid: false, title: { text: t('recovery.score') } },
            margin: { l: 52, r: 48, t: 16, b: 40 },
          }}
        />
      )}
    </section>
  );
}

const STAGES = ['deep_h', 'rem_h', 'light_h', 'awake_h'] as const;

function SleepStagesCard({ data, theme }: { data: Recovery; theme: ThemeName }) {
  const { t } = useTranslation();
  const tok = THEMES[theme];
  const nights = data.sleep_nights.filter((n) => n.deep_h != null || n.rem_h != null || n.light_h != null);
  const x = nights.map((n) => n.night);
  // Bottom → top: deep, REM, light, awake (recovery ramp, strongest at the base).
  const color = { deep_h: tok.recoveryRamp[3], rem_h: tok.recoveryRamp[2], light_h: tok.recoveryRamp[1], awake_h: tok.recoveryRamp[0] };
  return (
    <section className="chart-card reveal" style={vars({ '--i': 6 })}>
      <CardHeader
        icon={<Moon size={18} color="var(--text-muted)" />}
        title={t('recovery.stages.title')}
        subtitle={t('recovery.stages.subtitle')}
      />
      {nights.length === 0 ? (
        <Empty>{t('recovery.stages.empty')}</Empty>
      ) : (
        <PlotlyChart
          theme={theme}
          height={280}
          label={t('recovery.stages.chart')}
          data={STAGES.map((key) => {
            const name = t(`recovery.stages.${key}`);
            return {
              type: 'bar',
              name,
              x,
              y: nights.map((n) => (n[key] == null ? null : Number(n[key]!.toFixed(2)))),
              marker: { color: color[key] },
              hovertemplate: `${name} %{y:.1f} ${unit('h')}<extra></extra>`,
            };
          })}
          layout={{
            barmode: 'stack',
            bargap: 0.25,
            xaxis: { type: 'date' },
            yaxis: { title: { text: unit('h') }, rangemode: 'tozero' },
            margin: { l: 48, r: 16, t: 16, b: 40 },
          }}
        />
      )}
    </section>
  );
}

function ReadinessCard({ data, theme }: { data: Recovery; theme: ThemeName }) {
  const { t } = useTranslation();
  const tok = THEMES[theme];
  const d = data.daily;
  const x = d.map((r) => r.date);
  const has = d.some((r) => r.readiness != null || r.body_battery_high != null);
  return (
    <section className="chart-card reveal" style={vars({ '--i': 7 })}>
      <CardHeader
        icon={<BatteryCharging size={18} color="var(--text-muted)" />}
        title={t('recovery.readiness.title')}
        subtitle={t('recovery.readiness.subtitle')}
      />
      {!has ? (
        <Empty>{t('recovery.readiness.empty')}</Empty>
      ) : (
        <PlotlyChart
          theme={theme}
          height={260}
          label={t('recovery.readiness.chart')}
          data={[
            { type: 'bar', name: 'Body Battery', x, y: d.map((r) => r.body_battery_high), marker: { color: tok.recoveryRamp[1] } },
            { type: 'scatter', mode: 'lines+markers', name: 'Readiness', x, y: d.map((r) => r.readiness), line: { color: tok.dataNeutral, width: 2 }, marker: { size: 5 } },
          ]}
          layout={{
            xaxis: { type: 'date' },
            yaxis: { range: [0, 100], title: { text: t('recovery.score') } },
            shapes: [{ type: 'line', xref: 'paper', x0: 0, x1: 1, y0: 50, y1: 50, line: { color: tok.textSubtle, width: 1, dash: 'dash' } }],
            margin: { l: 48, r: 16, t: 16, b: 40 },
          }}
        />
      )}
    </section>
  );
}

export function RecoveryPage({ theme, ecgFocus, onOpenSettings }: {
  theme: ThemeName;
  /** Show this ECG and scroll to its card (Today's ECG tile). */
  ecgFocus: EcgFocus | null;
  onOpenSettings: (section?: string) => void;
}) {
  const { t } = useTranslation();
  const [days, setDays] = useState(30);
  const { data, isLoading, isError, error } = useQuery({ queryKey: ['recovery', days], queryFn: () => api.recovery(days) });

  return (
    <>
      <div className="no-print" style={{ display: 'flex', gap: 8 }} role="group" aria-label={t('common.period')}>
        {PRESETS.map((p) => (
          <button key={p} type="button" className={`preset-btn${days === p ? ' active' : ''}`} aria-pressed={days === p} onClick={() => setDays(p)}>
            {t('common.nDays', { n: p })}
          </button>
        ))}
      </div>
      {isError && <div className="chart-card" role="alert" style={{ color: 'var(--bad)' }}>{t('recovery.loadError', { error: errorText(error) })}</div>}
      {isLoading && (
        <div aria-busy="true" aria-label={t('common.loading')} style={{ display: 'flex', flexDirection: 'column', gap: 16 }}>
          <div className="kpis">{Array.from({ length: 5 }, (_, i) => <div key={i} className="skeleton" style={{ height: 104 }} />)}</div>
          <div className="skeleton" style={{ height: 340 }} />
        </div>
      )}
      {data && (
        <>
          <div className="kpis">
            <Kpi index={0} icon={<Heart size={14} />} label="RHR" unit={unit('bpm')} keyName="rhr" days={data.daily} />
            <Kpi index={1} icon={<HeartPulse size={14} />} label="HRV" unit={unit('ms')} keyName="hrv" days={data.daily} />
            <Kpi index={2} icon={<Moon size={14} />} label={t('recovery.kpi.sleep')} unit={unit('h')} keyName="sleep_hours" days={data.daily} digits={1} />
            <Kpi index={3} icon={<Moon size={14} />} label="Sleep score" keyName="sleep_score" days={data.daily} />
            <Kpi index={4} icon={<BatteryCharging size={14} />} label="Body Battery" keyName="body_battery_high" days={data.daily} />
          </div>
          <HeartSleepCard data={data} theme={theme} />
          <SleepStagesCard data={data} theme={theme} />
          <ReadinessCard data={data} theme={theme} />
        </>
      )}
      <EcgCard focus={ecgFocus} settled={!isLoading} onOpenSettings={onOpenSettings} />
    </>
  );
}
