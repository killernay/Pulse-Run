import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Bot, MessageCircle, RefreshCw, Settings } from 'lucide-react';
import { api, errorText } from '../../api';
import { CardHeader } from '../../components/exercise/shared';
import { localToday } from '../../components/TrainingTab';
import { fmtDate } from '../../i18n/format';
import { useTranslation } from 'react-i18next';
import { aiErrors } from './format';
import { AI_SETTINGS_SECTION } from './AiSettingsSection';
import './ai.css';

/** Call-to-action to Settings → AI coach while there is no key or no consent; nothing is sent anywhere. */
export function AiSetupCard({ configured, onOpenSettings }: { configured: boolean; onOpenSettings: (section?: string) => void }) {
  const { t } = useTranslation();
  return (
    <section className="chart-card reveal ai-setup" aria-label={t('ai.card.setupTitle')}>
      <CardHeader icon={<Bot size={18} color="var(--text-muted)" />} title={t('ai.card.setupTitle')} subtitle={configured ? t('ai.card.consentText') : t('ai.card.setupText')} />
      <button type="button" className="btn" onClick={() => onOpenSettings(AI_SETTINGS_SECTION)}>
        <Settings size={16} aria-hidden />{t('ai.card.setupCta')}
      </button>
    </section>
  );
}

/**
 * Today page: the latest saved weekly review's highlights and a way into the AI coach page.
 * Generating costs money and needs a click; it is offered only when there is no review today.
 */
export function AiCoachCard({ onOpenSettings, onOpenCoach }: { onOpenSettings: (section?: string) => void; onOpenCoach: () => void }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const settings = useQuery({ queryKey: ['aiSettings'], queryFn: api.aiSettingsGet });
  const ready = !!settings.data?.configured && !!settings.data.consent;
  const reviews = useQuery({ queryKey: ['aiReviews'], queryFn: api.aiReviews, enabled: ready });
  const generate = useMutation({
    mutationFn: () => api.aiWeeklyReview(),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['aiReviews'] }),
  });

  if (!settings.data) return null;
  if (!ready) return <AiSetupCard configured={settings.data.configured} onOpenSettings={onOpenSettings} />;

  const latest = reviews.data?.[0];
  const busy = generate.isPending;
  return (
    <section className="chart-card reveal" aria-label={t('ai.card.title')} aria-busy={busy}>
      <CardHeader
        icon={<Bot size={18} color="var(--text-muted)" />}
        title={t('ai.card.title')}
        subtitle={latest ? t('ai.card.latest', { date: fmtDate(latest.day) }) : undefined}
        right={
          <>
            {reviews.isSuccess && latest?.day !== localToday() && (
              <button type="button" className="btn" disabled={busy} aria-busy={busy} onClick={() => generate.mutate()}>
                <RefreshCw size={16} aria-hidden className={busy ? 'ai-spin' : undefined} />
                {busy ? t('ai.card.generating') : t('ai.card.generate')}
              </button>
            )}
            <button type="button" className="btn-primary" onClick={onOpenCoach}>
              <MessageCircle size={16} aria-hidden />{t('ai.card.open')}
            </button>
          </>
        }
      />
      {(generate.isError || reviews.isError) && (
        <p className="notice notice-bad" role="alert">{errorText(generate.error ?? reviews.error, aiErrors())}</p>
      )}
      {latest
        ? latest.highlights.length > 0 && (
          <div className="ai-highlights">
            <div className="field-label">{t('ai.card.highlights')}</div>
            <ul>{latest.highlights.map((h) => <li key={h}>{h}</li>)}</ul>
          </div>
        )
        : reviews.isSuccess && !busy && <p className="muted">{t('ai.card.empty')}</p>}
      <p className="ai-disclaimer">{t('ai.card.disclaimer')}</p>
    </section>
  );
}
