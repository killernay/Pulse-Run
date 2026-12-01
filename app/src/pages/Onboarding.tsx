import React, { useEffect, useRef, useState } from 'react';
import { useMutation, useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { Activity, Check, Send } from 'lucide-react';
import { api, canPush, errorText, kindSport, type OnboardingStatus, type ScreeningUpdated, type SyncStart } from '../api';
import { GarminConnect } from '../components/GarminConnect';
import { ProfileForm } from '../components/ProfileForm';
import { SCREENING_KEY, ScreeningForm, ScreeningResult } from '../components/ScreeningForm';
import { KIND_COLOR, localToday, RideZonesNeeded } from '../components/TrainingTab';
import { SportPicker } from '../components/SportPicker';
import { fmtWeekdayDayMonth } from '../i18n/format';
import { LanguageSelect } from '../i18n/LanguageSelect';
import { isSyncFailure, syncMessageText, useSyncStatus } from '../sync';

const STEPS = ['garmin', 'profile', 'screening', 'plan', 'sync'] as const;

function firstStep(s: OnboardingStatus): number {
  if (s.garmin === 'none') return 0;
  if (!s.profile_set) return 1;
  return 2;
}

function StepHead({ title, sub, headingRef }: { title: string; sub: string; headingRef: React.RefObject<HTMLHeadingElement> }) {
  return (
    <div className="chart-title-group">
      <h2 ref={headingRef} tabIndex={-1} style={{ outline: 'none' }}>{title}</h2>
      <p className="chart-subtitle">{sub}</p>
    </div>
  );
}

/** The Screening comes before the plan: no plan is created until a submitted Screening allows one. */
function ScreeningStep({ onPlan, onSkipPlan, onBack, headingRef }: {
  onPlan: () => void; onSkipPlan: () => void; onBack: () => void; headingRef: React.RefObject<HTMLHeadingElement>;
}) {
  const { t } = useTranslation();
  const { data, isLoading, isError, error } = useQuery({ queryKey: SCREENING_KEY, queryFn: api.screeningStatus });
  const [done, setDone] = useState<ScreeningUpdated | null>(null);
  // The cache, not `done`: recording the doctor's OK under the result updates it after submitting.
  const status = data ?? done?.status;

  return (
    <section className="chart-card">
      <StepHead headingRef={headingRef} title={t('screening.title')} sub={t('screening.sub')} />
      {isError && <p className="notice notice-bad" role="alert">{errorText(error)}</p>}
      {isLoading ? (
        <div className="skeleton" style={{ height: 320 }} aria-busy="true" />
      ) : (
        <>
          {!done && data?.latest && <ScreeningResult status={data} />}
          <ScreeningForm initial={data?.latest?.answers} onDone={setDone} />
        </>
      )}
      <div className="onb-actions">
        <button type="button" className="btn-ghost" onClick={onBack}>{t('common.back')}</button>
        {status?.latest ? (
          <button type="button" className="btn-primary" onClick={status.decision.plan_allowed ? onPlan : onSkipPlan}>{t('common.next')}</button>
        ) : (
          <button type="button" className="btn-ghost" onClick={onSkipPlan}>{t('screening.later')}</button>
        )}
      </div>
    </section>
  );
}

function PlanStep({ garmin, onNext, onBack, onProfile, headingRef }: {
  garmin: OnboardingStatus['garmin']; onNext: () => void; onBack: () => void; onProfile: () => void; headingRef: React.RefObject<HTMLHeadingElement>;
}) {
  const { t } = useTranslation();
  const { data, isLoading, isError, error } = useQuery({ queryKey: ['plan'], queryFn: api.planGet });
  const push = useMutation({ mutationFn: api.planPushGarmin });
  const today = localToday();
  const upcoming = (data?.days ?? []).filter((d) => d.date >= today);
  const shown = upcoming.length > 0 ? upcoming : data?.days ?? [];
  const runs = (data?.days ?? []).filter((d) => d.workout_key).length;

  return (
    <section className="chart-card">
      <StepHead headingRef={headingRef} title={t('onboarding.plan.title')} sub={t('onboarding.plan.sub')} />
      {isError && <p className="notice notice-bad" role="alert">{errorText(error)}</p>}
      {isLoading ? (
        <div className="skeleton" style={{ height: 240 }} aria-busy="true" aria-label={t('onboarding.plan.loading')} />
      ) : (
        <div className="plan-preview" tabIndex={0} aria-label={t('onboarding.plan.preview')}>
          {shown.map((d) => (
            <div key={d.date} className="plan-row" style={{ borderLeft: `3px solid ${KIND_COLOR[d.kind]}` }}>
              <span className="activity-date">{fmtWeekdayDayMonth(d.date)}</span>
              <span className="badge">{t(`plan.kind.${d.kind}`)}</span>
              <span>{d.title}</span>
            </div>
          ))}
        </div>
      )}
      {data?.days.length === 0 && data.sport.primary === 'ride' && !data.sport.ride_zones && <RideZonesNeeded onOpenSettings={onProfile} />}
      {data?.days.some((d) => kindSport(d.kind) === 'ride') && (
        <p className="field-help">{t('plan.ride.edgeNote')}</p>
      )}
      <div className="notice">
        {canPush(garmin) ? t('onboarding.plan.pushHint', { n: runs }) : t('onboarding.plan.needsLogin')}
      </div>
      {push.isSuccess && (
        <p className="notice notice-good" role="status">
          {t('onboarding.plan.pushed', { uploaded: push.data.uploaded, reused: push.data.reused, scheduled: push.data.scheduled })}
        </p>
      )}
      {push.isError && <p className="notice notice-bad" role="alert">{errorText(push.error)}</p>}
      <div className="onb-actions">
        <button type="button" className="btn-ghost" onClick={onBack}>{t('common.back')}</button>
        <div style={{ display: 'flex', gap: 8 }}>
          {canPush(garmin) && !push.isSuccess && (
            <button type="button" className="btn" onClick={() => push.mutate()} disabled={push.isPending} aria-busy={push.isPending}>
              <Send size={16} aria-hidden />{push.isPending ? t('plan.push.sending') : t('onboarding.plan.push')}
            </button>
          )}
          <button type="button" className="btn-primary" onClick={onNext}>{t('common.next')}</button>
        </div>
      </div>
    </section>
  );
}

function SyncStep({ onFinish, headingRef }: { onFinish: () => void; headingRef: React.RefObject<HTMLHeadingElement> }) {
  const { t } = useTranslation();
  const { data: s } = useSyncStatus();
  const [start, setStart] = useState<SyncStart | null>(null);
  const [startError, setStartError] = useState<string | null>(null);
  const [sawRunning, setSawRunning] = useState(false);
  const [alreadyDone, setAlreadyDone] = useState(false);
  const startedAt = useRef(Date.now());
  const kicked = useRef(false);

  const kick = () => {
    startedAt.current = Date.now();
    setStartError(null);
    setSawRunning(false);
    api.syncNow().then(setStart, (e) => setStartError(errorText(e)));
  };

  // Connecting Garmin already starts a sync; start one here only if none is running and none has finished.
  useEffect(() => {
    if (kicked.current) return;
    kicked.current = true;
    Promise.all([api.onboardingStatus(), api.syncStatus()]).then(
      ([o, st]) => {
        if (st.running) setSawRunning(true);
        else if (o.first_sync_done) setAlreadyDone(true);
        else kick();
      },
      () => kick(),
    );
  }, []);

  useEffect(() => {
    if (s?.running) setSawRunning(true);
  }, [s?.running]);

  const finishedNow = !!s?.last_ok && Date.parse(s.last_ok) >= startedAt.current - 5000;
  // Done once last_ok moves past the moment this step started the sync.
  const done = !!s && !s.running && (finishedNow || alreadyDone);
  const failed = !!s && !s.running && sawRunning && !done && isSyncFailure(s.message);
  const notConnected = start?.status === 'not_connected';

  return (
    <section className="chart-card">
      <StepHead headingRef={headingRef} title={t('onboarding.sync.title')} sub={t('onboarding.sync.sub')} />
      {notConnected ? (
        <p className="notice notice-warn">{t('onboarding.sync.notConnected')}</p>
      ) : (
        <>
          <div
            className="progress"
            role="progressbar"
            aria-label={t('onboarding.sync.progress')}
            aria-valuetext={done ? t('onboarding.sync.progressDone') : t('common.sync.runningShort')}
          >
            <div className="progress-bar" data-done={done} />
          </div>
          <p aria-live="polite" className={done ? 'status-good' : failed || startError ? 'status-bad' : 'muted'}>
            {startError
              ? startError
              : done
                ? t('onboarding.sync.done')
                : failed
                  ? syncMessageText(s!.message)
                  : (syncMessageText(s?.message) ?? t('common.sync.running'))}
          </p>
          {!done && <p className="field-help">{t('onboarding.sync.background')}</p>}
        </>
      )}
      <div className="onb-actions">
        <span>
          {(failed || startError) && (
            <button type="button" className="btn" onClick={kick}>{t('common.tryAgain')}</button>
          )}
        </span>
        <button type="button" className="btn-primary" onClick={onFinish}>
          {done ? <><Check size={16} aria-hidden />{t('onboarding.sync.start')}</> : t('onboarding.sync.enter')}
        </button>
      </div>
    </section>
  );
}

/** First-run wizard: Garmin → profile → Screening → plan → first sync. */
export function Onboarding({ status, onFinish }: { status: OnboardingStatus; onFinish: () => void }) {
  const { t } = useTranslation();
  const [step, setStep] = useState(() => firstStep(status));
  const headingRef = useRef<HTMLHeadingElement>(null);
  const profileQuery = useQuery({ queryKey: ['profile'], queryFn: api.profileGet });

  // Move focus to the new step's heading so keyboard and screen-reader users land on it.
  const mounted = useRef(false);
  useEffect(() => {
    if (mounted.current) headingRef.current?.focus();
    mounted.current = true;
  }, [step]);

  return (
    <main className="onb">
      <div className="onb-inner">
        <div className="onb-brand">
          <span className="sidebar-mark" aria-hidden><Activity size={18} /></span>
          <span className="sidebar-name">Pulse Run</span>
        </div>
        <div>
          <h1 className="page-title">{t('onboarding.title')}</h1>
          <p className="page-sub">{t('onboarding.sub')}</p>
        </div>
        <ol className="stepper" aria-label={t('onboarding.steps')}>
          {STEPS.map((key, i) => (
            <li
              key={key}
              className="step"
              data-state={i < step ? 'done' : i === step ? 'current' : 'todo'}
              aria-current={i === step ? 'step' : undefined}
            >
              <span className="step-num">{t('onboarding.stepNum', { n: i + 1 })}</span>
              <span>{t(`onboarding.step.${key}`)}</span>
            </li>
          ))}
        </ol>

        {step === 0 && (
          <section className="chart-card">
            <div className="settings-row">
              <span className="field-label" id="onb-lang">{t('common.lang.label')}</span>
              <LanguageSelect labelId="onb-lang" />
            </div>
            <StepHead headingRef={headingRef} title={t('onboarding.garmin.title')} sub={t('onboarding.garmin.sub')} />
            <GarminConnect onDone={() => setStep(1)} />
            <div className="onb-actions">
              <span />
              <button type="button" className="btn-ghost" onClick={() => setStep(1)}>{t('onboarding.garmin.skip')}</button>
            </div>
          </section>
        )}

        {step === 1 && (
          <section className="chart-card">
            <StepHead headingRef={headingRef} title={t('settings.profile.title')} sub={t('onboarding.profile.sub')} />
            <SportPicker />
            {profileQuery.isError && <p className="notice notice-bad" role="alert">{errorText(profileQuery.error)}</p>}
            {profileQuery.isLoading && (
              <div className="skeleton" style={{ height: 320 }} aria-busy="true" aria-label={t('settings.profile.loading')} />
            )}
            {profileQuery.data && (
              <ProfileForm initial={profileQuery.data} submitLabel={t('onboarding.profile.save')} onSaved={() => setStep(2)} />
            )}
            <div className="onb-actions">
              <button type="button" className="btn-ghost" onClick={() => setStep(0)}>{t('common.back')}</button>
            </div>
          </section>
        )}

        {step === 2 && (
          <ScreeningStep headingRef={headingRef} onBack={() => setStep(1)} onPlan={() => setStep(3)} onSkipPlan={() => setStep(4)} />
        )}

        {step === 3 && (
          <PlanStep headingRef={headingRef} garmin={status.garmin} onBack={() => setStep(2)} onNext={() => setStep(4)} onProfile={() => setStep(1)} />
        )}

        {step === 4 && <SyncStep headingRef={headingRef} onFinish={onFinish} />}
      </div>
    </main>
  );
}
