import React, { useId, useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { Plus, X } from 'lucide-react';
import { api, errorText, type Medication, type Profile } from '../api';
import i18n from '../i18n';

/** Medication classes pulse_core::doctor understands (drives findings and lab monitoring); '' = other. */
const MED_CLASSES = ['anticoagulant_doac', 'beta_blocker', 'antiarrhythmic_amiodarone', ''] as const;

interface ZoneFields {
  easyLow: string;
  easyHigh: string;
  talk: string;
  stop: string;
  alert: string;
}

function zoneFields(p: Profile): ZoneFields {
  return {
    easyLow: String(p.hr_zones.easy[0]),
    easyHigh: String(p.hr_zones.easy[1]),
    talk: String(p.hr_zones.talk_test_break),
    stop: String(p.hr_zones.stop_alert),
    alert: String(p.alert_high),
  };
}

/** Per-field error text; empty when the zones are consistent. */
function zoneErrors(z: ZoneFields): Partial<Record<keyof ZoneFields, string>> {
  const n = Object.fromEntries(Object.entries(z).map(([k, v]) => [k, Number(v)])) as Record<keyof ZoneFields, number>;
  const out: Partial<Record<keyof ZoneFields, string>> = {};
  for (const k of Object.keys(n) as (keyof ZoneFields)[]) {
    if (!Number.isInteger(n[k]) || n[k] < 60 || n[k] > 220) out[k] = i18n.t('settings.profile.err.range');
  }
  if (!out.easyHigh && !out.easyLow && n.easyHigh <= n.easyLow) out.easyHigh = i18n.t('settings.profile.err.easyHigh');
  if (!out.alert && !out.easyHigh && n.alert < n.easyHigh) out.alert = i18n.t('settings.profile.err.alert');
  if (!out.stop && !out.alert && n.stop < n.alert) out.stop = i18n.t('settings.profile.err.stop');
  return out;
}

function NumberField({ label, help, value, error, onChange }: {
  label: string; help?: string; value: string; error?: string; onChange: (v: string) => void;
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
        aria-invalid={!!error}
        aria-describedby={`${id}-h`}
        onChange={(e) => onChange(e.target.value.replace(/[^\d]/g, '').slice(0, 3))}
      />
      <span id={`${id}-h`} className={error ? 'field-help status-bad' : 'field-help'}>{error ?? help ?? 'bpm'}</span>
    </div>
  );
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
  const [submitted, setSubmitted] = useState(false);

  const errors = zoneErrors(zones);
  const nameError = submitted && !name.trim() ? t('settings.profile.err.name') : undefined;

  const save = useMutation({
    mutationFn: (p: Profile) => api.profileSet(p),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['profile'] });
      qc.invalidateQueries({ queryKey: ['onboarding'] });
      onSaved?.();
    },
  });

  const addCondition = () => {
    const c = conditionDraft.trim();
    if (c && !conditions.includes(c)) setConditions([...conditions, c]);
    setConditionDraft('');
  };

  const setZone = (k: keyof ZoneFields) => (v: string) => setZones({ ...zones, [k]: v });

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    setSubmitted(true);
    if (!name.trim() || Object.keys(errors).length > 0) return;
    const pending = conditionDraft.trim();
    save.mutate({
      display_name: name.trim(),
      birth_date: birth,
      conditions: pending && !conditions.includes(pending) ? [...conditions, pending] : conditions,
      medications: meds.filter((m) => m.name.trim()).map((m) => ({ name: m.name.trim(), class: m.class })),
      hr_zones: {
        easy: [Number(zones.easyLow), Number(zones.easyHigh)],
        talk_test_break: Number(zones.talk),
        very_hard: initial.hr_zones.very_hard ?? Number(zones.stop),
        stop_alert: Number(zones.stop),
      },
      alert_high: Number(zones.alert),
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
          <NumberField label={t('settings.profile.talk')} help={t('settings.profile.talkHelp')} value={zones.talk} error={errors.talk} onChange={setZone('talk')} />
          <NumberField label={t('settings.profile.alert')} help={t('settings.profile.alertHelp')} value={zones.alert} error={errors.alert} onChange={setZone('alert')} />
          <NumberField label={t('settings.profile.stop')} help={t('settings.profile.stopHelp')} value={zones.stop} error={errors.stop} onChange={setZone('stop')} />
        </div>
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
