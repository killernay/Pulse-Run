import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useMutation, useQuery } from '@tanstack/react-query';
import { AlertTriangle, Bot, SendHorizontal, ShieldAlert, X } from 'lucide-react';
import { api, errorText, type AiAnswer, type AiChatMessage, type AiDayDiff, type AiProposalOutcome } from '../../api';
import { Markdown } from './Markdown';
import { AppliedNotice, ProposalDiff } from './ProposalDiff';
import { useTranslation } from 'react-i18next';
import { aiErrors, fmtMeta } from './format';


type Item =
  | { kind: 'user'; text: string }
  | { kind: 'answer'; answer: AiAnswer }
  | { kind: 'proposal'; outcome: AiProposalOutcome; state: 'pending' | 'cancelled' | { applied: AiDayDiff[] } }
  | { kind: 'error'; text: string };

type Mode = 'ask' | 'propose';

/** Chat turns the backend may reuse as history (guarded answers excluded). */
function history(items: Item[]): AiChatMessage[] {
  const out: AiChatMessage[] = [];
  items.forEach((it, i) => {
    const next = items[i + 1];
    if (it.kind === 'user' && next?.kind === 'answer' && !next.answer.refused) {
      out.push({ role: 'user', content: it.text }, { role: 'assistant', content: next.answer.answer_markdown });
    }
  });
  return out;
}

function AnswerBubble({ a }: { a: AiAnswer }) {
  const { t } = useTranslation();
  const tone = a.emergency ? 'ai-msg-emergency' : a.refused ? 'ai-msg-refused' : '';
  return (
    <div className={`ai-msg ai-msg-coach ${tone}`}>
      {(a.emergency || a.refused) && (
        <div className={`ai-tag ${a.emergency ? 'status-bad' : 'status-warn'}`}>
          {a.emergency ? <AlertTriangle size={14} aria-hidden /> : <ShieldAlert size={14} aria-hidden />}
          {a.emergency ? t('ai.panel.emergencyTag') : t('ai.panel.refusedTag')}
        </div>
      )}
      <Markdown text={a.answer_markdown} />
      <p className="ai-meta">{fmtMeta(a.model, a.cost_usd, a.tokens)}</p>
    </div>
  );
}

/** The "ask the coach" drawer: chat, quick prompts and plan-change proposals. */
export function CoachPanel({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useTranslation();
  const [chosenMode, setMode] = useState<Mode>('ask');
  const settings = useQuery({ queryKey: ['aiSettings'], queryFn: api.aiSettingsGet }).data;
  // A custom endpoint may ask for plan changes only after its connection test passed.
  const proposeBlocked =
    settings?.provider === 'custom' && settings.proposals_supported !== true
      ? settings.proposals_supported === false ? t('ai.panel.proposeOff') : t('ai.panel.proposeUntested')
      : null;
  const mode: Mode = proposeBlocked ? 'ask' : chosenMode;
  const [text, setText] = useState('');
  const [items, setItems] = useState<Item[]>([]);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const endRef = useRef<HTMLDivElement>(null);

  const push = (...more: Item[]) => setItems((cur) => [...cur, ...more]);
  const fail = (e: unknown) => push({ kind: 'error', text: errorText(e, aiErrors()) });

  const ask = useMutation({
    mutationFn: (q: string) => api.aiAsk(q, history(items)),
    onSuccess: (answer) => push({ kind: 'answer', answer }),
    onError: fail,
  });
  const propose = useMutation({
    mutationFn: (q: string) => api.aiProposePlanChange(q),
    onSuccess: (outcome) =>
      outcome.refusal
        ? push({ kind: 'answer', answer: { answer_markdown: outcome.refusal, refused: true, emergency: outcome.emergency, model: null, cost_usd: null, tokens: null } })
        : push({ kind: 'proposal', outcome, state: 'pending' }),
    onError: fail,
  });
  const busy = ask.isPending || propose.isPending;

  useEffect(() => {
    if (!open) return;
    inputRef.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  useEffect(() => {
    endRef.current?.scrollIntoView({ block: 'end' });
  }, [items, busy]);

  const send = (q: string) => {
    const question = q.trim();
    if (!question || busy) return;
    push({ kind: 'user', text: question });
    setText('');
    (mode === 'ask' ? ask : propose).mutate(question);
  };

  const settle = (index: number, state: 'cancelled' | { applied: AiDayDiff[] }) =>
    setItems((cur) => cur.map((it, i) => (i === index && it.kind === 'proposal' ? { ...it, state } : it)));

  if (!open) return null;
  // Portaled to <body>: animated cards create a containing block for fixed elements.
  return createPortal(
    <>
      <div className="ai-backdrop" onClick={onClose} aria-hidden />
      <aside className="ai-drawer" role="dialog" aria-modal="true" aria-labelledby="ai-drawer-title">
        <header className="ai-drawer-head">
          <h2 id="ai-drawer-title"><Bot size={18} aria-hidden /> {t('ai.panel.title')}</h2>
          <button type="button" className="btn-ghost btn-icon" onClick={onClose} aria-label={t('ai.panel.close')}><X size={18} aria-hidden /></button>
        </header>
        <div className="segmented ai-modes" role="radiogroup" aria-label={t('ai.panel.title')}>
          {(['ask', 'propose'] as const).map((m) => (
            <button
              key={m}
              type="button"
              role="radio"
              aria-checked={mode === m}
              className="preset-btn"
              disabled={m === 'propose' && !!proposeBlocked}
              aria-describedby={m === 'propose' && proposeBlocked ? 'ai-propose-blocked' : undefined}
              onClick={() => setMode(m)}
            >
              {m === 'ask' ? t('ai.panel.modeAsk') : t('ai.panel.modePropose')}
            </button>
          ))}
        </div>
        {proposeBlocked && <p id="ai-propose-blocked" className="field-help">{proposeBlocked}</p>}
        <div className="ai-thread" aria-live="polite">
          {mode === 'propose' && <p className="field-help">{t('ai.panel.proposeIntro')}</p>}
          {items.map((it, i) => {
            switch (it.kind) {
              case 'user':
                return <div key={i} className="ai-msg ai-msg-user"><span className="sr-only">{t('ai.panel.you')}: </span>{it.text}</div>;
              case 'answer':
                return <AnswerBubble key={i} a={it.answer} />;
              case 'error':
                return <p key={i} className="notice notice-bad" role="alert">{it.text}</p>;
              case 'proposal':
                if (it.state === 'pending') {
                  return <ProposalDiff key={i} outcome={it.outcome} onDone={(r) => settle(i, 'cancelled' in r ? 'cancelled' : r)} />;
                }
                if (it.state === 'cancelled') return <p key={i} className="muted">{t('ai.panel.cancelled')}</p>;
                return <AppliedNotice key={i} diff={it.state.applied} />;
            }
          })}
          {busy && <p className="muted" aria-busy="true">{t('ai.panel.sending')}</p>}
          <div ref={endRef} />
        </div>
        {mode === 'ask' && (
          <div className="chip-row ai-quick">
            {(['quick1', 'quick2', 'quick3'] as const).map((k) => {
              const q = t(`ai.panel.${k}`);
              return <button key={k} type="button" className="preset-btn" disabled={busy} onClick={() => send(q)}>{q}</button>;
            })}
          </div>
        )}
        <form
          className="ai-compose"
          onSubmit={(e) => {
            e.preventDefault();
            send(text);
          }}
        >
          <textarea
            ref={inputRef}
            className="form-input"
            rows={2}
            maxLength={1000}
            value={text}
            placeholder={mode === 'ask' ? t('ai.panel.askPlaceholder') : t('ai.panel.proposePlaceholder')}
            aria-label={mode === 'ask' ? t('ai.panel.askPlaceholder') : t('ai.panel.proposePlaceholder')}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault();
                send(text);
              }
            }}
          />
          <button type="submit" className="btn-primary" disabled={!text.trim() || busy} aria-busy={busy}>
            <SendHorizontal size={16} aria-hidden />{busy ? t('ai.panel.sending') : t('ai.panel.send')}
          </button>
        </form>
        <p className="ai-disclaimer">{t('ai.panel.disclaimer')}</p>
      </aside>
    </>,
    document.body,
  );
}
