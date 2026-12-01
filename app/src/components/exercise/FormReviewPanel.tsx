import { useEffect, useState } from 'react';
import { Check, CircleCheck, CircleExclamationPoint, Eye, Info, Minus } from 'lucide-react';
import type { FormDelta, FormFocus, FormReview, ItemStatus, ReviewItem, VerdictLevel } from '../../lib/formReview';
import { useTranslation } from 'react-i18next';
import { vars } from './shared';

const STATUS_VAR: Record<ItemStatus, string> = {
  good: 'var(--good)',
  neutral: 'var(--data-neutral)',
  warn: 'var(--warn)',
  bad: 'var(--bad)',
};

const LEVEL_VAR: Record<VerdictLevel, string> = { good: 'var(--good)', ok: 'var(--warn)', work: 'var(--bad)' };

const DELTA_VAR: Record<FormDelta['dir'], string> = {
  better: 'var(--good)',
  worse: 'var(--bad)',
  same: 'var(--text-muted)',
  changed: 'var(--text-muted)',
};

function RowIcon({ item }: { item: ReviewItem }) {
  if (item.explained) return <Info size={18} aria-hidden />;
  if (item.status === 'good') return <Check size={18} aria-hidden />;
  if (item.status === 'neutral') return <Minus size={18} aria-hidden />;
  return <CircleExclamationPoint size={18} aria-hidden />;
}

/** Plain-language verdict + one row per metric; hovering, focusing or pinning a row highlights it in the 3D view. */
export function FormReviewPanel({ review, prevLabel, onFocus }: {
  review: FormReview;
  /** Date of the previous chest-strap run the deltas compare against. */
  prevLabel: string | null;
  onFocus: (f: FormFocus | null) => void;
}) {
  const { t } = useTranslation();
  const [hover, setHover] = useState<FormFocus | null>(null);
  const [pinned, setPinned] = useState<FormFocus | null>(null);
  const active = hover ?? pinned;
  useEffect(() => onFocus(active), [active, onFocus]);

  const { verdict, items } = review;
  return (
    <section className="ffr" aria-labelledby="ffr-heading">
      <h3 id="ffr-heading" className="ffr-heading">{t('form.panel.heading')}</h3>
      <div className="ffr-verdict" style={vars({ '--v': LEVEL_VAR[verdict.level] })}>
        {verdict.level === 'good' ? <CircleCheck size={28} aria-hidden /> : <CircleExclamationPoint size={28} aria-hidden />}
        <div>
          <p className="ffr-title">{verdict.title}</p>
          <p className="ffr-sum">{verdict.summary}</p>
        </div>
      </div>
      <p className="ffr-hint">{t('form.panel.hint')}</p>
      <ul className="ffr-items">
        {items.map((it) => {
          const color = it.explained ? STATUS_VAR.neutral : STATUS_VAR[it.status];
          return (
            <li key={it.metric}>
              <button
                type="button"
                className="ffr-row"
                aria-pressed={pinned === it.focus}
                style={vars({ '--s': color })}
                onMouseEnter={() => setHover(it.focus)}
                onMouseLeave={() => setHover(null)}
                onFocus={() => setHover(it.focus)}
                onBlur={() => setHover(null)}
                onClick={() => setPinned((p) => (p === it.focus ? null : it.focus))}
              >
                <span className="ffr-icon"><RowIcon item={it} /></span>
                <span className="ffr-body">
                  <span className="ffr-head">
                    <b>{it.label}</b>
                    <span className="num">{it.valueText}</span>
                    {it.zoneText && <span className="ffr-zone">{it.zoneText}</span>}
                    {it.delta && (
                      <span
                        className="ffr-delta"
                        style={{ color: DELTA_VAR[it.delta.dir] }}
                        title={prevLabel ? t('form.panel.deltaTitle', { date: prevLabel, prev: it.delta.prevText }) : undefined}
                      >
                        {it.delta.text}
                        <span className="ffr-sr"> {t('form.panel.deltaSr', { prev: it.delta.prevText })}</span>
                      </span>
                    )}
                  </span>
                  <span className="ffr-meaning">{it.meaning}</span>
                  <span className="ffr-see"><Eye size={13} aria-hidden />{t('form.panel.see', { see: it.see })}</span>
                  <span className={`ffr-cue${it.actionable ? ' ffr-cue--do' : ''}`}>{it.actionable ? t('form.panel.try', { cue: it.cue }) : it.cue}</span>
                </span>
              </button>
            </li>
          );
        })}
      </ul>
      {prevLabel && <p className="ffr-note">{t('form.panel.note', { date: prevLabel })}</p>}
    </section>
  );
}
