import { useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { Bike, Footprints } from 'lucide-react';
import { api, errorText, type Sport } from '../api';
import { localToday } from './TrainingTab';

const SPORTS: readonly Sport[] = ['run', 'ride'];

/**
 * The primary Sport (one only). Changing it while the plan has days after today asks first
 * whether to replace those days with the new Sport's base plan; past days never change.
 */
export function SportPicker() {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const { data: sport, isError, error } = useQuery({ queryKey: ['sport'], queryFn: api.sportGet });
  // The browser dev server has no plan; treat that as "no plan".
  const { data: plan } = useQuery({ queryKey: ['plan'], queryFn: api.planGet, retry: false });
  const [pending, setPending] = useState<Sport | null>(null);
  const set = useMutation({
    mutationFn: ({ to, replace }: { to: Sport; replace: boolean }) => api.sportSet(to, replace),
    onSuccess: (c) => {
      qc.setQueryData(['sport'], c.status);
      qc.invalidateQueries({ queryKey: ['plan'] });
      qc.invalidateQueries({ queryKey: ['onboarding'] });
      qc.invalidateQueries({ queryKey: ['exerciseDashboard'] });
      setPending(null);
    },
  });

  const today = localToday();
  const hasFuture = plan?.days.some((d) => d.date > today) ?? false;
  const choose = (to: Sport) => {
    if (sport?.chosen && to === sport.primary) return;
    set.reset();
    if (hasFuture && to !== sport?.primary) setPending(to);
    else set.mutate({ to, replace: false });
  };
  const rideBlocked = pending === 'ride' && !sport?.ride_zones;

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
      <div className="settings-row">
        <div>
          <div className="field-label" id="sport-label">{t('settings.sport.label')}</div>
          <div className="field-help">{t('settings.sport.help')}</div>
        </div>
        <div className="segmented" role="radiogroup" aria-labelledby="sport-label">
          {SPORTS.map((s) => (
            <button
              key={s}
              type="button"
              role="radio"
              aria-checked={!!sport?.chosen && sport.primary === s}
              className="preset-btn"
              style={{ display: 'inline-flex', alignItems: 'center', gap: 8 }}
              disabled={!sport || set.isPending}
              onClick={() => choose(s)}
            >
              {s === 'run' ? <Footprints size={16} aria-hidden /> : <Bike size={16} aria-hidden />}
              {t(`settings.sport.${s}`)}
            </button>
          ))}
        </div>
      </div>
      {sport?.primary === 'ride' && !sport.ride_zones && !pending && (
        <p className="field-help status-warn">{t('plan.ride.needsZones')}</p>
      )}
      {pending && (
        <div className="notice notice-warn" role="alertdialog" aria-label={t('settings.sport.confirmTitle')}>
          <p style={{ marginBottom: 8 }}>{t('settings.sport.confirm', { sport: t(`settings.sport.${pending}`) })}</p>
          {rideBlocked && <p style={{ marginBottom: 8 }}>{t('plan.ride.needsZones')}</p>}
          <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
            <button type="button" className="btn" disabled={rideBlocked || set.isPending} onClick={() => set.mutate({ to: pending, replace: true })} autoFocus={!rideBlocked}>
              {t('settings.sport.replace')}
            </button>
            <button type="button" className="btn" disabled={set.isPending} onClick={() => set.mutate({ to: pending, replace: false })}>
              {t('settings.sport.keep')}
            </button>
            <button type="button" className="btn-ghost" onClick={() => setPending(null)}>{t('common.cancel')}</button>
          </div>
        </div>
      )}
      <div aria-live="polite">
        {set.isSuccess && (
          <span className="status-good">{set.data.plan_replaced ? t('settings.sport.replaced') : t('settings.sport.saved')}</span>
        )}
        {(set.isError || isError) && <span className="status-bad">{errorText(set.error ?? error)}</span>}
      </div>
    </div>
  );
}
