import { useEffect, useRef, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { AlertTriangle, Bot, ChevronDown, Plus, RefreshCw, SendHorizontal, ShieldAlert, Trash2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { api, errorText, type AiAnswer, type AiItem, type AiThread, type AiTurn } from '../api';
import { CardHeader } from '../components/exercise/shared';
import { localToday } from '../components/TrainingTab';
import { AiSetupCard } from '../features/ai/AiCoachCard';
import { AiConsentCard } from '../features/ai/AiSettingsSection';
import { Markdown } from '../features/ai/Markdown';
import { AppliedNotice, ProposalDiff } from '../features/ai/ProposalDiff';
import { aiErrors, fmtMeta } from '../features/ai/format';
import { fmtDate, fmtTime, fmtTimeAgo } from '../i18n/format';
import '../features/ai/ai.css';

type View = 'chat' | 'reviews';
type Mode = 'ask' | 'propose';

/** Inline confirmation for a delete. */
function Confirm({ text, yes, pending, error, onYes, onNo }: {
  text: string; yes: string; pending: boolean; error: unknown; onYes: () => void; onNo: () => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="notice notice-bad ai-confirm" role="alertdialog" aria-label={text}>
      <p>{text}</p>
      <div className="ai-actions">
        <button type="button" className="btn btn-danger" onClick={onYes} disabled={pending} aria-busy={pending} autoFocus>{yes}</button>
        <button type="button" className="btn-ghost" onClick={onNo}>{t('ai.page.cancel')}</button>
      </div>
      {!!error && <p className="status-bad" role="alert">{errorText(error, aiErrors())}</p>}
    </div>
  );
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

function UserBubble({ text }: { text: string }) {
  const { t } = useTranslation();
  return <div className="ai-msg ai-msg-user"><span className="sr-only">{t('ai.panel.you')}: </span>{text}</div>;
}

function Item({ it, onSettled }: { it: AiItem; onSettled: (item: AiItem) => void }) {
  const { t } = useTranslation();
  switch (it.kind) {
    case 'user':
      return <UserBubble text={it.body} />;
    case 'answer':
      return <AnswerBubble a={it.body} />;
    case 'proposal': {
      const { outcome, state } = it.body;
      if (state === 'pending') return <ProposalDiff messageId={it.id} outcome={outcome} onSettled={onSettled} />;
      if (state === 'cancelled') return <p className="muted">{t('ai.panel.cancelled')}</p>;
      return <AppliedNotice diff={state.applied} />;
    }
  }
}

/** Thread list: new chat, select, delete with confirmation. */
function ThreadList({ selected, onSelect }: { selected: number | null; onSelect: (id: number | null) => void }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const threads = useQuery({ queryKey: ['aiThreads'], queryFn: api.aiThreads });
  const [confirming, setConfirming] = useState<number | null>(null);
  const remove = useMutation({
    mutationFn: (id: number) => api.aiThreadDelete(id),
    onSuccess: (_, id) => {
      setConfirming(null);
      if (id === selected) onSelect(null);
      qc.removeQueries({ queryKey: ['aiThread', id] });
      qc.invalidateQueries({ queryKey: ['aiThreads'] });
    },
  });
  return (
    <nav className="chart-card ai-threads" aria-label={t('ai.page.threads')}>
      <button type="button" className="btn-primary" aria-pressed={selected === null} onClick={() => onSelect(null)}>
        <Plus size={16} aria-hidden />{t('ai.page.newChat')}
      </button>
      {threads.isError && <p className="status-bad" role="alert">{errorText(threads.error, aiErrors())}</p>}
      {threads.data?.length === 0 && <p className="muted">{t('ai.page.noThreads')}</p>}
      <ul className="ai-thread-list">
        {threads.data?.map((th) => (
          <li key={th.id}>
            <div className="ai-thread-row">
              <button type="button" className="ai-thread-btn" aria-current={th.id === selected ? 'true' : undefined} onClick={() => onSelect(th.id)}>
                <span className="ai-thread-title">{th.title}</span>
                <span className="ai-thread-date">{fmtTimeAgo(th.updated_at)}</span>
              </button>
              <button
                type="button"
                className="btn-ghost btn-icon"
                aria-label={t('ai.page.deleteThread', { title: th.title })}
                onClick={() => setConfirming(th.id)}
              >
                <Trash2 size={16} aria-hidden />
              </button>
            </div>
            {confirming === th.id && (
              <Confirm
                text={t('ai.page.confirmDeleteThread')}
                yes={t('ai.page.delete')}
                pending={remove.isPending}
                error={remove.error}
                onYes={() => remove.mutate(th.id)}
                onNo={() => setConfirming(null)}
              />
            )}
          </li>
        ))}
      </ul>
    </nav>
  );
}

/** One conversation: saved items, Ask / Adjust-plan composer and quick prompts. */
function Conversation({ threadId, ready, onThread }: { threadId: number | null; ready: boolean; onThread: (id: number) => void }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const settings = useQuery({ queryKey: ['aiSettings'], queryFn: api.aiSettingsGet }).data;
  const thread = useQuery({ queryKey: ['aiThread', threadId], queryFn: () => api.aiThread(threadId!), enabled: threadId !== null });
  // A custom endpoint may ask for plan changes only after its connection test passed.
  const proposeBlocked =
    settings?.provider === 'custom' && settings.proposals_supported !== true
      ? settings.proposals_supported === false ? t('ai.panel.proposeOff') : t('ai.panel.proposeUntested')
      : null;
  const [chosenMode, setMode] = useState<Mode>('ask');
  const mode: Mode = proposeBlocked ? 'ask' : chosenMode;
  const [text, setText] = useState('');
  const [pendingText, setPendingText] = useState<string | null>(null);
  const [announce, setAnnounce] = useState('');
  const logRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  /** Thread our last send created or continued (switching to it is not a user navigation). */
  const ownThread = useRef<number | null>(null);

  const patchThread = (id: number, f: (items: AiItem[]) => AiItem[]) =>
    qc.setQueryData<AiThread>(['aiThread', id], (old) => ({ id, title: old?.title ?? '', items: f(old?.items ?? []) }));

  const send = useMutation({
    mutationFn: ({ q, m }: { q: string; m: Mode }) => (m === 'ask' ? api.aiAsk(q, threadId) : api.aiProposePlanChange(q, threadId)),
    onSuccess: (turn: AiTurn) => {
      setPendingText(null);
      patchThread(turn.thread_id, (items) => [...items, ...turn.items]);
      qc.invalidateQueries({ queryKey: ['aiThreads'] });
      ownThread.current = turn.thread_id;
      onThread(turn.thread_id);
      const reply = turn.items[turn.items.length - 1];
      setAnnounce(reply?.kind === 'answer' ? reply.body.answer_markdown : t('ai.panel.proposalTitle'));
    },
    onError: (_, { q }) => {
      // Nothing was saved: give the text back so it can be sent again.
      setPendingText(null);
      setText(q);
    },
  });
  const busy = send.isPending;
  const settle = (item: AiItem) => patchThread(item.thread_id, (items) => items.map((x) => (x.id === item.id ? item : x)));
  const items = threadId === null ? [] : thread.data?.items ?? [];

  useEffect(() => {
    const el = logRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [items.length, pendingText, threadId]);

  // The user opened another thread: drop the previous one's error, pending text and
  // announcement. A new thread created by our own send keeps them.
  useEffect(() => {
    if (threadId !== null && threadId === ownThread.current) return;
    ownThread.current = null;
    send.reset();
    setPendingText(null);
    setAnnounce('');
    inputRef.current?.focus();
  }, [threadId]);

  const submit = (q: string) => {
    const question = q.trim();
    if (!question || busy || !ready) return;
    setPendingText(question);
    setText('');
    send.mutate({ q: question, m: mode });
  };

  return (
    <section className="chart-card ai-conversation" aria-label={t('ai.page.chat')}>
      {ready && (
        <>
          <div className="segmented ai-modes" role="radiogroup" aria-label={t('ai.page.mode')}>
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
        </>
      )}
      <div className="ai-log" ref={logRef} tabIndex={0} aria-label={thread.data?.title || t('ai.page.newChat')}>
        {mode === 'propose' && <p className="field-help">{t('ai.panel.proposeIntro')}</p>}
        {thread.isError && <p className="status-bad" role="alert">{errorText(thread.error, aiErrors())}</p>}
        {items.length === 0 && pendingText === null && !thread.isLoading && <p className="muted ai-empty">{t('ai.page.emptyChat')}</p>}
        {items.map((it) => <Item key={it.id} it={it} onSettled={settle} />)}
        {pendingText !== null && <UserBubble text={pendingText} />}
        {busy && <p className="muted" aria-busy="true">{t('ai.panel.sending')}</p>}
      </div>
      <p className="sr-only" aria-live="polite">{announce}</p>
      {send.isError && <p className="notice notice-bad" role="alert">{errorText(send.error, aiErrors())}</p>}
      {ready && (
        <>
          {mode === 'ask' && (
            <div className="chip-row ai-quick">
              {(['quick1', 'quick2', 'quick3'] as const).map((k) => {
                const q = t(`ai.panel.${k}`);
                return <button key={k} type="button" className="preset-btn" disabled={busy} onClick={() => submit(q)}>{q}</button>;
              })}
            </div>
          )}
          <form
            className="ai-compose"
            onSubmit={(e) => {
              e.preventDefault();
              submit(text);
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
                  submit(text);
                }
              }}
            />
            <button type="submit" className="btn-primary" disabled={!text.trim() || busy} aria-busy={busy}>
              <SendHorizontal size={16} aria-hidden />{busy ? t('ai.panel.sending') : t('ai.panel.send')}
            </button>
          </form>
        </>
      )}
    </section>
  );
}

/** Saved weekly reviews, newest first, with Generate (or Regenerate when there is one today). */
function Reviews({ ready }: { ready: boolean }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const reviews = useQuery({ queryKey: ['aiReviews'], queryFn: api.aiReviews });
  const hasToday = reviews.data?.[0]?.day === localToday();
  const generate = useMutation({
    mutationFn: (force: boolean) => api.aiWeeklyReview(force),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['aiReviews'] }),
  });
  const busy = generate.isPending;
  return (
    <section className="chart-card" aria-label={t('ai.page.reviews')} aria-busy={busy}>
      <CardHeader
        icon={<Bot size={18} color="var(--text-muted)" />}
        title={t('ai.page.reviews')}
        right={ready && (
          <button type="button" className="btn-primary" disabled={busy || reviews.isLoading} aria-busy={busy} onClick={() => generate.mutate(hasToday)}>
            <RefreshCw size={16} aria-hidden className={busy ? 'ai-spin' : undefined} />
            {busy ? t('ai.card.generating') : hasToday ? t('ai.card.refresh') : t('ai.card.generate')}
          </button>
        )}
      />
      {(generate.isError || reviews.isError) && (
        <p className="notice notice-bad" role="alert">{errorText(generate.error ?? reviews.error, aiErrors())}</p>
      )}
      {reviews.data?.length === 0 && !busy && <p className="muted">{t('ai.page.noReviews')}</p>}
      <div className="ai-review-list">
        {reviews.data?.map((r, i) => (
          <details key={r.id} className="ai-review-item" open={i === 0}>
            <summary>
              <span className="ai-review-day">{fmtDate(r.day)} <span className="ai-review-time">{fmtTime(r.generated_at)}</span></span>
              <span className="ai-meta">{fmtMeta(r.model, r.cost_usd, r.tokens)}</span>
              <ChevronDown size={16} aria-hidden className="ai-chevron" />
            </summary>
            <div className="ai-review">
              {r.highlights.length > 0 && (
                <div className="ai-highlights">
                  <div className="field-label">{t('ai.card.highlights')}</div>
                  <ul>{r.highlights.map((h) => <li key={h}>{h}</li>)}</ul>
                </div>
              )}
              <Markdown text={r.text_markdown} />
            </div>
          </details>
        ))}
      </div>
    </section>
  );
}

/**
 * The AI coach page: saved chats (ask and plan-change proposals) and the weekly-review history.
 * Everything is stored in the local database; without a key and consent only the history is
 * shown, under the setup call-to-action.
 */
export function CoachPage({ onOpenSettings }: { onOpenSettings: (section?: string) => void }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const settings = useQuery({ queryKey: ['aiSettings'], queryFn: api.aiSettingsGet });
  const ready = !!settings.data?.configured && !!settings.data.consent;
  const [view, setView] = useState<View>('chat');
  const [threadId, setThreadId] = useState<number | null>(null);
  const [confirming, setConfirming] = useState(false);
  const clear = useMutation({
    mutationFn: api.aiHistoryClear,
    onSuccess: () => {
      setConfirming(false);
      setThreadId(null);
      qc.removeQueries({ queryKey: ['aiThread'] });
      qc.invalidateQueries({ queryKey: ['aiThreads'] });
      qc.invalidateQueries({ queryKey: ['aiReviews'] });
    },
  });

  if (!settings.data) return null;
  return (
    <div className="ai-page">
      {!ready && (settings.data.configured
        ? <AiConsentCard settings={settings.data} />
        : <AiSetupCard configured={false} onOpenSettings={onOpenSettings} />)}
      <div className="ai-page-bar">
        <div className="segmented" role="radiogroup" aria-label={t('ai.page.view')}>
          {(['chat', 'reviews'] as const).map((v) => (
            <button key={v} type="button" role="radio" aria-checked={view === v} className="preset-btn" onClick={() => setView(v)}>
              {v === 'chat' ? t('ai.page.chat') : t('ai.page.reviews')}
            </button>
          ))}
        </div>
        <button type="button" className="btn-ghost btn-danger" onClick={() => setConfirming(true)}>
          <Trash2 size={16} aria-hidden />{t('ai.page.clearHistory')}
        </button>
      </div>
      {confirming && (
        <Confirm
          text={t('ai.page.confirmClearHistory')}
          yes={t('ai.page.confirmClearYes')}
          pending={clear.isPending}
          error={clear.error}
          onYes={() => clear.mutate()}
          onNo={() => setConfirming(false)}
        />
      )}
      {view === 'chat' ? (
        <div className="ai-chat">
          <ThreadList selected={threadId} onSelect={setThreadId} />
          <Conversation threadId={threadId} ready={ready} onThread={setThreadId} />
        </div>
      ) : (
        <Reviews ready={ready} />
      )}
      <p className="ai-disclaimer">{t('ai.panel.disclaimer')}</p>
    </div>
  );
}
