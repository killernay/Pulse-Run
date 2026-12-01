import React, { useId, useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { Plus, X } from 'lucide-react';
import { api, errorText, type Medication, type Profile, type RideZones, type ZoneSource } from '../api';
import i18n from '../i18n';

/** Medication classes pulse_core::doctor understands (drives findings and lab monitoring); '' = other. */
const MED_CLASSES = ['anticoagulant_doac', 'beta_blocker', 'antiarrhythmic_amiodarone', ''] as const;

/** How a Sport's zones were set. */
const ZONE_TESTS = ['talk_test', 'exercise_test', 'doctor_set', 'other'] as const;
type ZoneTest = (typeof ZONE_TESTS)[number];
const isZoneTest = (s: string): s is ZoneTest => (ZONE_TESTS as readonly string[]).includes(s);

/** "Talk test 2026-10-01 · on bisoprolol 2.5 mg" for the doctor report. */
export function zoneSourceText(src: Partial<ZoneSource>): string {
  const test = src.test && isZoneTest(src.test) ? i18n.t(`settings.profile.zoneTest.${src.test}`) : (src.test ?? '');
  const med = src.medication?.trim();
  return [test, src.date, med && i18n.t('settings.profile.sourceMedShort', { med })].filter(Boolean).join(' · ');
}

interface ZoneFields {
  easyLow: string;
  easyHigh: string;
  alert: string;
  stop: string;
  /** Running only. */
  talk?: string;
}

interface SourceFields {
  test: string;
  date: string;
  med: string;
}

/** Ride zones: not set yet, the running values the doctor confirmed, or their own values. */
type RideMode = 'none' | 'same' | 'own';
const RIDE_MODES: readonly RideMode[] = ['none', 'same', 'own'];

function zoneFields(p: Profile): ZoneFields {
  return {
    easyLow: String(p.hr_zones.easy[0]),
    easyHigh: String(p.hr_zones.easy[1]),
    talk: String(p.hr_zones.talk_test_break),
    stop: String(p.hr_zones.stop_alert),
    alert: String(p.alert_high),
  };
}

function sourceFields(s: ZoneSource | null | undefined): SourceFields {
  return { test: s?.test ?? '', date: s?.date ?? '', med: s?.medication ?? '' };
}

function rideFields(r: RideZones | null | undefined, run: ZoneFields): ZoneFields {
  if (!r?.easy || r.same_as_run) return { easyLow: run.easyLow, easyHigh: run.easyHigh, alert: run.alert, stop: run.stop };
  return { easyLow: String(r.easy[0]), easyHigh: String(r.easy[1]), alert: String(r.alert_high ?? ''), stop: String(r.stop_alert ?? '') };
}

/** Per-field error text; empty when the zones are consistent. */
function zoneErrors(z: ZoneFields): Partial<Record<keyof ZoneFields, string>> {
  const keys = (Object.keys(z) as (keyof ZoneFields)[]).filter((k) => z[k] !== undefined);
  const n = Object.fromEntries(keys.map((k) => [k, Number(z[k])])) as Record<keyof ZoneFields, number>;
  const out: Partial<Record<keyof ZoneFields, string>> = {};
  for (const k of keys) {
    if (!Number.isInteger(n[k]) || n[k] < 60 || n[k] > 220) out[k] = i18n.t('settings.profile.err.range');
  }
  if (!out.easyHigh && !out.easyLow && n.easyHigh <= n.easyLow) out.easyHigh = i18n.t('settings.profile.err.easyHigh');
  if (!out.alert && !out.easyHigh && n.alert < n.easyHigh) out.alert = i18n.t('settings.profile.err.alert');
  if (!out.stop && !out.alert && n.stop < n.alert) out.stop = i18n.t('settings.profile.err.stop');
  return out;
}

function NumberField({ label, help, value, error, disabled, onChange }: {
  label: string; help?: string; value: string; error?: string; disabled?: boolean; onChange: (v: string) => void;
}) {
  const id = useId();
  return (
    <div className="field">
      <label className="field-label" htmlFor={id}>{label}</label>
      <input
        id={id}
        className="form-input num"
        inputMode="numeric"
        value={value}
        disabled={disabled}
        aria-invalid={!!error}
        aria-describedby={`${id}-h`}
        onChange={(e) => onChange(e.target.value.replace(/[^\d]/g, '').slice(0, 3))}
      />
      <span id={`${id}-h`} className={error ? 'field-help status-bad' : 'field-help'}>{error ?? help ?? 'bpm'}</span>
    </div>
  );
}

/** Test, date and medication behind a Sport's zones; `errors` only where they are required. */
function SourceFieldset({ value, onChange, errors }: {
  value: SourceFields; onChange: (v: SourceFields) => void; errors?: Partial<Record<'test' | 'date', string>>;
}) {
  const { t } = useTranslation();
  const id = useId();
  return (
    <div className="field-row">
      <div className="field">
        <label className="field-label" htmlFor={`${id}-test`}>{t('settings.profile.sourceTest')}</label>
        <select
          id={`${id}-test`}
          className="form-input"
          value={value.test}
          aria-invalid={!!errors?.test}
          onChange={(e) => onChange({ ...value, test: e.target.value })}
        >
          <option value="">—</option>
          {ZONE_TESTS.map((k) => <option key={k} value={k}>{t(`settings.profile.zoneTest.${k}`)}</option>)}
        </select>
        {errors?.test && <span className="field-help status-bad">{errors.test}</span>}
      </div>
      <div className="field">
        <label className="field-label" htmlFor={`${id}-date`}>{t('settings.profile.sourceDate')}</label>
        <input
          id={`${id}-date`}
          className="form-input"
          type="date"
          value={value.date}
          aria-invalid={!!errors?.date}
          onChange={(e) => onChange({ ...value, date: e.target.value })}
        />
        {errors?.date && <span className="field-help status-bad">{errors.date}</span>}
      </div>
      <div className="field">
        <label className="field-label" htmlFor={`${id}-med`}>{t('settings.profile.sourceMed')}</label>
        <input
          id={`${id}-med`}
          className="form-input"
          placeholder={t('settings.profile.sourceMedPlaceholder')}
          value={value.med}
          onChange={(e) => onChange({ ...value, med: e.target.value })}
        />
      </div>
    </div>
  );
}

function toSource(s: SourceFields): ZoneSource | null {
  return s.test || s.date || s.med.trim() ? { test: s.test, date: s.date, medication: s.med.trim() } : null;
}

export function ProfileForm({ initial, submitLabel, onSaved }: {
  /** Saved profile, or the backend's pre-filled default. */
  initial: Profile; submitLabel: string; onSaved?: () => void;
}) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const ids = useId();
  const [name, setName] = useState(initial.display_name ?? '');
  const [birth, setBirth] = useState(initial.birth_date ?? '');
  const [conditions, setConditions] = useState<string[]>(initial.conditions ?? []);
  const [conditionDraft, setConditionDraft] = useState('');
  const [meds, setMeds] = useState<Medication[]>(initial.medications ?? []);
  const [zones, setZones] = useState<ZoneFields>(() => zoneFields(initial));
  const [runSource, setRunSource] = useState<SourceFields>(() => sourceFields(initial.hr_zones.source));
  const [rideMode, setRideMode] = useState<RideMode>(() => (!initial.ride_zones ? 'none' : initial.ride_zones.same_as_run ? 'same' : 'own'));
  const [ride, setRide] = useState<ZoneFields>(() => rideFields(initial.ride_zones, zoneFields(initial)));
  const [rideSource, setRideSource] = useState<SourceFields>(() => sourceFields(initial.ride_zones?.source));
  const [submitted, setSubmitted] = useState(false);

  const errors = zoneErrors(zones);
  const rideErrors = rideMode === 'own' ? zoneErrors(ride) : {};
  const rideSourceErrors = rideMode === 'own' && submitted
    ? {
        test: rideSource.test ? undefined : t('settings.profile.err.test'),
        date: rideSource.date ? undefined : t('settings.profile.err.date'),
      }
    : undefined;
  const nameError = submitted && !name.trim() ? t('settings.profile.err.name') : undefined;

  const save = useMutation({
    mutationFn: (p: Profile) => api.profileSet(p),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['profile'] });
      qc.invalidateQueries({ queryKey: ['onboarding'] });
      qc.invalidateQueries({ queryKey: ['sport'] });
      qc.invalidateQueries({ queryKey: ['plan'] });
      onSaved?.();
    },
  });

  const addCondition = () => {
    const c = conditionDraft.trim();
    if (c && !conditions.includes(c)) setConditions([...conditions, c]);
    setConditionDraft('');
  };

  const setZone = (k: keyof ZoneFields) => (v: string) => setZones({ ...zones, [k]: v });
  const setRideZone = (k: keyof ZoneFields) => (v: string) => setRide({ ...ride, [k]: v });

  const rideZones = (): RideZones | null => {
    if (rideMode === 'none') return null;
    if (rideMode === 'same') {
      // The backend copies the running values too; sending them keeps the saved copy visible.
      return { same_as_run: true, easy: [Number(zones.easyLow), Number(zones.easyHigh)], alert_high: Number(zones.alert), stop_alert: Number(zones.stop) };
    }
    return {
      same_as_run: false,
      easy: [Number(ride.easyLow), Number(ride.easyHigh)],
      alert_high: Number(ride.alert),
      stop_alert: Number(ride.stop),
      source: toSource(rideSource),
    };
  };

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    setSubmitted(true);
    const rideIncomplete = rideMode === 'own' && (!rideSource.test || !rideSource.date || Object.keys(rideErrors).length > 0);
    if (!name.trim() || Object.keys(errors).length > 0 || rideIncomplete) return;
    const pending = conditionDraft.trim();
    save.mutate({
      // Keep fields this form does not edit (e.g. allow_intensity).
      ...initial,
      display_name: name.trim(),
      birth_date: birth,
      conditions: pending && !conditions.includes(pending) ? [...conditions, pending] : conditions,
      medications: meds.filter((m) => m.name.trim()).map((m) => ({ name: m.name.trim(), class: m.class })),
      hr_zones: {
        easy: [Number(zones.easyLow), Number(zones.easyHigh)],
        talk_test_break: Number(zones.talk),
        very_hard: initial.hr_zones.very_hard ?? Number(zones.stop),
        stop_alert: Number(zones.stop),
        source: toSource(runSource),
      },
      alert_high: Number(zones.alert),
      ride_zones: rideZones(),
    });
  };

  return (
    <form onSubmit={submit} noValidate style={{ display: 'flex', flexDirection: 'column', gap: 20 }}>
      <div className="field-row">
        <div className="field">
          <label className="field-label" htmlFor={`${ids}-name`}>{t('settings.profile.name')}</label>
          <input
            id={`${ids}-name`}
            className="form-input"
            value={name}
            autoComplete="name"
            aria-invalid={!!nameError}
            onChange={(e) => setName(e.target.value)}
          />
          {nameError && <span className="field-help status-bad">{nameError}</span>}
        </div>
        <div className="field">
          <label className="field-label" htmlFor={`${ids}-birth`}>{t('settings.profile.birth')}</label>
          <input id={`${ids}-birth`} className="form-input" type="date" value={birth} onChange={(e) => setBirth(e.target.value)} />
        </div>
      </div>

      <fieldset className="field" style={{ border: 0, padding: 0, margin: 0 }}>
        <legend className="field-label" style={{ marginBottom: 6 }}>{t('settings.profile.conditions')}</legend>
        <div className="chip-row">
          {conditions.map((c) => (
            <span key={c} className="chip">
              {c}
              <button type="button" className="chip-remove" aria-label={t('settings.profile.removeItem', { name: c })} onClick={() => setConditions(conditions.filter((x) => x !== c))}>
                <X size={14} aria-hidden />
              </button>
            </span>
          ))}
        </div>
        <div style={{ display: 'flex', gap: 8 }}>
          <input
            className="form-input"
            aria-label={t('settings.profile.addCondition')}
            placeholder={t('settings.profile.conditionPlaceholder')}
            value={conditionDraft}
            onChange={(e) => setConditionDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                addCondition();
              }
            }}
          />
          <button type="button" className="btn" onClick={addCondition} disabled={!conditionDraft.trim()}>
            <Plus size={16} aria-hidden />{t('settings.profile.add')}
          </button>
        </div>
      </fieldset>

      <fieldset className="field" style={{ border: 0, padding: 0, margin: 0 }}>
        <legend className="field-label" style={{ marginBottom: 6 }}>{t('settings.profile.meds')}</legend>
        {meds.map((m, i) => (
          <div className="med-row" key={i}>
            <input
              className="form-input"
              aria-label={t('settings.profile.medName', { n: i + 1 })}
              placeholder={t('settings.profile.medPlaceholder')}
              value={m.name}
              onChange={(e) => setMeds(meds.map((x, j) => (j === i ? { ...x, name: e.target.value } : x)))}
            />
            <select
              className="form-input"
              style={{ width: '100%' }}
              aria-label={t('settings.profile.medClass', { n: i + 1 })}
              value={m.class}
              onChange={(e) => setMeds(meds.map((x, j) => (j === i ? { ...x, class: e.target.value } : x)))}
            >
              {MED_CLASSES.map((c) => <option key={c} value={c}>{t(`settings.profile.medClasses.${c || 'other'}`)}</option>)}
            </select>
            <button type="button" className="btn-ghost btn-icon" aria-label={t('settings.profile.removeMed', { name: m.name || i + 1 })} onClick={() => setMeds(meds.filter((_, j) => j !== i))}>
              <X size={16} aria-hidden />
            </button>
          </div>
        ))}
        <div>
          <button type="button" className="btn" onClick={() => setMeds([...meds, { name: '', class: '' }])}>
            <Plus size={16} aria-hidden />{t('settings.profile.addMed')}
          </button>
        </div>
      </fieldset>

      <fieldset className="field" style={{ border: 0, padding: 0, margin: 0 }}>
        <legend className="field-label">{t('settings.profile.zones')}</legend>
        <p className="field-help" style={{ marginBottom: 8 }}>{t('settings.profile.zonesHelp')}</p>
        <div className="field-row">
          <NumberField label={t('settings.profile.easyLow')} value={zones.easyLow} error={errors.easyLow} onChange={setZone('easyLow')} />
          <NumberField label={t('settings.profile.easyHigh')} help={t('settings.profile.easyHighHelp')} value={zones.easyHigh} error={errors.easyHigh} onChange={setZone('easyHigh')} />
          <NumberField label={t('settings.profile.talk')} help={t('settings.profile.talkHelp')} value={zones.talk ?? ''} error={errors.talk} onChange={setZone('talk')} />
          <NumberField label={t('settings.profile.alert')} help={t('settings.profile.alertHelp')} value={zones.alert} error={errors.alert} onChange={setZone('alert')} />
          <NumberField label={t('settings.profile.stop')} help={t('settings.profile.stopHelp')} value={zones.stop} error={errors.stop} onChange={setZone('stop')} />
        </div>
        <p className="field-help" style={{ margin: '8px 0' }}>{t('settings.profile.source')}</p>
        <SourceFieldset value={runSource} onChange={setRunSource} />
      </fieldset>

      <fieldset className="field" style={{ border: 0, padding: 0, margin: 0 }}>
        <legend className="field-label">{t('settings.profile.ride.title')}</legend>
        <p className="field-help" style={{ marginBottom: 8 }}>{t('settings.profile.ride.help')}</p>
        <div className="segmented" role="radiogroup" aria-label={t('settings.profile.ride.title')} style={{ marginBottom: 8, flexWrap: 'wrap' }}>
          {RIDE_MODES.map((m) => (
            <button key={m} type="button" role="radio" aria-checked={rideMode === m} className="preset-btn" onClick={() => setRideMode(m)}>
              {t(`settings.profile.ride.mode.${m}`)}
            </button>
          ))}
        </div>
        {rideMode === 'none' && <p className="field-help">{t('settings.profile.ride.noneHelp')}</p>}
        {rideMode === 'same' && (
          <>
            <p className="field-help" style={{ marginBottom: 8 }}>{t('settings.profile.ride.sameHelp')}</p>
            <div className="field-row">
              <NumberField label={t('settings.profile.easyLow')} value={zones.easyLow} disabled onChange={() => {}} />
              <NumberField label={t('settings.profile.easyHigh')} value={zones.easyHigh} disabled onChange={() => {}} />
              <NumberField label={t('settings.profile.alert')} value={zones.alert} disabled onChange={() => {}} />
              <NumberField label={t('settings.profile.stop')} value={zones.stop} disabled onChange={() => {}} />
            </div>
          </>
        )}
        {rideMode === 'own' && (
          <>
            <div className="field-row">
              <NumberField label={t('settings.profile.easyLow')} value={ride.easyLow} error={rideErrors.easyLow} onChange={setRideZone('easyLow')} />
              <NumberField label={t('settings.profile.easyHigh')} help={t('settings.profile.easyHighHelp')} value={ride.easyHigh} error={rideErrors.easyHigh} onChange={setRideZone('easyHigh')} />
              <NumberField label={t('settings.profile.alert')} help={t('settings.profile.alertHelp')} value={ride.alert} error={rideErrors.alert} onChange={setRideZone('alert')} />
              <NumberField label={t('settings.profile.stop')} help={t('settings.profile.ride.stopHelp')} value={ride.stop} error={rideErrors.stop} onChange={setRideZone('stop')} />
            </div>
            <p className="field-help" style={{ margin: '8px 0' }}>{t('settings.profile.ride.sourceHelp')}</p>
            <SourceFieldset value={rideSource} onChange={setRideSource} errors={rideSourceErrors} />
          </>
        )}
      </fieldset>

      {save.isError && <p className="notice notice-bad" role="alert">{errorText(save.error)}</p>}
      {save.isSuccess && !onSaved && <p className="notice notice-good" role="status">{t('settings.profile.saved')}</p>}

      <div>
        <button type="submit" className="btn-primary" disabled={save.isPending} aria-busy={save.isPending}>
          {save.isPending ? t('common.saving') : submitLabel}
        </button>
      </div>
    </form>
  );
}
