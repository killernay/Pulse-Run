import React, { useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Bot, ExternalLink, KeyRound, Link2, PlugZap, Trash2 } from 'lucide-react';
import { api, errorText, openExternal, type AiProvider, type AiSettings, type AiSettingsInput } from '../../api';
import { CardHeader } from '../../components/exercise/shared';
import { useTranslation } from 'react-i18next';
import { aiErrors, fmtCost, fmtMeta, fmtPerMtok } from './format';
import { fmtNum } from '../../i18n/format';
import './ai.css';

/** Id of this section on the Settings page (scroll target of the AI setup call-to-action). */
export const AI_SETTINGS_SECTION = 'ai-coach';

const KEYS_URL = 'https://openrouter.ai/keys';
const PRIVACY_URL = 'https://openrouter.ai/settings/privacy';

type SettingsPatch = Partial<AiSettingsInput>;

function LinkButton({ href, children }: { href: string; children: React.ReactNode }) {
  return (
    <button type="button" className="btn-ghost ai-link" onClick={() => openExternal(href)}>
      <ExternalLink size={14} aria-hidden />{children}
    </button>
  );
}

/** Inline "remove key?" confirmation shared by both providers' key rows. */
function ConfirmClear({ text, pending, error, onYes, onNo }: {
  text: string; pending: boolean; error: unknown; onYes: () => void; onNo: () => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="notice notice-bad" role="alertdialog" aria-label={t('ai.settings.clearKey')}>
      <p style={{ marginBottom: 8 }}>{text}</p>
      <div className="ai-actions">
        <button type="button" className="btn btn-danger" onClick={onYes} disabled={pending} autoFocus>
          {t('ai.settings.confirmClearYes')}
        </button>
        <button type="button" className="btn-ghost" onClick={onNo}>{t('ai.settings.cancel')}</button>
      </div>
      {!!error && <p className="status-bad" role="alert">{errorText(error, aiErrors())}</p>}
    </div>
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
    },
  });
  return (
    <div className="settings-row ai-col">
      <div className="ai-row-head">
        <label className="field-label" htmlFor="ai-key"><KeyRound size={16} aria-hidden /> {t('ai.settings.keyLabel')}</label>
        <span className={settings.openrouter_key ? 'status-good' : 'muted'}>{settings.openrouter_key ? t('ai.settings.keySaved') : t('ai.settings.keyMissing')}</span>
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
        {settings.openrouter_key && !confirming && (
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
        <ConfirmClear text={t('ai.settings.confirmClear')} pending={clear.isPending} error={clear.error} onYes={() => clear.mutate()} onNo={() => setConfirming(false)} />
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
    enabled: settings.openrouter_key,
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
        disabled={!settings.openrouter_key || models.isLoading}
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

function ProviderPicker({ value, disabled, onChange }: { value: AiProvider; disabled: boolean; onChange: (p: AiProvider) => void }) {
  const { t } = useTranslation();
  return (
    <div className="settings-row ai-col">
      <span id="ai-provider-label" className="field-label">{t('ai.settings.providerLabel')}</span>
      <div className="segmented ai-modes" role="radiogroup" aria-labelledby="ai-provider-label">
        {(['openrouter', 'custom'] as const).map((p) => (
          <button key={p} type="button" role="radio" aria-checked={value === p} className="preset-btn" disabled={disabled} onClick={() => value !== p && onChange(p)}>
            {p === 'openrouter' ? t('ai.settings.providerOpenRouter') : t('ai.settings.providerCustom')}
          </button>
        ))}
      </div>
    </div>
  );
}

/** One text field with its own save button (custom URL and model). */
function SaveField({ id, label, icon, initial, placeholder, help, saveLabel, pending, list, onSave }: {
  id: string; label: string; icon?: React.ReactNode; initial: string; placeholder: string; help: React.ReactNode;
  saveLabel: string; pending: boolean; list?: string[]; onSave: (v: string) => void;
}) {
  const [value, setValue] = useState(initial);
  const changed = value.trim() !== initial;
  return (
    <div className="settings-row ai-col">
      <label className="field-label" htmlFor={id}>{icon} {label}</label>
      <form
        className="ai-key-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (changed) onSave(value.trim());
        }}
      >
        <input
          id={id}
          className="form-input"
          type="text"
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
          placeholder={placeholder}
          value={value}
          list={list?.length ? `${id}-list` : undefined}
          onChange={(e) => setValue(e.target.value)}
          aria-describedby={`${id}-help`}
        />
        {!!list?.length && (
          <datalist id={`${id}-list`}>
            {list.map((m) => <option key={m} value={m} />)}
          </datalist>
        )}
        <button type="submit" className="btn" disabled={!changed || pending} aria-busy={pending}>{saveLabel}</button>
      </form>
      <div id={`${id}-help`} className="field-help">{help}</div>
    </div>
  );
}

function CustomKeyRow({ settings }: { settings: AiSettings }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const [key, setKey] = useState('');
  const [confirming, setConfirming] = useState(false);
  const save = useMutation({
    mutationFn: () => api.aiSetCustomKey(key),
    onSuccess: (next) => {
      setKey('');
      qc.setQueryData(['aiSettings'], next);
      qc.invalidateQueries({ queryKey: ['aiCustomModels'] });
    },
  });
  const clear = useMutation({
    mutationFn: api.aiClearCustomKey,
    onSuccess: (next) => {
      setConfirming(false);
      save.reset();
      qc.setQueryData(['aiSettings'], next);
    },
  });
  return (
    <div className="settings-row ai-col">
      <div className="ai-row-head">
        <label className="field-label" htmlFor="ai-custom-key"><KeyRound size={16} aria-hidden /> {t('ai.settings.customKeyLabel')}</label>
        <span className={settings.custom_key ? 'status-good' : 'muted'}>{settings.custom_key ? t('ai.settings.keySaved') : t('ai.settings.keyMissing')}</span>
      </div>
      <form
        className="ai-key-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (key.trim()) save.mutate();
        }}
      >
        <input
          id="ai-custom-key"
          className="form-input"
          type="password"
          autoComplete="off"
          spellCheck={false}
          placeholder={t('ai.settings.customKeyPlaceholder')}
          value={key}
          onChange={(e) => setKey(e.target.value)}
          aria-describedby="ai-custom-key-help"
          aria-invalid={save.isError || undefined}
        />
        <button type="submit" className="btn-primary" disabled={!key.trim() || save.isPending} aria-busy={save.isPending}>
          {t('ai.settings.saveCustomKey')}
        </button>
        {settings.custom_key && !confirming && (
          <button type="button" className="btn-ghost btn-danger" onClick={() => setConfirming(true)}>
            <Trash2 size={16} aria-hidden />{t('ai.settings.clearKey')}
          </button>
        )}
      </form>
      <div id="ai-custom-key-help" className="field-help">{t('ai.settings.keyHelp')}</div>
      <div aria-live="polite">
        {save.isSuccess && <span className="status-good">{t('ai.settings.customKeySavedOk')}</span>}
        {save.isError && <span className="status-bad" role="alert">{errorText(save.error, aiErrors())}</span>}
      </div>
      {confirming && (
        <ConfirmClear text={t('ai.settings.confirmClearCustom')} pending={clear.isPending} error={clear.error} onYes={() => clear.mutate()} onNo={() => setConfirming(false)} />
      )}
    </div>
  );
}

function CustomRows({ settings, pending, onSave }: { settings: AiSettings; pending: boolean; onSave: (patch: SettingsPatch) => void }) {
  const { t } = useTranslation();
  const models = useQuery({
    queryKey: ['aiCustomModels', settings.custom_base_url],
    queryFn: api.aiCustomModels,
    enabled: settings.custom_key && !!settings.custom_base_url,
    staleTime: 60 * 60 * 1000,
    retry: false,
  });
  return (
    <>
      <SaveField
        key={`url:${settings.custom_base_url}`}
        id="ai-custom-url"
        label={t('ai.settings.baseUrlLabel')}
        icon={<Link2 size={16} aria-hidden />}
        initial={settings.custom_base_url}
        placeholder={t('ai.settings.baseUrlPlaceholder')}
        help={t('ai.settings.baseUrlHelp')}
        saveLabel={t('ai.settings.saveUrl')}
        pending={pending}
        onSave={(custom_base_url) => onSave({ custom_base_url })}
      />
      <CustomKeyRow settings={settings} />
      <SaveField
        key={`model:${settings.custom_model}`}
        id="ai-custom-model"
        label={t('ai.settings.customModelLabel')}
        initial={settings.custom_model}
        placeholder={t('ai.settings.customModelPlaceholder')}
        help={models.isError ? <span className="status-warn">{t('ai.settings.customModelsError')}</span> : t('ai.settings.customModelHelp')}
        saveLabel={t('ai.settings.saveModel')}
        pending={pending}
        list={models.data}
        onSave={(custom_model) => onSave({ custom_model })}
      />
    </>
  );
}

/** Where summary data goes for the chosen provider, or null while the custom URL is unset. */
function destinationHost(s: AiSettings): string | null {
  if (s.provider === 'openrouter') return 'openrouter.ai';
  try {
    return s.custom_base_url ? new URL(s.custom_base_url).host : null;
  } catch {
    return null;
  }
}

function ConsentNotice({ settings }: { settings: AiSettings }) {
  const { t } = useTranslation();
  const host = destinationHost(settings);
  const custom = settings.provider === 'custom';
  if (!host) return null;
  return (
    <div className="notice ai-consent">
      <p id="ai-consent-title" className="field-label">{custom ? t('ai.settings.consentTitleCustom', { host }) : t('ai.settings.consentTitle')}</p>
      <ul>
        {(['consentSent1', 'consentSent2', 'consentSent3', 'consentSent4', 'consentSent5'] as const).map((k) => <li key={k}>{t(`ai.settings.${k}`)}</li>)}
      </ul>
      <p>{t('ai.settings.consentNotSent')}</p>
      {custom ? (
        <>
          <p>{t('ai.settings.consentCustomHost', { host })}</p>
          <p className="muted">{t('ai.settings.consentCustomCost')}</p>
        </>
      ) : (
        <>
          <p>{t('ai.settings.consentZdr')}</p>
          <p className="muted">{t('ai.settings.consentCost')}</p>
        </>
      )}
    </div>
  );
}

/**
 * The consent box for the current destination, shown on the AI coach page when the key is
 * set and only consent is missing, so the user can start without going to Settings.
 */
export function AiConsentCard({ settings }: { settings: AiSettings }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const allow = useMutation({
    mutationFn: () =>
      api.aiSettingsSet({
        provider: settings.provider,
        model: settings.model,
        custom_base_url: settings.custom_base_url,
        custom_model: settings.custom_model,
        share_conditions: settings.share_conditions,
        consent: true,
      }),
    onSuccess: (next) => qc.setQueryData(['aiSettings'], next),
  });
  return (
    <section className="chart-card" aria-labelledby="ai-consent-title">
      <ConsentNotice settings={settings} />
      <div className="ai-actions">
        <button type="button" className="btn-primary" disabled={allow.isPending} aria-busy={allow.isPending} onClick={() => allow.mutate()}>
          {t('ai.settings.consentAllow')}
        </button>
      </div>
      {allow.isError && <p className="status-bad" role="alert">{errorText(allow.error, aiErrors())}</p>}
    </section>
  );
}

function ProposalsStatus({ supported }: { supported: boolean | null }) {
  const { t } = useTranslation();
  if (supported === true) return <div className="field-help status-good">{t('ai.settings.proposalsOn')}</div>;
  if (supported === false) return <div className="field-help status-warn">{t('ai.settings.proposalsOff')}</div>;
  return <div className="field-help">{t('ai.settings.proposalsUntested')}</div>;
}

export function AiSettingsSection() {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const { data, isError, error } = useQuery({ queryKey: ['aiSettings'], queryFn: api.aiSettingsGet });
  const test = useMutation({
    mutationFn: api.aiTest,
    // A custom endpoint's test stores whether plan changes work.
    onSettled: () => qc.invalidateQueries({ queryKey: ['aiSettings'] }),
  });
  const update = useMutation({
    mutationFn: (patch: SettingsPatch) => {
      const cur = data!;
      return api.aiSettingsSet({
        provider: cur.provider,
        model: cur.model,
        custom_base_url: cur.custom_base_url,
        custom_model: cur.custom_model,
        share_conditions: cur.share_conditions,
        consent: cur.consent,
        ...patch,
      });
    },
    onSuccess: (next, patch) => {
      qc.setQueryData(['aiSettings'], next);
      test.reset();
      // A new custom URL or model must be re-tested before plan changes are offered.
      const endpointChanged = patch.custom_base_url !== undefined || patch.custom_model !== undefined;
      if (next.provider === 'custom' && endpointChanged && next.configured && next.proposals_supported === null) test.mutate();
    },
  });

  const custom = data?.provider === 'custom';
  return (
    <section className="chart-card" id={AI_SETTINGS_SECTION} tabIndex={-1} style={{ outline: 'none' }} aria-label={t('ai.settings.title')}>
      <CardHeader icon={<Bot size={18} color="var(--text-muted)" />} title={t('ai.settings.title')} subtitle={t('ai.settings.subtitle')} />
      {isError && <p className="notice notice-bad" role="alert">{errorText(error, aiErrors())}</p>}
      {data && (
        <>
          <ProviderPicker value={data.provider} disabled={update.isPending} onChange={(provider) => update.mutate({ provider })} />
          {custom ? <CustomRows settings={data} pending={update.isPending} onSave={(patch) => update.mutate(patch)} /> : <KeyRow settings={data} />}
          <ConsentNotice settings={data} />
          <Toggle
            id="ai-consent"
            label={t('ai.settings.consentLabel')}
            help={destinationHost(data) ? undefined : t('ai.settings.consentNeedsUrl')}
            checked={data.consent}
            disabled={update.isPending || !destinationHost(data)}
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
          {!custom && <ModelRow settings={data} onModel={(model) => update.mutate({ model })} />}
          <div className="settings-row">
            <div aria-live="polite" style={{ minWidth: 0, flex: 1 }}>
              {update.isSuccess && <span className="muted">{t('ai.settings.saved')}</span>}
              {update.isError && <span className="status-bad" role="alert">{errorText(update.error, aiErrors())}</span>}
              {test.isSuccess && (
                <span className="status-good">
                  {test.data.key === null
                    ? t('ai.settings.testOkCustom', { model: fmtMeta(test.data.model, null, test.data.tokens ?? { prompt: null, completion: null }) })
                    : t('ai.settings.testOk', { model: test.data.model, cost: fmtCost(test.data.cost_usd) })}
                </span>
              )}
              {test.isError && <span className="status-bad" role="alert">{errorText(test.error, aiErrors())}</span>}
              {custom && data.configured && <ProposalsStatus supported={data.proposals_supported} />}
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
