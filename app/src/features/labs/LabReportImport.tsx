import { useState } from 'react';
import { useMutation, useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { AlertTriangle, Check, Copy, FileScan, Plus, Trash2, Upload } from 'lucide-react';
import { api, errorText, pickFile, type AiSettings, type LabKnownTest, type LabScan } from '../../api';
import i18n from '../../i18n';
import { aiErrors, fmtMeta } from '../ai/format';
import { fmtDate, fmtNum } from '../../i18n/format';
import { emptyRow, flagOf, fromExtraction, locate, pendingCount, saveBlocker, toSave, type EditRow } from './review';
import './labs.css';

/** Where AI requests go, for the "sends only this text to …" note. */
function aiHost(s: AiSettings): string {
  if (s.provider === 'openrouter') return 'openrouter.ai';
  try {
    return new URL(s.custom_base_url).host;
  } catch {
    return s.custom_base_url;
  }
}

/** Error-code texts of the report commands (`labs.errors.<code>`) on top of the AI ones. */
function labErrors(): Record<string, string> {
  return { ...aiErrors(), ...(i18n.t('labs.errors', { returnObjects: true }) as Record<string, string>) };
}

type Mode = 'choose' | 'review' | 'manual';

/** The report page with the hovered row's region highlighted (when its position is known). */
function ReportImage({ scan, row }: { scan: LabScan; row: EditRow | null }) {
  const { t } = useTranslation();
  const line = row ? locate(row, scan.lines) : null;
  const [page, setPage] = useState(0);
  const shown = line?.page ?? page;
  const p = scan.pages[shown];
  if (!p) return null;
  return (
    <figure className="lab-page" aria-label={t('labs.reportImage')}>
      <div className="lab-page-frame">
        <img src={p.image} width={p.width} height={p.height} alt={t('labs.reportImage')} />
        {line && (
          <div
            className="lab-highlight"
            style={{
              left: `${line.bbox[0] * 100}%`,
              top: `${line.bbox[1] * 100}%`,
              width: `${line.bbox[2] * 100}%`,
              height: `${line.bbox[3] * 100}%`,
            }}
          />
        )}
      </div>
      {scan.pages.length > 1 && (
        <figcaption className="lab-pages">
          {scan.pages.map((_, i) => (
            <button key={i} type="button" className="btn-ghost" aria-pressed={i === shown} onClick={() => setPage(i)}>
              {t('labs.page', { n: i + 1 })}
            </button>
          ))}
        </figcaption>
      )}
    </figure>
  );
}

/** "Show what will be sent to AI": the exact text, collapsed. */
function SentPreview({ text }: { text: string }) {
  const { t } = useTranslation();
  return (
    <details className="lab-sent">
      <summary>{t('labs.showSent')}</summary>
      <p className="field-help">{t('labs.sentNote')}</p>
      <pre>{text}</pre>
    </details>
  );
}

function CopyText({ text }: { text: string }) {
  const { t } = useTranslation();
  const [copied, setCopied] = useState(false);
  return (
    <div className="lab-local-text">
      <div className="lab-local-head">
        <span className="field-label">{t('labs.localText')}</span>
        {text && (
          <button
            type="button"
            className="btn-ghost"
            onClick={() => navigator.clipboard.writeText(text).then(() => setCopied(true))}
          >
            <Copy size={14} aria-hidden />{copied ? t('labs.copied') : t('labs.copy')}
          </button>
        )}
      </div>
      {text ? <textarea readOnly value={text} rows={18} aria-label={t('labs.localText')} /> : <p className="field-help">{t('labs.noLocalText')}</p>}
    </div>
  );
}

/** Date + source fields shared by the review table and the manual form. */
function PanelFields({ date, setDate, source, setSource }: {
  date: string; setDate: (s: string) => void; source: string; setSource: (s: string) => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="lab-panel-fields">
      <label className="field">
        <span className="field-label">{t('labs.date')}</span>
        <input type="date" className="form-input" value={date} onChange={(e) => setDate(e.target.value)} />
      </label>
      <label className="field">
        <span className="field-label">{t('labs.source')}</span>
        <input className="form-input" value={source} maxLength={120} onChange={(e) => setSource(e.target.value)} />
      </label>
    </div>
  );
}

/** Editable rows. In review mode uncertain rows show their reason and an OK button. */
function RowsTable({ rows, setRows, review, known, onHover }: {
  rows: EditRow[];
  setRows: (f: (rows: EditRow[]) => EditRow[]) => void;
  review: boolean;
  known: LabKnownTest[];
  onHover: (row: EditRow | null) => void;
}) {
  const { t } = useTranslation();
  const update = (id: string, patch: Partial<EditRow>) => setRows((rs) => rs.map((r) => (r.id === id ? { ...r, ...patch } : r)));
  const setName = (r: EditRow, name: string) => {
    const k = known.find((x) => x.name.toLowerCase() === name.trim().toLowerCase());
    update(r.id, { name, ...(k && !r.unit ? { unit: k.unit } : {}) });
  };
  return (
    <div className="table-wrap">
      <table className="data-table lab-table">
        <thead>
          <tr>
            <th className="l">{t('labs.test')}</th>
            <th>{t('labs.value')}</th>
            <th className="l">{t('labs.unit')}</th>
            <th>{t('labs.refLow')}</th>
            <th>{t('labs.refHigh')}</th>
            <th />
            {review && <th className="l">{t('labs.status')}</th>}
            <th />
          </tr>
        </thead>
        <tbody onMouseLeave={() => onHover(null)}>
          {rows.map((r) => {
            const pending = r.uncertain && !r.confirmed;
            return (
              <tr key={r.id} className={pending ? 'lab-row-uncertain' : undefined} onMouseEnter={() => onHover(r)} onFocus={() => onHover(r)}>
                <td className="l">
                  <input className="form-input" list="lab-known-tests" value={r.name} aria-label={t('labs.test')} onChange={(e) => setName(r, e.target.value)} />
                </td>
                <td>
                  <input className="form-input lab-num" inputMode="decimal" value={r.value} aria-label={t('labs.value')} onChange={(e) => update(r.id, { value: e.target.value })} />
                </td>
                <td className="l">
                  <input className="form-input lab-unit" value={r.unit} placeholder="?" aria-label={t('labs.unit')} onChange={(e) => update(r.id, { unit: e.target.value })} />
                </td>
                <td>
                  <input className="form-input lab-num" inputMode="decimal" value={r.refLow} aria-label={t('labs.refLow')} onChange={(e) => update(r.id, { refLow: e.target.value })} />
                </td>
                <td>
                  <input className="form-input lab-num" inputMode="decimal" value={r.refHigh} aria-label={t('labs.refHigh')} onChange={(e) => update(r.id, { refHigh: e.target.value })} />
                </td>
                <td className="status-warn">{flagOf(r) ?? ''}</td>
                {review && (
                  <td className="l lab-status">
                    {pending ? (
                      <span className="lab-reason">
                        <AlertTriangle size={14} aria-hidden className="status-warn" />
                        <span>{r.reason}</span>
                        <button type="button" className="btn" onClick={() => update(r.id, { confirmed: true })}>
                          <Check size={14} aria-hidden />{t('labs.ok')}
                        </button>
                      </span>
                    ) : r.uncertain ? (
                      <span className="status-good">{t('labs.checked')}</span>
                    ) : (
                      <span className="field-help">{t('labs.clear')}</span>
                    )}
                  </td>
                )}
                <td>
                  <button type="button" className="btn-ghost btn-icon" aria-label={t('labs.remove')} title={t('labs.remove')} onClick={() => setRows((rs) => rs.filter((x) => x.id !== r.id))}>
                    <Trash2 size={14} aria-hidden />
                  </button>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <datalist id="lab-known-tests">
        {known.map((k) => <option key={k.key} value={k.name} />)}
      </datalist>
    </div>
  );
}

/**
 * Settings → Import data → "Check-up report (photo or PDF)": read the file on this device,
 * optionally let the configured AI extract the values from the header-stripped text, review
 * every row (uncertain ones first, each needing OK), then save through the lab import.
 * Without AI (no key, no consent) the manual form opens beside the text read locally.
 */
export function LabReportImport() {
  const { t } = useTranslation();
  const errors = labErrors();
  const ai = useQuery({ queryKey: ['aiSettings'], queryFn: api.aiSettingsGet });
  const aiReady = !!ai.data?.configured && !!ai.data.consent;
  const extensions = useQuery({ queryKey: ['labReportExtensions'], queryFn: api.labReportExtensions, staleTime: Infinity });

  const [path, setPath] = useState<string | null>(null);
  const [scan, setScan] = useState<LabScan | null>(null);
  const [mode, setMode] = useState<Mode | null>(null);
  const [rows, setRows] = useState<EditRow[]>([]);
  const [date, setDate] = useState('');
  const [source, setSource] = useState('');
  const [hover, setHover] = useState<EditRow | null>(null);

  const startManual = (s: LabScan | null) => {
    setScan(s);
    setRows([emptyRow(), emptyRow(), emptyRow()]);
    setDate('');
    setSource(t('labs.defaultSource'));
    setMode('manual');
  };

  const read = useMutation({
    mutationFn: api.labReportRead,
    onSuccess: (s) => {
      if (aiReady && s.ai_text.trim()) {
        setScan(s);
        setMode('choose');
      } else {
        startManual(s);
      }
    },
    onError: () => startManual(null),
  });
  const extract = useMutation({
    mutationFn: api.labReportExtract,
    onSuccess: (x) => {
      if (x.rows.length === 0) {
        startManual(scan);
        return;
      }
      setRows(fromExtraction(x.rows));
      setDate(x.collected_on ?? '');
      setSource(t('labs.defaultSource'));
      setMode('review');
    },
  });
  const save = useMutation({
    mutationFn: () => api.labReportSave(date, source.trim() || t('labs.defaultSource'), toSave(rows)),
    onSuccess: () => {
      setScan(null);
      setMode(null);
      setRows([]);
    },
  });

  const reset = () => {
    setPath(null);
    setScan(null);
    setMode(null);
    setRows([]);
    read.reset();
    extract.reset();
    save.reset();
  };
  const choose = async () => {
    const p = await pickFile(t('labs.title'), extensions.data ?? ['pdf', 'jpg', 'jpeg', 'png']);
    if (!p) return;
    reset();
    setPath(p);
    read.mutate(p);
  };

  const pending = pendingCount(rows);
  const blocker = saveBlocker(rows, date);
  const known = scan?.known_tests ?? [];
  const busy = read.isPending || extract.isPending || save.isPending;

  return (
    <div className="lab-upload">
      <div className="settings-row">
        <div style={{ minWidth: 0, flex: 1 }}>
          <div className="field-label" style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <FileScan size={16} aria-hidden />{t('labs.title')}
          </div>
          <div className="field-help">{t('labs.help')}</div>
          {path && <div className="field-help" style={{ wordBreak: 'break-all' }}>{path}</div>}
          <div aria-live="polite">
            {read.isPending && <span className="muted">{t('labs.reading')}</span>}
            {extract.isPending && <span className="muted">{t('labs.extracting')}</span>}
            {save.isSuccess && (
              <span className="status-good">{t('labs.saved', { n: fmtNum(save.data.results ?? 0), date: fmtDate(date) })}</span>
            )}
          </div>
        </div>
        <button type="button" className="btn" onClick={choose} disabled={busy} aria-busy={read.isPending}>
          <Upload size={16} aria-hidden />{t('labs.choose')}
        </button>
      </div>

      {read.isError && <p className="status-bad">{t('labs.readFailed', { error: errorText(read.error, errors) })}</p>}
      {scan && scan.pages_skipped > 0 && <p className="field-help">{t('labs.pagesSkipped', { n: scan.pages.length })}</p>}

      {mode === 'choose' && scan && (
        <div className="lab-choose">
          <p className="field-help">
            {t(scan.method === 'ocr' ? 'labs.readOcr' : 'labs.readText', { n: fmtNum(scan.lines.length) })}
          </p>
          <div className="lab-actions">
            <button type="button" className="btn-primary" disabled={busy} onClick={() => extract.mutate(scan.ai_text)}>
              {t('labs.sendAi')}
            </button>
            <button type="button" className="btn" disabled={busy} onClick={() => startManual(scan)}>{t('labs.manual')}</button>
          </div>
          {ai.data && <p className="field-help">{t('labs.sendAiHelp', { host: aiHost(ai.data) })}</p>}
          <SentPreview text={scan.ai_text} />
          {extract.isError && <p className="status-bad">{errorText(extract.error, errors)}</p>}
        </div>
      )}

      {mode === 'review' && scan && (
        <div className="lab-review">
          <ReportImage scan={scan} row={hover} />
          <div className="lab-review-main">
            {extract.data && <p className="field-help">{fmtMeta(extract.data.model, extract.data.cost_usd, extract.data.tokens)}</p>}
            {pending > 0 && <p className="notice notice-warn">{t('labs.pending', { n: fmtNum(pending) })}</p>}
            <PanelFields date={date} setDate={setDate} source={source} setSource={setSource} />
            <RowsTable rows={rows} setRows={setRows} review known={known} onHover={setHover} />
            <SentPreview text={scan.ai_text} />
          </div>
        </div>
      )}

      {mode === 'manual' && (
        <div className="lab-review">
          <CopyText text={scan?.text ?? ''} />
          <div className="lab-review-main">
            <p className="notice">{read.isError ? t('labs.manualAfterError') : aiReady ? t('labs.manualHelp') : t('labs.aiOff')}</p>
            <PanelFields date={date} setDate={setDate} source={source} setSource={setSource} />
            <RowsTable rows={rows} setRows={setRows} review={false} known={known} onHover={() => {}} />
          </div>
        </div>
      )}

      {(mode === 'review' || mode === 'manual') && (
        <div className="lab-actions">
          <button type="button" className="btn" onClick={() => setRows((rs) => [...rs, emptyRow()])}>
            <Plus size={14} aria-hidden />{t('labs.addRow')}
          </button>
          <button type="button" className="btn-primary" disabled={blocker != null || busy} aria-busy={save.isPending} onClick={() => save.mutate()}>
            {t('labs.save')}
          </button>
          <button type="button" className="btn-ghost" onClick={reset} disabled={busy}>{t('labs.cancel')}</button>
          {blocker && <span className="field-help">{t(`labs.blocked.${blocker}`)}</span>}
          {save.isError && <span className="status-bad">{errorText(save.error, errors)}</span>}
        </div>
      )}
    </div>
  );
}
