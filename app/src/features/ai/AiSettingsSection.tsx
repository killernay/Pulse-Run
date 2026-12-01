import React, { useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Bot, ExternalLink, KeyRound, PlugZap, Trash2 } from 'lucide-react';
import { api, errorText, openExternal, type AiSettings } from '../../api';
import { CardHeader } from '../../components/exercise/shared';
import { useTranslation } from 'react-i18next';
import { aiErrors, fmtCost, fmtPerMtok } from './format';
import { fmtNum } from '../../i18n/format';
import './ai.css';

const KEYS_URL = 'https://openrouter.ai/keys';
const PRIVACY_URL = 'https://openrouter.ai/settings/privacy';

function LinkButton({ href, children }: { href: string; children: React.ReactNode }) {
  return (
    <button type="button" className="btn-ghost ai-link" onClick={() => openExternal(href)}>
      <ExternalLink size={14} aria-hidden />{children}
    </button>
  );
}

function KeyRow({ settings }: { settings: AiSettings }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const [key, setKey] = useState('');
  const [confirming, setConfirming] = useState(false);
  const save = useMutation({
    mutationFn: () => api.aiSetKey(key),
    onSuccess: () => {
      setKey('');
      qc.invalidateQueries({ queryKey: ['aiSettings'] });
    },
  });
  const clear = useMutation({
    mutationFn: api.aiClearKey,
    onSuccess: () => {
      setConfirming(false);
      save.reset();
      qc.invalidateQueries({ queryKey: ['aiSettings'] });
      qc.removeQueries({ queryKey: ['aiWeeklyReview'] });
    },
  });
  return (
    <div className="settings-row ai-col">
      <div className="ai-row-head">
        <label className="field-label" htmlFor="ai-key"><KeyRound size={16} aria-hidden /> {t('ai.settings.keyLabel')}</label>
        <span className={settings.configured ? 'status-good' : 'muted'}>{settings.configured ? t('ai.settings.keySaved') : t('ai.settings.keyMissing')}</span>
      </div>
      <form
        className="ai-key-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (key.trim()) save.mutate();
        }}
      >
        <input
          id="ai-key"
          className="form-input"
          type="password"
          autoComplete="off"
          spellCheck={false}
          placeholder={t('ai.settings.keyPlaceholder')}
          value={key}
          onChange={(e) => setKey(e.target.value)}
          aria-describedby="ai-key-help"
          aria-invalid={save.isError || undefined}
        />
        <button type="submit" className="btn-primary" disabled={!key.trim() || save.isPending} aria-busy={save.isPending}>
          {save.isPending ? t('ai.settings.savingKey') : t('ai.settings.saveKey')}
        </button>
        {settings.configured && !confirming && (
          <button type="button" className="btn-ghost btn-danger" onClick={() => setConfirming(true)}>
            <Trash2 size={16} aria-hidden />{t('ai.settings.clearKey')}
          </button>
        )}
      </form>
      <div id="ai-key-help" className="field-help">{t('ai.settings.keyHelp')}</div>
      <div className="ai-links">
        <LinkButton href={KEYS_URL}>{t('ai.settings.getKey')}</LinkButton>
        <LinkButton href={PRIVACY_URL}>{t('ai.settings.privacyLink')}</LinkButton>
      </div>
      <div aria-live="polite">
        {save.isSuccess && <span className="status-good">{save.data.limit_remaining == null ? t('ai.settings.keyCheckedUnlimited') : t('ai.settings.keyChecked', { remaining: fmtNum(save.data.limit_remaining, 2) })}</span>}
        {save.isError && <span className="status-bad" role="alert">{errorText(save.error, aiErrors())}</span>}
      </div>
      {confirming && (
        <div className="notice notice-bad" role="alertdialog" aria-label={t('ai.settings.clearKey')}>
          <p style={{ marginBottom: 8 }}>{t('ai.settings.confirmClear')}</p>
          <div className="ai-actions">
            <button type="button" className="btn btn-danger" onClick={() => clear.mutate()} disabled={clear.isPending} autoFocus>
              {t('ai.settings.confirmClearYes')}
            </button>
            <button type="button" className="btn-ghost" onClick={() => setConfirming(false)}>{t('ai.settings.cancel')}</button>
          </div>
          {clear.isError && <p className="status-bad" role="alert">{errorText(clear.error, aiErrors())}</p>}
        </div>
      )}
    </div>
  );
}

function Toggle({ id, label, help, checked, disabled, onChange }: {
  id: string; label: string; help?: React.ReactNode; checked: boolean; disabled?: boolean; onChange: (v: boolean) => void;
}) {
  return (
    <div className="settings-row">
      <div style={{ minWidth: 0, flex: 1 }}>
        <label className="ai-toggle" htmlFor={id}>
          <input id={id} type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} aria-describedby={help ? `${id}-help` : undefined} />
          <span className="field-label">{label}</span>
        </label>
        {help && <div id={`${id}-help`} className="field-help ai-toggle-help">{help}</div>}
      </div>
    </div>
  );
}

function ModelRow({ settings, onModel }: { settings: AiSettings; onModel: (m: string) => void }) {
  const { t } = useTranslation();
  const models = useQuery({
    queryKey: ['aiModels'],
    queryFn: () => api.aiModels(),
    enabled: settings.configured,
    staleTime: 60 * 60 * 1000,
  });
  const list = models.data?.models ?? [];
  const current = list.find((m) => m.id === settings.model);
  return (
    <div className="settings-row ai-col">
      <label className="field-label" htmlFor="ai-model">{t('ai.settings.modelLabel')}</label>
      <select
        id="ai-model"
        className="form-input"
        value={settings.model}
        disabled={!settings.configured || models.isLoading}
        onChange={(e) => onModel(e.target.value)}
      >
        {!current && <option value={settings.model}>{settings.model}</option>}
        {list.map((m) => (
          <option key={m.id} value={m.id}>
            {m.name}{m.id === models.data?.default_model ? ` · ${t('ai.settings.defaultTag')}` : ''}
          </option>
        ))}
      </select>
      {current && <div className="field-help">{t('ai.settings.modelHelp', { prompt: fmtPerMtok(current.prompt_usd_per_mtok), completion: fmtPerMtok(current.completion_usd_per_mtok) })}</div>}
      {models.data?.stale && <div className="field-help status-warn">{t('ai.settings.modelsStale')}</div>}
      {models.isError && <div className="field-help status-bad">{t('ai.settings.modelsError')}: {errorText(models.error, aiErrors())}</div>}
    </div>
  );
}

export function AiSettingsSection() {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const { data, isError, error } = useQuery({ queryKey: ['aiSettings'], queryFn: api.aiSettingsGet });
  const update = useMutation({
    mutationFn: (patch: Partial<Omit<AiSettings, 'configured'>>) => {
      const cur = data!;
      return api.aiSettingsSet({ model: cur.model, share_conditions: cur.share_conditions, consent: cur.consent, ...patch });
    },
    onSuccess: (next) => {
      qc.setQueryData(['aiSettings'], next);
      qc.invalidateQueries({ queryKey: ['aiWeeklyReview'] });
    },
  });
  const test = useMutation({ mutationFn: api.aiTest });

  return (
    <section className="chart-card" aria-label={t('ai.settings.title')}>
      <CardHeader icon={<Bot size={18} color="var(--text-muted)" />} title={t('ai.settings.title')} subtitle={t('ai.settings.subtitle')} />
      {isError && <p className="notice notice-bad" role="alert">{errorText(error, aiErrors())}</p>}
      {data && (
        <>
          <KeyRow settings={data} />
          <div className="notice ai-consent">
            <p id="ai-consent-title" className="field-label">{t('ai.settings.consentTitle')}</p>
            <ul>
              {(['consentSent1', 'consentSent2', 'consentSent3', 'consentSent4'] as const).map((k) => <li key={k}>{t(`ai.settings.${k}`)}</li>)}
            </ul>
            <p>{t('ai.settings.consentNotSent')}</p>
            <p>{t('ai.settings.consentZdr')}</p>
            <p className="muted">{t('ai.settings.consentCost')}</p>
          </div>
          <Toggle
            id="ai-consent"
            label={t('ai.settings.consentLabel')}
            checked={data.consent}
            disabled={update.isPending}
            onChange={(consent) => update.mutate({ consent })}
          />
          <Toggle
            id="ai-share"
            label={t('ai.settings.shareLabel')}
            help={t('ai.settings.shareHelp')}
            checked={data.share_conditions}
            disabled={!data.consent || update.isPending}
            onChange={(share_conditions) => update.mutate({ share_conditions })}
          />
          <ModelRow settings={data} onModel={(model) => update.mutate({ model })} />
          <div className="settings-row">
            <div aria-live="polite" style={{ minWidth: 0, flex: 1 }}>
              {update.isSuccess && <span className="muted">{t('ai.settings.saved')}</span>}
              {update.isError && <span className="status-bad" role="alert">{errorText(update.error, aiErrors())}</span>}
              {test.isSuccess && <span className="status-good">{t('ai.settings.testOk', { model: test.data.model, cost: fmtCost(test.data.cost_usd) })}</span>}
              {test.isError && <span className="status-bad" role="alert">{errorText(test.error, aiErrors())}</span>}
            </div>
            <button type="button" className="btn" disabled={!data.configured || test.isPending} aria-busy={test.isPending} onClick={() => test.mutate()}>
              <PlugZap size={16} aria-hidden />{test.isPending ? t('ai.settings.testing') : t('ai.settings.test')}
            </button>
          </div>
        </>
      )}
    </section>
  );
}
