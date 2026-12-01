import { useMutation, useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { ChevronRight, Send, UserRound } from 'lucide-react';
import { api, canPush, errorText, kindSport, type PlanData, type PlanDay, type Sport, type WorkoutDef, type WorkoutStep } from '../api';
import i18n from '../i18n';
import { fmtDate, fmtNum, fmtSeconds, fmtWeekdayDayMonth } from '../i18n/format';
import { Empty } from './exercise/shared';
import { SCREENING_KEY, ScreeningBanner } from './ScreeningForm';

// Runs and rides sit on the effort ramp, rest is recovery, everything else neutral; the label (`plan.kind.*`) carries the kind.
export const KIND_COLOR: Record<PlanDay['kind'], string> = {
  rest: 'var(--data-recovery)',
  walk: 'var(--data-neutral)',
  strength: 'var(--data-neutral)',
  run: 'var(--effort-3)',
  long: 'var(--brand)',
  test: 'var(--brand)',
  ride: 'var(--effort-3)',
  long_ride: 'var(--brand)',
  ride_test: 'var(--brand)',
};

function groupByWeek(days: PlanDay[]): PlanDay[][] {
  const weeks: PlanDay[][] = [];
  for (const d of days) {
    if (weeks.length === 0 || d.weekday === 'Mon') weeks.push([]);
    weeks[weeks.length - 1].push(d);
  }
  return weeks;
}

/** Weeks from the current one on, in date order, and finished weeks, most recent first. */
function splitWeeks(days: PlanDay[], today: string): { upcoming: PlanDay[][]; past: PlanDay[][] } {
  const weeks = groupByWeek(days);
  const upcoming = weeks.filter((w) => w[w.length - 1].date >= today);
  const past = weeks.filter((w) => w[w.length - 1].date < today).reverse();
  return { upcoming, past };
}

function WeekCard({ week, today }: { week: PlanDay[]; today: string }) {
  const { t } = useTranslation();
  const from = fmtDate(week[0].date);
  const to = fmtDate(week[week.length - 1].date);
  return (
    <section className="chart-card" aria-label={t('plan.weekRange', { from, to })}>
      <div className="chart-header">
        <div className="chart-title-group">
          <h2 className="num">{from} → {to}</h2>
        </div>
      </div>
      <div style={{ display: 'flex', flexDirection: 'column', gap: '6px' }}>
        {week.map((d) => {
          const color = KIND_COLOR[d.kind];
          const isToday = d.date === today;
          return (
            <div
              key={d.date}
              className="activity-item-card"
              aria-current={isToday ? 'date' : undefined}
              style={{
                display: 'grid',
                gridTemplateColumns: '110px 90px 1fr 70px',
                alignItems: 'center',
                gap: '12px',
                borderLeft: `4px solid ${color}`,
                outline: isToday ? '2px solid var(--brand)' : undefined,
                opacity: d.date < today ? 0.55 : undefined,
              }}
            >
              <span className="activity-date">{fmtWeekdayDayMonth(d.date)}</span>
              <span className="badge" style={{ borderColor: color, color: 'var(--text)' }}>{t(`plan.kind.${d.kind}`)}</span>
              <span>
                <div className="activity-title">{d.title}</div>
                {d.detail && <div className="chart-subtitle">{d.detail}</div>}
              </span>
              <span className="chart-subtitle num">{d.est_min ? `~${d.est_min}′` : ''}</span>
            </div>
          );
        })}
      </div>
    </section>
  );
}

/** Local calendar date `YYYY-MM-DD`. */
export function localToday(): string {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

function stepText(step: WorkoutStep, sport: Sport): string {
  if (step.type === 'repeat') return `(${step.steps.map((s) => stepText(s, sport)).join(' + ')}) × ${step.iterations}`;
  const label = step.type === 'interval' && sport === 'ride' ? i18n.t('plan.step.ride') : i18n.t(`plan.step.${step.type}`);
  return `${label} ${fmtSeconds(step.seconds)}${step.hr ? ` @ ${step.hr.low}–${step.hr.high}` : ''}`;
}

function WorkoutLibrary({ workouts }: { workouts: WorkoutDef[] }) {
  const { t } = useTranslation();
  return (
    <div className="chart-card">
      <div className="chart-header">
        <div className="chart-title-group">
          <h2>{t('plan.library.title')}</h2>
          <p className="chart-subtitle">{t('plan.library.subtitle')}</p>
        </div>
      </div>
      <div className="table-wrap">
        <table className="data-table">
          <thead>
            <tr>
              <th className="l">Workout</th>
              <th className="l">{t('plan.library.steps')}</th>
            </tr>
          </thead>
          <tbody>
            {workouts.map((w) => (
              <tr key={w.key}>
                <td className="l" style={{ fontWeight: 600 }}>{w.name}</td>
                <td className="l" style={{ whiteSpace: 'normal' }}>{w.steps.map((s) => stepText(s, w.sport)).join(' → ')}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

/** Why there is no Ride plan yet, with the way to Profile. */
export function RideZonesNeeded({ onOpenSettings }: { onOpenSettings: () => void }) {
  const { t } = useTranslation();
  return (
    <div className="notice notice-warn" role="status">
      <p style={{ marginBottom: 8 }}>{t('plan.ride.needsZones')}</p>
      <button type="button" className="btn" onClick={onOpenSettings}>
        <UserRound size={16} aria-hidden />{t('plan.ride.openProfile')}
      </button>
    </div>
  );
}

/** The plan's subtitle: the HR rules of the Sport(s) it trains. */
function planSubtitle(data: PlanData): string {
  const hasRun = data.days.some((d) => kindSport(d.kind) === 'run');
  const ride = data.sport.ride_zones;
  const hasRide = data.days.some((d) => kindSport(d.kind) === 'ride');
  const parts = [];
  if (hasRun || !hasRide) parts.push(i18n.t('plan.subtitle'));
  if (hasRide && ride) parts.push(i18n.t('plan.ride.subtitle', { low: ride.easy_low, high: ride.easy_high, stop: ride.stop }));
  return parts.join(' · ');
}

export function TrainingTab({ onOpenSettings }: { onOpenSettings: (section?: string) => void }) {
  const { t } = useTranslation();
  const { data, isLoading, isError, error } = useQuery({ queryKey: ['plan'], queryFn: api.planGet });
  const { data: onboarding } = useQuery({ queryKey: ['onboarding'], queryFn: api.onboardingStatus });
  const { data: screening } = useQuery({ queryKey: SCREENING_KEY, queryFn: api.screeningStatus });
  const push = useMutation({ mutationFn: api.planPushGarmin });

  if (isError) return <div className="chart-card" role="alert" style={{ color: 'var(--bad)' }}>{t('plan.loadError', { error: errorText(error) })}</div>;
  if (isLoading || !data) return <div className="chart-card" aria-busy="true">{t('plan.loading')}</div>;
  if (data.days.length === 0) {
    const rideWaits = data.sport.primary === 'ride' && !data.sport.ride_zones;
    return (
      <div style={{ display: 'flex', flexDirection: 'column', gap: '16px' }}>
        <ScreeningBanner onOpen={() => onOpenSettings('screening')} />
        <div className="chart-card">
          <Empty>{t('plan.empty')}</Empty>
          {rideWaits && <RideZonesNeeded onOpenSettings={onOpenSettings} />}
        </div>
      </div>
    );
  }

  const today = localToday();
  const { upcoming, past } = splitWeeks(data.days, today);
  const runCount = data.days.filter((d) => d.workout_key).length;
  const hasRide = data.days.some((d) => kindSport(d.kind) === 'ride');
  const loggedIn = canPush(onboarding?.garmin);
  // Off while the latest Screening forbids training.
  const screeningBlocks = screening?.decision.push_allowed === false;
  const r = push.data;

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '16px' }}>
      <ScreeningBanner onOpen={() => onOpenSettings('screening')} />
      <div className="chart-card">
        <div className="chart-header">
          <div className="chart-title-group">
            <h2>{t('plan.title', { days: fmtNum(data.days.length) })}</h2>
            <p className="chart-subtitle">{planSubtitle(data)}</p>
          </div>
          <button
            className="btn-primary"
            disabled={push.isPending || (loggedIn && screeningBlocks)}
            aria-busy={push.isPending}
            onClick={() => (loggedIn ? push.mutate() : onOpenSettings())}
          >
            <Send size={16} aria-hidden />
            {!loggedIn
              ? t('plan.push.loginFirst')
              : push.isPending
                ? t('plan.push.sending')
                : t('plan.push.send', { n: runCount })}
          </button>
        </div>
        {hasRide && <p className="chart-subtitle">{t('plan.ride.edgeNote')}</p>}
        {data.sport.primary === 'ride' && !data.sport.ride_zones && <RideZonesNeeded onOpenSettings={onOpenSettings} />}
        {onboarding && !loggedIn && (
          <p className="chart-subtitle" style={{ color: 'var(--warn)' }}>{t('plan.push.keyReadOnly')}</p>
        )}
        {r && (
          <p className="chart-subtitle" style={{ color: 'var(--good)' }} role="status">
            {[
              t('plan.push.result.uploaded', { n: r.uploaded }),
              t('plan.push.result.reused', { n: r.reused }),
              r.replaced > 0 && t('plan.push.result.replaced', { n: r.replaced }),
              t('plan.push.result.scheduled', { n: r.scheduled }),
              r.already_scheduled > 0 && t('plan.push.result.alreadyScheduled', { n: r.already_scheduled }),
              r.unscheduled > 0 && t('plan.push.result.unscheduled', { n: r.unscheduled }),
            ]
              .filter(Boolean)
              .join(' · ')}{' '}
            → {t('plan.push.result.next')}
          </p>
        )}
        {push.isError && (
          <p className="chart-subtitle" style={{ color: 'var(--bad)' }} role="alert">{errorText(push.error, { screening_blocks: t('screening.banner.blocked') })}</p>
        )}
      </div>

      {upcoming.map((week) => (
        <WeekCard key={week[0].date} week={week} today={today} />
      ))}

      {past.length > 0 && (
        <details className="plan-past" open={upcoming.length === 0}>
          <summary className="chart-card">
            <ChevronRight size={16} aria-hidden />
            {t('plan.pastWeeks', { n: past.length })}
          </summary>
          <div style={{ display: 'flex', flexDirection: 'column', gap: '16px', marginTop: '16px' }}>
            {past.map((week) => (
              <WeekCard key={week[0].date} week={week} today={today} />
            ))}
          </div>
        </details>
      )}

      {data.workouts.length > 0 && <WorkoutLibrary workouts={data.workouts} />}
    </div>
  );
}
