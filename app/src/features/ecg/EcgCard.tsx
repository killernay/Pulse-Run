import React, { useEffect, useMemo, useRef, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import type { TFunction } from 'i18next';
import { useTranslation } from 'react-i18next';
import { Upload, HeartPulse } from 'lucide-react';
import { ApiError, api, errorText, type EcgListItem } from '../../api';
import { CardHeader, Empty, vars } from '../../components/exercise/shared';
import { fmtDateTime, fmtNum } from '../../i18n/format';
import { usePrefersReducedMotion } from '../../hooks/usePrefersReducedMotion';
import { EcgStrip } from './EcgStrip';
import { ecgGroup, ecgStyle, type EcgGroup } from './ecg';
import './ecg.css';

/** Section id other pages scroll to. */
export const ECG_CARD_ID = 'ecg-card';

/** "Show this recording": `nonce` makes a repeated request for the same recording count again. */
export interface EcgFocus {
  at: string;
  nonce: number;
}

type Filter = 'all' | Exclude<EcgGroup, 'other'>;
const FILTERS: Filter[] = ['all', 'af', 'sinus'];

function ClassChip({ classification }: { classification: string }) {
  const { t } = useTranslation();
  const { color } = ecgStyle(classification);
  return (
    <span className="chip ecg-chip" style={vars({ '--ecg-c': color })}>
      <span className="ecg-chip-dot" aria-hidden />
      {classification || t('ecg.unclassified')}
    </span>
  );
}

/** Notice for recordings imported before waveforms were stored, with a link to the import section. */
function NoWaveform({ onOpenImport }: { onOpenImport: () => void }) {
  const { t } = useTranslation();
  return (
    <div className="notice ecg-notice" role="note">
      <p>{t('ecg.noWaveform')}</p>
      <button type="button" className="btn" onClick={onOpenImport}><Upload size={16} aria-hidden />{t('ecg.openImport')}</button>
    </div>
  );
}

/** One strip with its heading; loads the samples when the recording has them. */
function Slot({ item, onOpenImport }: { item: EcgListItem; onOpenImport: () => void }) {
  const { t } = useTranslation();
  const wave = useQuery({
    queryKey: ['ecgWaveform', item.recorded_at],
    queryFn: () => api.ecgWaveform(item.recorded_at),
    enabled: item.has_waveform,
    staleTime: Infinity,
    retry: (n, err) => n < 1 && !(err instanceof ApiError && err.code === 'not_found'),
  });
  const w = wave.data;
  const missing = !item.has_waveform || (wave.error instanceof ApiError && wave.error.code === 'not_found');
  return (
    <figure className="ecg-slot">
      <figcaption className="ecg-slot-head">
        <strong className="num">{fmtDateTime(item.recorded_at)}</strong>
        <ClassChip classification={item.classification} />
        {w && (
          <span className="ecg-meta num">
            {t('ecg.meta', { lead: w.lead, rate: fmtNum(w.sample_rate_hz, 0), seconds: fmtNum(w.samples.length / w.sample_rate_hz, 0) })}
          </span>
        )}
        {item.device && <span className="ecg-meta">{item.device}</span>}
      </figcaption>
      {missing ? (
        <NoWaveform onOpenImport={onOpenImport} />
      ) : wave.isError ? (
        <p className="status-bad" role="alert">{t('ecg.loadError', { error: errorText(wave.error) })}</p>
      ) : w ? (
        <EcgStrip wave={w} />
      ) : (
        <div className="skeleton ecg-skeleton" aria-busy="true" aria-label={t('ecg.loading')} />
      )}
    </figure>
  );
}

function rowLabel(item: EcgListItem, slot: string | null, t: TFunction): string {
  const parts = [fmtDateTime(item.recorded_at), item.classification || t('ecg.unclassified')];
  if (item.device) parts.push(item.device);
  if (!item.has_waveform) parts.push(t('ecg.rowNoWaveform'));
  if (slot) parts.push(slot);
  return parts.join(', ');
}

export function EcgCard({ focus, settled, onOpenSettings }: {
  focus: EcgFocus | null;
  /** The page above has finished loading, so scrolling to this card will not be undone by a layout shift. */
  settled: boolean;
  onOpenSettings: (section?: string) => void;
}) {
  const { t } = useTranslation();
  const reduced = usePrefersReducedMotion();
  const list = useQuery({ queryKey: ['ecgList'], queryFn: () => api.ecgList(500) });
  const items = useMemo(() => list.data ?? [], [list.data]);
  const [filter, setFilter] = useState<Filter>('all');
  const [compare, setCompare] = useState(false);
  const [slots, setSlots] = useState<[string | null, string | null]>([null, null]);
  const [active, setActive] = useState<0 | 1>(0);
  const [cursor, setCursor] = useState(0);
  const sectionRef = useRef<HTMLElement>(null);
  const listRef = useRef<HTMLUListElement>(null);
  const handled = useRef(0);
  const openImport = () => onOpenSettings('import-data');

  const byTime = (at: string | null) => items.find((i) => i.recorded_at === at) ?? null;
  // Defaults: the newest recording with a trace on top; for Compare, the newest one of the other kind below it.
  const top = byTime(slots[0]) ?? items.find((i) => i.has_waveform) ?? items[0] ?? null;
  const lower = useMemo(() => {
    if (!compare || !top) return null;
    const chosen = items.find((i) => i.recorded_at === slots[1]);
    if (chosen) return chosen;
    const others = items.filter((i) => i.has_waveform && i.recorded_at !== top.recorded_at);
    return others.find((i) => ecgGroup(i.classification) !== ecgGroup(top.classification)) ?? others[0] ?? null;
  }, [compare, items, slots, top]);

  const visible = useMemo(
    () => items.filter((i) => filter === 'all' || ecgGroup(i.classification) === filter),
    [items, filter],
  );
  const missingCount = items.filter((i) => !i.has_waveform).length;

  // A request from Today: show that recording on top (single view), then scroll here once the page has settled.
  const [pending, setPending] = useState(0);
  useEffect(() => {
    if (!focus || focus.nonce === handled.current || !list.isSuccess) return;
    handled.current = focus.nonce;
    if (items.some((i) => i.recorded_at === focus.at)) {
      setSlots([focus.at, null]);
      setCompare(false);
      setActive(0);
      setFilter('all');
    }
    setPending(focus.nonce);
  }, [focus, items, list.isSuccess]);
  useEffect(() => {
    if (!pending || !settled) return;
    sectionRef.current?.scrollIntoView({ block: 'start', behavior: reduced ? 'auto' : 'smooth' });
    sectionRef.current?.focus({ preventScroll: true });
    setPending(0);
  }, [pending, settled, reduced]);

  const choose = (at: string) => {
    if (!compare) setSlots([at, slots[1]]);
    else if (active === 0) {
      setSlots([at, slots[1]]);
      setActive(1);
    } else setSlots([top?.recorded_at ?? at, at]);
  };
  const toggleCompare = () => {
    setCompare((c) => !c);
    setActive(compare ? 0 : 1);
    if (!compare) setSlots([top?.recorded_at ?? null, null]);
  };

  const at = Math.min(cursor, Math.max(visible.length - 1, 0));
  const onListKey = (e: React.KeyboardEvent) => {
    const last = visible.length - 1;
    const next =
      e.key === 'ArrowDown' || e.key === 'ArrowRight' ? Math.min(at + 1, last)
      : e.key === 'ArrowUp' || e.key === 'ArrowLeft' ? Math.max(at - 1, 0)
      : e.key === 'Home' ? 0
      : e.key === 'End' ? last
      : null;
    if (next == null) return;
    e.preventDefault();
    setCursor(next);
    listRef.current?.querySelectorAll<HTMLButtonElement>('button.ecg-row')[next]?.focus();
  };

  /** Which strip shows `i`: 0 top, 1 below, null none. */
  const slotOf = (i: EcgListItem): 0 | 1 | null =>
    top && i.recorded_at === top.recorded_at ? 0 : lower && i.recorded_at === lower.recorded_at ? 1 : null;
  const slotText = (s: 0 | 1 | null) => (s == null ? null : t(!compare ? 'ecg.shown' : s === 0 ? 'ecg.shownTop' : 'ecg.shownLower'));

  return (
    <section className="chart-card reveal" style={vars({ '--i': 8 })} id={ECG_CARD_ID} ref={sectionRef} tabIndex={-1} aria-label={t('ecg.title')}>
      <CardHeader
        icon={<HeartPulse size={18} color="var(--text-muted)" />}
        title={t('ecg.title')}
        subtitle={t('ecg.subtitle')}
        right={
          items.length > 0 && (
            <>
              <div className="ecg-filters" role="group" aria-label={t('ecg.filterLabel')}>
                {FILTERS.map((f) => (
                  <button key={f} type="button" className={`preset-btn${filter === f ? ' active' : ''}`} aria-pressed={filter === f} onClick={() => { setFilter(f); setCursor(0); }}>
                    {t(`ecg.filter.${f}`)}
                  </button>
                ))}
              </div>
              <button type="button" className={`preset-btn${compare ? ' active' : ''}`} aria-pressed={compare} onClick={toggleCompare} disabled={items.filter((i) => i.has_waveform).length < 2}>
                {t('ecg.compare')}
              </button>
            </>
          )
        }
      />
      {list.isError && <p className="status-bad" role="alert">{t('ecg.loadError', { error: errorText(list.error) })}</p>}
      {list.isLoading && <div className="skeleton" style={{ height: 160 }} aria-busy="true" aria-label={t('ecg.loading')} />}
      {list.isSuccess && items.length === 0 && <Empty>{t('ecg.empty')}</Empty>}
      {items.length > 0 && (
        <>
          {compare && (
            <div className="ecg-slots no-print" role="group" aria-label={t('ecg.slotLabel')}>
              {([0, 1] as const).map((s) => (
                <button key={s} type="button" className={`preset-btn${active === s ? ' active' : ''}`} aria-pressed={active === s} onClick={() => setActive(s)}>
                  {t(s === 0 ? 'ecg.slotTop' : 'ecg.slotLower')}
                </button>
              ))}
            </div>
          )}
          {visible.length === 0 ? (
            <Empty>{t('ecg.filterEmpty')}</Empty>
          ) : (
            <ul className="ecg-list no-print" ref={listRef} aria-label={t('ecg.listLabel')} onKeyDown={onListKey}>
              {visible.map((i, n) => {
                const slot = slotOf(i);
                return (
                  <li key={i.recorded_at}>
                    <button
                      type="button"
                      className={`ecg-row${slot != null ? ' ecg-row--on' : ''}${i.has_waveform ? '' : ' ecg-row--bare'}`}
                      style={vars({ '--ecg-c': ecgStyle(i.classification).color })}
                      aria-pressed={slot != null}
                      aria-label={rowLabel(i, slotText(slot), t)}
                      tabIndex={n === at ? 0 : -1}
                      onFocus={() => setCursor(n)}
                      onClick={() => choose(i.recorded_at)}
                    >
                      <span className="ecg-row-when num">{fmtDateTime(i.recorded_at)}</span>
                      <ClassChip classification={i.classification} />
                      {slot != null && <span className="ecg-row-slot" aria-hidden>{compare ? slot + 1 : '●'}</span>}
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
          {missingCount > 0 && missingCount < items.length && (
            <p className="field-help ecg-more">
              {t('ecg.someMissing', { n: fmtNum(missingCount) })}{' '}
              <button type="button" className="btn-ghost" onClick={openImport}>{t('ecg.openImport')}</button>
            </p>
          )}
          <div className="ecg-strips">
            {top && <Slot item={top} onOpenImport={openImport} />}
            {compare && !lower && <p className="field-help">{t('ecg.compareEmpty')}</p>}
            {lower && <Slot item={lower} onOpenImport={openImport} />}
          </div>
          {missingCount < items.length && <p className="ecg-legend num">{t('ecg.legend')}</p>}
          <p className="field-help">{t('ecg.disclaimer')}</p>
        </>
      )}
    </section>
  );
}
