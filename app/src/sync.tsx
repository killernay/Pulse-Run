import React, { useEffect } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { RefreshCw } from 'lucide-react';
import { api, errorText, onEvent, type DataChanged, type SyncMessage, type SyncStart, type SyncStatus } from './api';
import i18n from './i18n';
import { fmtNum, fmtStamp } from './i18n/format';

export const SYNC_KEY = ['syncStatus'] as const;

/**
 * Wires backend events into react-query: 'sync://status' replaces the cached sync status and
 * 'data://changed' invalidates every data query. Mount once at the app root.
 */
export function useBackendEvents() {
  const qc = useQueryClient();
  useEffect(() => {
    // An event is fresher than any in-flight sync_status fetch: drop the fetch so it cannot overwrite it.
    const offStatus = onEvent<SyncStatus>('sync://status', (s) => {
      void qc.cancelQueries({ queryKey: SYNC_KEY });
      qc.setQueryData(SYNC_KEY, s);
    });
    const offData = onEvent<DataChanged>('data://changed', () =>
      qc.invalidateQueries({ predicate: (q) => q.queryKey[0] !== SYNC_KEY[0] }),
    );
    return () => {
      offStatus();
      offData();
    };
  }, [qc]);
}

export function useSyncStatus() {
  return useQuery({ queryKey: SYNC_KEY, queryFn: api.syncStatus, refetchInterval: 60_000 });
}

/** `sync_now`, refreshing the cached status right after the backend accepts it. */
export function useSyncNow() {
  const qc = useQueryClient();
  return useMutation<SyncStart>({
    mutationFn: api.syncNow,
    onSuccess: () => qc.invalidateQueries({ queryKey: SYNC_KEY }),
  });
}

/** True when the message reports a failed attempt. */
export const isSyncFailure = (m: SyncMessage | null | undefined): boolean =>
  !!m && m.code !== 'running' && m.code !== 'ok';

/** Localized text of the backend's sync message. */
export function syncMessageText(m: SyncMessage | null | undefined): string | null {
  if (!m) return null;
  switch (m.code) {
    case 'running':
      return i18n.t('common.sync.msg.running');
    case 'ok': {
      const text = i18n.t('common.sync.msg.ok', {
        metrics: fmtNum(m.metrics),
        activities: fmtNum(m.activities),
        nights: fmtNum(m.sleep_nights),
      });
      return m.skipped > 0 ? `${text} · ${i18n.t('common.sync.msg.skipped', { n: fmtNum(m.skipped) })}` : text;
    }
    case 'failed':
      return i18n.t('common.sync.msg.failed', { detail: m.detail });
    default:
      return i18n.t(`common.sync.msg.${m.code}`);
  }
}

export function syncStartText(r: SyncStart): string | null {
  if (r.status === 'not_connected') return i18n.t('common.sync.notConnected');
  if (r.status === 'already_running') return i18n.t('common.sync.alreadyRunning');
  return null;
}

/** Sidebar pill: state dot + last success; click to sync now. */
export function SyncPill() {
  const { t } = useTranslation();
  const { data: s, isError } = useSyncStatus();
  const run = useSyncNow();
  const running = !!s?.running || run.isPending;
  const failed = !running && isSyncFailure(s?.message) && s?.last_run != null && s.last_run !== s.last_ok;
  const dot = running ? 'var(--brand)' : isError || failed ? 'var(--bad)' : s?.last_ok ? 'var(--good)' : 'var(--data-neutral)';
  const note = run.isError ? errorText(run.error) : run.data ? syncStartText(run.data) : null;
  const line2 = running
    ? (syncMessageText(s?.message) ?? t('common.sync.running'))
    : failed
      ? syncMessageText(s!.message)!
      : s?.last_ok
        ? t('common.sync.last', { when: fmtStamp(s.last_ok) })
        : t('common.sync.never');

  return (
    <button
      type="button"
      className="sync-pill"
      onClick={() => run.mutate()}
      disabled={running}
      aria-busy={running}
      title={note ?? t('common.sync.now')}
      aria-label={`${t('common.sync.now')} · ${line2}`}
    >
      {running ? (
        <RefreshCw size={14} className="spin" aria-hidden />
      ) : (
        <span className="sync-dot" style={{ '--sync-dot': dot } as React.CSSProperties} aria-hidden />
      )}
      <span className="sync-pill-text" aria-live="polite">
        <b>{running ? t('common.sync.runningShort') : t('common.sync.pill')}</b>
        <span>{note ?? line2}</span>
      </span>
    </button>
  );
}
