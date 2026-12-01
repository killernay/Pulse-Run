import React, { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { Printer } from 'lucide-react';
import { api, errorText, printPage, type DoctorReport, type ScreeningStatus } from '../api';
import { fmtNumMax } from '../i18n/format';
import { zoneSourceText } from './ProfileForm';

// Finding levels map onto status colours: action → bad, watch → warn, info → neutral.
const LEVEL_COLOR: Record<string, string> = { action: 'var(--bad)', watch: 'var(--warn)', info: 'var(--text-muted)' };

const cell: React.CSSProperties = { padding: '4px 8px', borderBottom: '1px solid var(--border)', textAlign: 'left' };

function Table({ head, rows }: { head: string[]; rows: React.ReactNode[][] }) {
  return (
    <table style={{ width: '100%', borderCollapse: 'collapse', fontSize: 13 }}>
      <thead>
        <tr>{head.map((h) => <th key={h} style={{ ...cell, fontWeight: 600 }}>{h}</th>)}</tr>
      </thead>
      <tbody>
        {rows.map((r, i) => (
          <tr key={i}>{r.map((c, j) => <td key={j} style={cell}>{c ?? '—'}</td>)}</tr>
        ))}
      </tbody>
    </table>
  );
}

type LabResults = NonNullable<DoctorReport['lab_results']>;

function fmtRef(low: number | null, high: number | null): string {
  if (low != null && high != null) return `${low}–${high}`;
  if (high != null) return `< ${high}`;
  if (low != null) return `> ${low}`;
  return '—';
}

function LabSection({ labs }: { labs: LabResults }) {
  const { t } = useTranslation();
  return (
    <Section title={t('doctor.labs.title', { date: labs.collected_on, source: labs.source })}>
      <Table
        head={[t('doctor.labs.test'), t('doctor.labs.result'), t('doctor.labs.reference'), t('doctor.labs.flag'), t('doctor.labs.previous')]}
        rows={labs.results.map((x) => [
          x.name,
          <span style={{ fontWeight: x.flag ? 700 : 400, color: x.flag ? LEVEL_COLOR.action : undefined }}>
            {fmtNumMax(x.value, 3)} {x.unit}
          </span>,
          fmtRef(x.ref_low, x.ref_high),
          x.flag && <span style={{ color: LEVEL_COLOR.action, fontWeight: 700 }}>{x.flag}</span>,
          x.previous && `${fmtNumMax(x.previous.value, 3)} (${x.previous.date})${x.previous.value < x.value ? ' ↑' : x.previous.value > x.value ? ' ↓' : ''}`,
        ])}
      />
      {labs.notes.length > 0 && (
        <ul style={{ fontSize: 13, paddingLeft: 18, margin: '10px 0 0' }}>{labs.notes.map((n) => <li key={n}>{n}</li>)}</ul>
      )}
    </Section>
  );
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className="chart-card report-section">
      <h2 style={{ marginBottom: 8 }}>{title}</h2>
      {children}
    </div>
  );
}

export function DoctorReportTab() {
  const { t } = useTranslation();
  const [days, setDays] = useState(30);
  const { data: r, isLoading, isError, error } = useQuery({ queryKey: ['doctorReport', days], queryFn: () => api.doctorReport(days) });

  if (isError) return <div className="chart-card" role="alert" style={{ color: 'var(--bad)' }}>{t('doctor.loadError', { error: errorText(error) })}</div>;
  if (isLoading || !r) return <div className="chart-card" aria-busy="true">{t('doctor.loading')}</div>;

  const p = r.patient;
  const v = r.vitals;
  const tot = r.totals;

  return (
    <div className="doctor-report" style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
      <div className="chart-card no-print" style={{ flexDirection: 'row', gap: 8, alignItems: 'center' }}>
        {[30, 90].map((d) => (
          <button key={d} className={`preset-btn ${days === d ? 'active' : ''}`} aria-pressed={days === d} onClick={() => setDays(d)}>
            {t('common.nDays', { n: d })}
          </button>
        ))}
        <span style={{ flex: 1 }} />
        <button className="btn-primary" onClick={() => void printPage()}>
          <Printer size={16} aria-hidden /> {t('doctor.print')}
        </button>
      </div>

      <Section title={t('doctor.summary.title', { start: r.period.start, end: r.period.end })}>
        <p style={{ fontSize: 13 }}>
          <b>{p.display_name}</b>{p.birth_date ? ` · ${t('doctor.summary.dob', { date: p.birth_date })}` : ''} · {(p.conditions || []).join(', ')}
          <br />
          {t('doctor.summary.medications', { list: (p.medications || []).map((m) => m.name).join(' · ') })}
          <br />
          {t('doctor.summary.zones', {
            easy: p.hr_zones?.easy?.join('–'),
            talk: p.hr_zones?.talk_test_break,
            stop: p.hr_zones?.stop_alert,
          })}
          {p.hr_zones?.source && ` · ${zoneSourceText(p.hr_zones.source)}`}
          {p.ride_zones && (
            <>
              <br />
              {p.ride_zones.same_as_run
                ? t('doctor.summary.rideSame', { easy: p.ride_zones.easy?.join('–'), stop: p.ride_zones.stop_alert })
                : t('doctor.summary.rideZones', { easy: p.ride_zones.easy?.join('–'), alert: p.ride_zones.alert_high, stop: p.ride_zones.stop_alert })}
              {!p.ride_zones.same_as_run && p.ride_zones.source && ` · ${zoneSourceText(p.ride_zones.source)}`}
            </>
          )}
          <br />
          <span style={{ color: 'var(--text-muted)' }}>{t('doctor.summary.generated', { at: r.generated_at })}</span>
        </p>
      </Section>

      <ScreeningReport s={r.screening} />

      <Section title={t('doctor.findings')}>
        <ul style={{ fontSize: 13, paddingLeft: 18, margin: 0 }}>
          {r.findings.map((f, i) => (
            <li key={i} style={{ marginBottom: 4 }}>
              <b style={{ color: LEVEL_COLOR[f.level] }}>{f.level.toUpperCase()}</b> · {f.text}
            </li>
          ))}
        </ul>
      </Section>

      <Section title={t('doctor.dose.title', { min: tot.weekly_avg_min })}>
        <p style={{ fontSize: 13, marginBottom: 8 }}>
          {t('doctor.dose.totals', {
            sessions: tot.sessions,
            total: tot.total_min,
            run: tot.run_min,
            walk: tot.walk_min,
            ride: tot.ride_min,
            other: tot.other_min,
            km: tot.km,
          })}
        </p>
        <Table
          head={[
            t('doctor.dose.week'),
            t('doctor.dose.sessions'),
            t('doctor.dose.runMin'),
            t('doctor.dose.walkMin'),
            t('doctor.dose.rideMin'),
            t('doctor.dose.otherMin'),
            'km',
            t('doctor.avgHr'),
            t('doctor.maxHr'),
            t('doctor.dose.stepsPerDay'),
          ]}
          rows={r.weeks.map((w) => [w.week, w.sessions, w.run_min, w.walk_min, w.ride_min, w.other_min, w.km, w.avg_hr, w.max_hr, w.steps_per_day == null ? null : fmtNumMax(w.steps_per_day, 0)])}
        />
      </Section>

      <Section title={t('doctor.sessions.title')}>
        <Table
          head={[
            t('doctor.sessions.date'),
            t('doctor.sessions.time'),
            t('doctor.sessions.type'),
            t('doctor.sessions.loggedAs'),
            t('doctor.sessions.min'),
            'km',
            t('doctor.avgHr'),
            t('doctor.maxHr'),
            'Cadence',
            t('doctor.sessions.device'),
          ]}
          rows={r.sessions.map((s) => [s.date, s.time, s.kind, s.logged_as, s.minutes, s.km, s.avg_hr && Math.round(s.avg_hr), s.max_hr && Math.round(s.max_hr), s.cadence, s.source])}
        />
      </Section>

      <Section title={t('doctor.rhythm.title')}>
        <p style={{ fontSize: 13 }}>
          {t('doctor.rhythm.ecgCounts', {
            list: Object.entries(r.rhythm.ecg_counts_6mo).map(([k, n]) => `${k} ${n}`).join(' · ') || t('doctor.rhythm.none'),
          })}
        </p>
        <Table
          head={[t('doctor.rhythm.ecgPeriod'), t('doctor.rhythm.classification')]}
          rows={r.rhythm.ecgs_in_period.map((e) => [e.recorded_at.replace('T', ' ').slice(0, 16), e.classification])}
        />
        {r.rhythm.af_burden_6mo.length > 0 && (
          <p style={{ fontSize: 13, marginTop: 8 }}>
            {t('doctor.rhythm.afBurden', { list: r.rhythm.af_burden_6mo.map((b) => `${b.week_start.slice(5)} ${b.pct}%`).join(' · ') })}
          </p>
        )}
      </Section>

      <Section title={t('doctor.vitals.title')}>
        <Table
          head={[t('doctor.vitals.measure'), t('doctor.vitals.period'), t('doctor.vitals.prior')]}
          rows={[
            [t('doctor.vitals.restingHr'), v.resting_hr.period, v.resting_hr.prior_90d],
            [t('doctor.vitals.walkingHr'), v.walking_hr.period, v.walking_hr.prior_90d],
            [t('doctor.vitals.weight'), v.weight_kg.last && `${v.weight_kg.last[1]} (${v.weight_kg.last[0]})`, v.weight_kg.first && `${v.weight_kg.first[1]} (${v.weight_kg.first[0]})`],
            [t('doctor.vitals.spo2'), v.spo2_min_pct, ''],
            [t('doctor.vitals.sleep'), v.sleep_avg_h, ''],
          ]}
        />
      </Section>

      {r.lab_results && <LabSection labs={r.lab_results} />}

      <Section title={t('doctor.adjustments')}>
        <ul style={{ fontSize: 13, paddingLeft: 18, margin: 0 }}>{r.adjustments.map((a: string) => <li key={a}>{a}</li>)}</ul>
      </Section>

      <Section title={t('doctor.questions')}>
        <ol style={{ fontSize: 13, paddingLeft: 18, margin: 0 }}>{r.questions.map((q: string) => <li key={q}>{q}</li>)}</ol>
      </Section>

      <Section title={t('doctor.monitoring.title')}>
        <Table
          head={[t('doctor.labs.test'), t('doctor.monitoring.reason'), t('doctor.monitoring.last')]}
          rows={r.labs_to_discuss.map((l) => [l.test, l.why, l.last])}
        />
      </Section>

      <Section title={t('doctor.notes.title')}>
        <div style={{ fontSize: 13, lineHeight: '28px' }}>
          {t('doctor.notes.limit')} &nbsp; {t('doctor.notes.intervals')}
          <br />{t('doctor.notes.labs')}
          <br />{t('doctor.notes.next')} &nbsp; {t('doctor.notes.signature')}
        </div>
      </Section>
    </div>
  );
}

/** Pre-exercise screening: date, answers, result and the doctor's OK. */
function ScreeningReport({ s }: { s: ScreeningStatus | null }) {
  const { t } = useTranslation();
  const latest = s?.latest;
  const list = (items: string[]) => (items.length ? items.join(', ') : t('screening.report.none'));
  return (
    <Section title={t('screening.report.title')}>
      {!s || !latest ? (
        <p style={{ fontSize: 13 }}>{t('screening.report.never')}</p>
      ) : (
        <p style={{ fontSize: 13 }}>
          {t('screening.report.answered', { date: latest.day })}
          <br />
          {t('screening.report.active', { answer: t(latest.answers.active ? 'screening.yes' : 'screening.no') })}
          {' · '}
          {t('screening.report.conditions', { list: list(latest.answers.conditions.map((k) => t(`screening.condition.${k}`))) })}
          <br />
          {t('screening.report.symptoms', { list: list(latest.answers.symptoms.map((k) => t(`screening.symptom.${k}`))) })}
          <br />
          {t('screening.report.advisory', { list: list(latest.answers.advisory.map((k) => t(`screening.advisory.${k}`))) })}
          {' · '}
          {t('screening.report.intensity', { level: t(`screening.intensity.${latest.answers.intensity}`) })}
          <br />
          {t('screening.report.outcome', { outcome: t(`screening.outcome.${latest.outcome}`) })}
          {latest.new_symptom && ` · ${t('screening.report.newSymptom')}`}
          {s.decision.headline && <> · {t('screening.report.now', { headline: t(`screening.headline.${s.decision.headline}`) })}</>}
          <br />
          {!s.clearance
            ? t('screening.settings.clearanceNone')
            : t('screening.report.clearance', { date: s.clearance.day, until: s.clearance.expires })}
          {s.clearance?.expired && ` · ${t('screening.report.expired')}`}
          {s.clearance?.symptoms_changed && ` · ${t('screening.report.changed')}`}
          <br />
          <span style={{ color: 'var(--text-muted)' }}>{t('screening.report.basis')}</span>
        </p>
      )}
    </Section>
  );
}
