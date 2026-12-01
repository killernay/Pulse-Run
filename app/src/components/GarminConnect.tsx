import React, { useId, useRef, useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { Copy, ExternalLink, KeyRound, LogIn } from 'lucide-react';
import { api, errorText, openExternal } from '../api';

const API_KEY_URL = 'https://connect.garmin.com/app/settings/personalApiToken';

type Mode = 'key' | 'login';

const TABS: { mode: Mode; icon: React.ReactNode }[] = [
  { mode: 'key', icon: <KeyRound size={16} aria-hidden /> },
  { mode: 'login', icon: <LogIn size={16} aria-hidden /> },
];

function ApiKeyForm({ onDone }: { onDone: () => void }) {
  const { t } = useTranslation();
  const id = useId();
  const [key, setKey] = useState('');
  const [copied, setCopied] = useState(false);
  const save = useMutation({ mutationFn: () => api.garminSetApiKey(key.trim()), onSuccess: onDone });

  const copyUrl = async () => {
    try {
      await navigator.clipboard.writeText(API_KEY_URL);
      setCopied(true);
    } catch {
      setCopied(false);
    }
  };

  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        if (key.trim()) save.mutate();
      }}
      style={{ display: 'flex', flexDirection: 'column', gap: 12 }}
    >
      <p className="muted">{t('settings.garmin.keyHelp')}</p>
      <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', alignItems: 'center' }}>
        <a
          className="btn"
          href={API_KEY_URL}
          target="_blank"
          rel="noreferrer"
          onClick={(e) => {
            // The webview cannot open new windows itself; hand the URL to the system browser.
            e.preventDefault();
            void openExternal(API_KEY_URL);
          }}
        >
          <ExternalLink size={16} aria-hidden />{t('settings.garmin.openTokenPage')}
        </a>
        <button type="button" className="btn-ghost" onClick={copyUrl}>
          <Copy size={16} aria-hidden />{copied ? t('settings.garmin.linkCopied') : t('settings.garmin.copyLink')}
        </button>
      </div>
      <div className="field">
        <label className="field-label" htmlFor={id}>API key</label>
        <input
          id={id}
          className="form-input"
          type="password"
          autoComplete="off"
          spellCheck={false}
          value={key}
          onChange={(e) => setKey(e.target.value)}
        />
      </div>
      {save.isError && <p className="notice notice-bad" role="alert">{errorText(save.error)}</p>}
      <div>
        <button type="submit" className="btn-primary" disabled={!key.trim() || save.isPending} aria-busy={save.isPending}>
          {save.isPending ? t('settings.garmin.checkingKey') : t('settings.garmin.saveKey')}
        </button>
      </div>
    </form>
  );
}

function LoginForm({ onDone }: { onDone: () => void }) {
  const { t } = useTranslation();
  const ids = useId();
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [code, setCode] = useState('');
  /** Where Garmin sent the code; null until MFA is requested. */
  const [mfaMethod, setMfaMethod] = useState<string | null>(null);
  const codeRef = useRef<HTMLInputElement>(null);

  const login = useMutation({
    mutationFn: () => api.garminLogin(email.trim(), password),
    onSuccess: (r) => {
      if (r.status === 'mfa_required') {
        setMfaMethod(r.method);
        requestAnimationFrame(() => codeRef.current?.focus());
      } else onDone();
    },
  });
  const mfa = useMutation({ mutationFn: () => api.garminCompleteMfa(code), onSuccess: onDone });

  if (mfaMethod != null) {
    return (
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (code.length === 6) mfa.mutate();
        }}
        style={{ display: 'flex', flexDirection: 'column', gap: 12 }}
      >
        <p className="muted">
          {/email/i.test(mfaMethod) ? t('settings.garmin.mfaEmail') : t('settings.garmin.mfaApp')}
        </p>
        <div className="field">
          <label className="field-label" htmlFor={`${ids}-code`}>{t('settings.garmin.mfaLabel')}</label>
          <input
            ref={codeRef}
            id={`${ids}-code`}
            className="form-input code-input"
            inputMode="numeric"
            autoComplete="one-time-code"
            maxLength={6}
            value={code}
            onChange={(e) => setCode(e.target.value.replace(/\D/g, '').slice(0, 6))}
          />
        </div>
        {mfa.isError && (
          <p className="notice notice-bad" role="alert">
            {errorText(mfa.error, { bad_credentials: t('settings.garmin.mfaWrong') })}
          </p>
        )}
        <div style={{ display: 'flex', gap: 8 }}>
          <button type="submit" className="btn-primary" disabled={code.length !== 6 || mfa.isPending} aria-busy={mfa.isPending}>
            {mfa.isPending ? t('settings.garmin.verifying') : t('settings.garmin.verify')}
          </button>
          <button
            type="button"
            className="btn-ghost"
            onClick={() => {
              setMfaMethod(null);
              setCode('');
              mfa.reset();
            }}
          >
            {t('common.back')}
          </button>
        </div>
      </form>
    );
  }

  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        if (email.trim() && password) login.mutate();
      }}
      style={{ display: 'flex', flexDirection: 'column', gap: 12 }}
    >
      <p className="muted">{t('settings.garmin.loginHelp')}</p>
      <div className="field-row">
        <div className="field">
          <label className="field-label" htmlFor={`${ids}-email`}>{t('settings.garmin.email')}</label>
          <input
            id={`${ids}-email`}
            className="form-input"
            type="email"
            autoComplete="username"
            value={email}
            onChange={(e) => setEmail(e.target.value)}
          />
        </div>
        <div className="field">
          <label className="field-label" htmlFor={`${ids}-pw`}>{t('settings.garmin.password')}</label>
          <input
            id={`${ids}-pw`}
            className="form-input"
            type="password"
            autoComplete="current-password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
          />
        </div>
      </div>
      {login.isError && <p className="notice notice-bad" role="alert">{errorText(login.error)}</p>}
      <div>
        <button type="submit" className="btn-primary" disabled={!email.trim() || !password || login.isPending} aria-busy={login.isPending}>
          {login.isPending ? t('settings.garmin.signingIn') : t('settings.garmin.signIn')}
        </button>
      </div>
    </form>
  );
}

/** Garmin connection: Personal API key or email/password (+ MFA). Calls `onDone` once connected. */
export function GarminConnect({ onDone, initialMode = 'key' }: { onDone: () => void; initialMode?: Mode }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const ids = useId();
  const [mode, setMode] = useState<Mode>(initialMode);
  const tabRefs = useRef<(HTMLButtonElement | null)[]>([]);

  const done = () => {
    qc.invalidateQueries({ queryKey: ['onboarding'] });
    onDone();
  };

  // Arrow keys move between tabs (WAI-ARIA tabs pattern, automatic activation).
  const onKey = (e: React.KeyboardEvent, i: number) => {
    if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
    e.preventDefault();
    const next = (i + (e.key === 'ArrowRight' ? 1 : TABS.length - 1)) % TABS.length;
    setMode(TABS[next].mode);
    tabRefs.current[next]?.focus();
  };

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: 16 }}>
      <div className="segmented" role="tablist" aria-label={t('settings.garmin.method')} style={{ alignSelf: 'flex-start' }}>
        {TABS.map((tab, i) => (
          <button
            key={tab.mode}
            ref={(el) => {
              tabRefs.current[i] = el;
            }}
            type="button"
            role="tab"
            id={`${ids}-tab-${tab.mode}`}
            aria-selected={mode === tab.mode}
            aria-controls={`${ids}-panel`}
            tabIndex={mode === tab.mode ? 0 : -1}
            className="preset-btn"
            style={{ display: 'inline-flex', alignItems: 'center', gap: 8 }}
            onClick={() => setMode(tab.mode)}
            onKeyDown={(e) => onKey(e, i)}
          >
            {tab.icon}
            {t(`settings.garmin.tab.${tab.mode}`)}
          </button>
        ))}
      </div>
      <div role="tabpanel" id={`${ids}-panel`} aria-labelledby={`${ids}-tab-${mode}`}>
        {mode === 'key' ? <ApiKeyForm onDone={done} /> : <LoginForm onDone={done} />}
      </div>
    </div>
  );
}
