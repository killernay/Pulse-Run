import React, { useId, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { ClipboardCheck } from 'lucide-react';
import {
  api,
  errorText,
  SCREENING_ADVISORY,
  SCREENING_CONDITIONS,
  SCREENING_INTENSITIES,
  SCREENING_SYMPTOMS,
  type ScreeningAnswers,
  type ScreeningHeadline,
  type ScreeningIntensity,
  type ScreeningStatus,
  type ScreeningUpdated,
} from '../api';
import { fmtDate } from '../i18n/format';
import { localToday } from './TrainingTab';

export const SCREENING_KEY = ['screening'] as const;

/** Notice tone of each headline. */
const TONE: Record<ScreeningHeadline, 'good' | 'warn' | 'bad'> = {
  stop: 'bad',
  see_doctor_first: 'bad',
  moderate_only: 'warn',
  moderate: 'warn',
  cleared: 'good',
  ok: 'good',
};

const fieldset: React.CSSProperties = { border: 0, padding: 0, margin: 0 };
const checkRow: React.CSSProperties = { display: 'flex', alignItems: 'flex-start', gap: 8, cursor: 'pointer' };
const checkBox: React.CSSProperties = { accentColor: 'var(--brand)', marginTop: 4 };

/**
 * Records the doctor's OK right under a result that blocks training, so the plan opens
 * at once instead of sending the user to Settings.
 */
function ClearanceNow({ status, onSaved }: { status: ScreeningStatus; onSaved: (u: ScreeningUpdated) => void }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const id = useId();
  const today = localToday();
  // A symptom-driven result needs a doctor's OK given on or after that Screening.
  const min = status.decision.counted_symptoms.length > 0 ? status.latest?.day : undefined;
  const [day, setDay] = useState(today);
  const save = useMutation({
    mutationFn: api.screeningRecordClearance,
    onSuccess: (u) => {
      qc.setQueryData(SCREENING_KEY, u.status);
      qc.invalidateQueries({ queryKey: ['plan'] });
      qc.invalidateQueries({ queryKey: ['onboarding'] });
      onSaved(u);
    },
  });
  const future = day > today;
  const beforeSymptoms = min != null && day !== '' && day < min;
  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: 8, marginTop: 12, paddingTop: 12, borderTop: '1px solid var(--border)' }}>
      <p style={{ fontWeight: 600 }}>{t('screening.clearNow.title')}</p>
      <p className="field-help">{t('screening.clearNow.help')}</p>
      <div style={{ display: 'flex', gap: 8, alignItems: 'flex-end', flexWrap: 'wrap' }}>
        <div className="field" style={{ maxWidth: 220 }}>
          <label className="field-label" htmlFor={id}>{t('screening.settings.clearanceDate')}</label>
          <input id={id} className="form-input" type="date" min={min} max={today} value={day} aria-invalid={future || beforeSymptoms} onChange={(e) => setDay(e.target.value)} />
        </div>
        <button type="button" className="btn-primary" disabled={!day || future || beforeSymptoms || save.isPending} aria-busy={save.isPending} onClick={() => save.mutate(day)}>
          {t('screening.clearNow.save')}
        </button>
      </div>
      {future && <span className="field-help status-bad">{t('screening.settings.clearanceFuture')}</span>}
      {beforeSymptoms && <span className="field-help status-bad">{t('screening.clearNow.afterSymptoms', { date: fmtDate(min) })}</span>}
      {save.isError && <span className="status-bad" role="alert">{errorText(save.error)}</span>}
    </div>
  );
}

/**
 * What the latest Screening means for training: headline, why, advice. A result that blocks
 * training also lets the user record the doctor's OK in place.
 */
export function ScreeningResult({ status }: { status: ScreeningStatus }) {
  const { t } = useTranslation();
  const [saved, setSaved] = useState<ScreeningUpdated | null>(null);
  const d = status.decision;
  if (!d.headline || !d.reason) return null;
  return (
    <div className={`notice notice-${TONE[d.headline]}`} role="status">
      <p style={{ fontWeight: 600 }}>{t(`screening.headline.${d.headline}`)}</p>
      <p className="field-help">{t(`screening.reason.${d.reason}`)}</p>
      {!d.plan_allowed && <p>{t('screening.noPlan')}</p>}
      {d.plan_allowed && !d.strides_allowed && <p>{t('screening.stridesOff')}</p>}
      {saved && <p className="status-good">{t(saved.plan_seeded ? 'screening.clearNow.seeded' : 'screening.clearNow.saved')}</p>}
      {d.advice.length > 0 && (
        <ul style={{ margin: '6px 0 0', paddingLeft: 20 }}>
          {d.advice.map((a) => <li key={a}>{t(`screening.advice.${a}`)}</li>)}
        </ul>
      )}
      {!d.plan_allowed && <ClearanceNow status={status} onSaved={setSaved} />}
    </div>
  );
}

function CheckList<K extends string>({ legend, keys, label, value, onChange }: {
  legend: string; keys: readonly K[]; label: (k: K) => string; value: K[]; onChange: (v: K[]) => void;
}) {
  return (
    <fieldset className="field" style={fieldset}>
      <legend className="field-label" style={{ marginBottom: 6 }}>{legend}</legend>
      {keys.map((k) => (
        <label key={k} style={checkRow}>
          <input
            type="checkbox"
            style={checkBox}
            checked={value.includes(k)}
            onChange={(e) => onChange(e.target.checked ? [...value, k] : value.filter((x) => x !== k))}
          />
          <span>{label(k)}</span>
        </label>
      ))}
    </fieldset>
  );
}

function Choice<K extends string>({ legend, keys, label, value, onChange }: {
  legend: string; keys: readonly K[]; label: (k: K) => string; value: K | null; onChange: (v: K) => void;
}) {
  const id = useId();
  return (
    <div className="field">
      <span className="field-label" id={id}>{legend}</span>
      <div className="segmented" role="radiogroup" aria-labelledby={id}>
        {keys.map((k) => (
          <button key={k} type="button" role="radio" aria-checked={value === k} className="preset-btn" onClick={() => onChange(k)}>
            {label(k)}
          </button>
        ))}
      </div>
    </div>
  );
}

/**
 * The Screening questions (ACSM 2015 logic, Pulse Run wording). Submitting records the answers;
 * the result is shown under the form and passed to `onDone`.
 */
export function ScreeningForm({ initial, newSymptom = false, onDone }: {
  initial?: ScreeningAnswers | null; newSymptom?: boolean; onDone?: (u: ScreeningUpdated) => void;
}) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  // Follows the cache, so recording the doctor's OK below the result updates it.
  const { data: live } = useQuery({ queryKey: SCREENING_KEY, queryFn: api.screeningStatus });
  const [active, setActive] = useState<'yes' | 'no' | null>(initial ? (initial.active ? 'yes' : 'no') : null);
  const [conditions, setConditions] = useState(initial?.conditions ?? []);
  const [symptoms, setSymptoms] = useState(initial?.symptoms ?? []);
  const [advisory, setAdvisory] = useState(initial?.advisory ?? []);
  const [intensity, setIntensity] = useState<ScreeningIntensity>(initial?.intensity ?? 'moderate');
  const [tried, setTried] = useState(false);
  const submit = useMutation({
    mutationFn: (a: ScreeningAnswers) => api.screeningSubmit(a, newSymptom),
    onSuccess: (u) => {
      qc.setQueryData(SCREENING_KEY, u.status);
      qc.invalidateQueries({ queryKey: ['plan'] });
      qc.invalidateQueries({ queryKey: ['onboarding'] });
      onDone?.(u);
    },
  });

  const onSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    setTried(true);
    if (active == null) return;
    submit.mutate({ active: active === 'yes', conditions, symptoms, advisory, intensity });
  };

  return (
    <form onSubmit={onSubmit} noValidate style={{ display: 'flex', flexDirection: 'column', gap: 20 }}>
      {newSymptom && <p className="notice notice-warn">{t('screening.settings.newSymptomHelp')}</p>}
      <div>
        <Choice
          legend={t('screening.q.active')}
          keys={['yes', 'no'] as const}
          label={(k) => t(`screening.${k}`)}
          value={active}
          onChange={setActive}
        />
        {tried && active == null && <span className="field-help status-bad" role="alert">{t('screening.answerActive')}</span>}
      </div>
      <CheckList
        legend={t('screening.q.conditions')}
        keys={SCREENING_CONDITIONS}
        label={(k) => t(`screening.condition.${k}`)}
        value={conditions}
        onChange={setConditions}
      />
      <CheckList
        legend={t('screening.q.symptoms')}
        keys={SCREENING_SYMPTOMS}
        label={(k) => t(`screening.symptom.${k}`)}
        value={symptoms}
        onChange={setSymptoms}
      />
      <CheckList
        legend={t('screening.q.advisory')}
        keys={SCREENING_ADVISORY}
        label={(k) => t(`screening.advisory.${k}`)}
        value={advisory}
        onChange={setAdvisory}
      />
      <Choice
        legend={t('screening.q.intensity')}
        keys={SCREENING_INTENSITIES}
        label={(k) => t(`screening.intensity.${k}`)}
        value={intensity}
        onChange={setIntensity}
      />
      <p className="field-help">{t('screening.disclaimer')}</p>
      {submit.isError && <p className="notice notice-bad" role="alert">{errorText(submit.error)}</p>}
      {submit.isSuccess && <ScreeningResult status={live ?? submit.data.status} />}
      <div>
        <button type="submit" className="btn-primary" disabled={submit.isPending} aria-busy={submit.isPending}>
          <ClipboardCheck size={16} aria-hidden />
          {submit.isPending ? t('screening.submitting') : t('screening.submit')}
        </button>
      </div>
    </form>
  );
}

/** Asks to answer (or re-answer) the Screening, or says training is off; nothing when all is fine. */
export function ScreeningBanner({ onOpen }: { onOpen: () => void }) {
  const { t } = useTranslation();
  const { data } = useQuery({ queryKey: SCREENING_KEY, queryFn: api.screeningStatus });
  if (!data) return null;
  const d = data.decision;
  const text = !d.push_allowed ? t('screening.banner.blocked') : d.rescreen ? t(`screening.banner.${d.rescreen}`) : null;
  if (!text) return null;
  return (
    <div className={`notice ${d.push_allowed ? 'notice-warn' : 'notice-bad'} no-print`} role="status" style={{ display: 'flex', alignItems: 'center', gap: 12, justifyContent: 'space-between' }}>
      <span>{text}</span>
      <button type="button" className="btn" onClick={onOpen}>
        <ClipboardCheck size={16} aria-hidden />{t('screening.banner.open')}
      </button>
    </div>
  );
}
