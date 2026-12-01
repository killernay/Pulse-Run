import { useCallback, useRef, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Bot, MessageCircle, RefreshCw, Settings } from 'lucide-react';
import { api, errorText } from '../../api';
import { CardHeader } from '../../components/exercise/shared';
import { CoachPanel } from './CoachPanel';
import { Markdown } from './Markdown';
import { useTranslation } from 'react-i18next';
import { aiErrors, fmtMeta } from './format';
import './ai.css';


/**
 * Today page: the AI weekly review and the "ask the coach" drawer. Without a key and consent
 * it is a single call-to-action to Settings; nothing is sent anywhere.
 */
export function AiCoachCard({ onOpenSettings }: { onOpenSettings: () => void }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const settings = useQuery({ queryKey: ['aiSettings'], queryFn: api.aiSettingsGet });
  const ready = !!settings.data?.configured && !!settings.data.consent;
  // Today's cached review only; generating costs money and needs a click.
  const cached = useQuery({
    queryKey: ['aiWeeklyReview'],
    queryFn: () => api.aiWeeklyReview({ cachedOnly: true }),
    enabled: ready,
  });
  const generate = useMutation({
    mutationFn: (force: boolean) => api.aiWeeklyReview({ force }),
    onSuccess: (review) => qc.setQueryData(['aiWeeklyReview'], review),
  });
  const [chatOpen, setChatOpen] = useState(false);
  const askRef = useRef<HTMLButtonElement>(null);
  const closeChat = useCallback(() => {
    setChatOpen(false);
    requestAnimationFrame(() => askRef.current?.focus());
  }, []);

  if (!settings.data) return null;
  if (!ready) {
    return (
      <section className="chart-card reveal ai-setup" aria-label={t('ai.card.setupTitle')}>
        <CardHeader icon={<Bot size={18} color="var(--text-muted)" />} title={t('ai.card.setupTitle')} subtitle={settings.data.configured ? t('ai.card.consentText') : t('ai.card.setupText')} />
        <button type="button" className="btn" onClick={onOpenSettings}>
          <Settings size={16} aria-hidden />{t('ai.card.setupCta')}
        </button>
      </section>
    );
  }

  const review = cached.data;
  const busy = generate.isPending;
  return (
    <section className="chart-card reveal" aria-label={t('ai.card.title')} aria-busy={busy}>
      <CardHeader
        icon={<Bot size={18} color="var(--text-muted)" />}
        title={t('ai.card.title')}
        subtitle={review?.cached ? t('ai.card.cachedTag') : undefined}
        right={
          <>
            <button type="button" className="btn" disabled={busy || cached.isLoading} onClick={() => generate.mutate(!!review)}>
              <RefreshCw size={16} aria-hidden className={busy ? 'ai-spin' : undefined} />
              {busy ? t('ai.card.generating') : review ? t('ai.card.refresh') : t('ai.card.generate')}
            </button>
            <button ref={askRef} type="button" className="btn-primary" onClick={() => setChatOpen(true)} aria-haspopup="dialog">
              <MessageCircle size={16} aria-hidden />{t('ai.card.ask')}
            </button>
          </>
        }
      />
      {(generate.isError || cached.isError) && (
        <p className="notice notice-bad" role="alert">{errorText(generate.error ?? cached.error, aiErrors())}</p>
      )}
      {review ? (
        <div className="ai-review">
          {review.highlights.length > 0 && (
            <div className="ai-highlights">
              <div className="field-label">{t('ai.card.highlights')}</div>
              <ul>{review.highlights.map((h) => <li key={h}>{h}</li>)}</ul>
            </div>
          )}
          <Markdown text={review.text_markdown} />
          <p className="ai-meta">{fmtMeta(review.model, review.cost_usd, review.tokens)}</p>
        </div>
      ) : (
        !busy && !cached.isLoading && <p className="muted">{t('ai.card.empty')}</p>
      )}
      <p className="ai-disclaimer">{t('ai.card.disclaimer')}</p>
      <CoachPanel open={chatOpen} onClose={closeChat} />
    </section>
  );
}
