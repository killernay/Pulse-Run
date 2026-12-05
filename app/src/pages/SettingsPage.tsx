import React, { useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { Bike, ClipboardCheck, FileHeart, FlaskConical, Link2, Moon, Sun, Unlink, UserRound, Info, Upload } from 'lucide-react';
import NOTICE from '../../../NOTICE?raw';
import { api, errorText, isTauri, pickFile, type GarminConnection, type ImportCounts } from '../api';
import { GarminConnect } from '../components/GarminConnect';
import { ProfileForm } from '../components/ProfileForm';
import { SCREENING_KEY, ScreeningForm, ScreeningResult } from '../components/ScreeningForm';
import { SportPicker } from '../components/SportPicker';
import { localToday } from '../components/TrainingTab';
import { CardHeader } from '../components/exercise/shared';
import { useTheme } from '../theme/theme';
import { AiSettingsSection } from '../features/ai/AiSettingsSection';
import { LabReportImport } from '../features/labs/LabReportImport';
import i18n from '../i18n';
import { fmtDate, fmtNum } from '../i18n/format';
import { LanguageSelect } from '../i18n/LanguageSelect';

const CONNECTION_TONE: Record<GarminConnection, 'good' | 'warn' | 'bad'> = {
  none: 'bad',
  api_key: 'warn',
  login: 'good',
  both: 'good',
};

function GarminSection() {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const { data: status } = useQuery({ queryKey: ['onboarding'], queryFn: api.onboardingStatus });
  const [connecting, setConnecting] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const disconnect = useMutation({
    mutationFn: api.garminDisconnect,
    onSuccess: () => {
      setConfirming(false);
      qc.invalidateQueries({ queryKey: ['onboarding'] });
    },
  });

  return (
    <section className="chart-card" aria-labelledby="set-garmin">
      <CardHeader icon={<Link2 size={18} color="var(--text-muted)" />} title="Garmin Connect" />
      <div className="settings-row">
        <div>
          <div id="set-garmin" className="field-label">{t('settings.garmin.status')}</div>
          <div className={status ? `status-${CONNECTION_TONE[status.garmin]}` : 'muted'}>
            {status ? t(`settings.garmin.connection.${status.garmin}`) : t('settings.garmin.checking')}
          </div>
        </div>
        <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
          <button type="button" className="btn" aria-expanded={connecting} onClick={() => setConnecting(!connecting)}>
            <Link2 size={16} aria-hidden />{status?.garmin === 'none' ? t('settings.garmin.connect') : t('settings.garmin.reconnect')}
          </button>
          {status && status.garmin !== 'none' && !confirming && (
            <button type="button" className="btn-ghost btn-danger" onClick={() => setConfirming(true)}>
              <Unlink size={16} aria-hidden />{t('settings.garmin.disconnect')}
            </button>
          )}
        </div>
      </div>
      {confirming && (
        <div className="notice notice-bad" role="alertdialog" aria-label={t('settings.garmin.confirmDisconnect')}>
          <p style={{ marginBottom: 8 }}>{t('settings.garmin.disconnectHelp')}</p>
          <div style={{ display: 'flex', gap: 8 }}>
            <button type="button" className="btn btn-danger" onClick={() => disconnect.mutate()} disabled={disconnect.isPending} autoFocus>
              {disconnect.isPending ? t('settings.garmin.disconnecting') : t('settings.garmin.confirmDisconnect')}
            </button>
            <button type="button" className="btn-ghost" onClick={() => setConfirming(false)}>{t('common.cancel')}</button>
          </div>
          {disconnect.isError && <p className="status-bad" role="alert">{errorText(disconnect.error)}</p>}
        </div>
      )}
      {connecting && (
        <GarminConnect
          initialMode={status?.garmin === 'api_key' ? 'login' : 'key'}
          onDone={() => setConnecting(false)}
        />
      )}
    </section>
  );
}

function ProfileSection() {
  const { t } = useTranslation();
  const { data, isLoading, isError, error } = useQuery({ queryKey: ['profile'], queryFn: api.profileGet });
  return (
    <section className="chart-card">
      <CardHeader icon={<UserRound size={18} color="var(--text-muted)" />} title={t('settings.profile.title')} subtitle={t('settings.profile.subtitle')} />
      {isError && <p className="notice notice-bad" role="alert">{errorText(error)}</p>}
      {isLoading && <div className="skeleton" style={{ height: 320 }} aria-busy="true" aria-label={t('settings.profile.loading')} />}
      {/* Keyed so a background refresh re-seeds the form fields. */}
      {data && <ProfileForm key={JSON.stringify(data)} initial={data} submitLabel={t('settings.profile.save')} />}
    </section>
  );
}

function ClearanceRow() {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const { data } = useQuery({ queryKey: SCREENING_KEY, queryFn: api.screeningStatus });
  const [checked, setChecked] = useState(false);
  const [day, setDay] = useState(localToday);
  const save = useMutation({
    mutationFn: api.screeningRecordClearance,
    onSuccess: (u) => {
      qc.setQueryData(SCREENING_KEY, u.status);
      qc.invalidateQueries({ queryKey: ['plan'] });
      setChecked(false);
    },
  });
  const c = data?.clearance;
  const future = day > localToday();
  return (
    <div className="settings-row" style={{ alignItems: 'flex-start' }}>
      <div style={{ display: 'flex', flexDirection: 'column', gap: 8, minWidth: 0, flex: 1 }}>
        <div className={c ? (c.valid ? 'status-good' : 'status-warn') : 'muted'}>
          {!c
            ? t('screening.settings.clearanceNone')
            : c.symptoms_changed
              ? t('screening.settings.clearanceChanged', { date: fmtDate(c.day) })
              : c.expired
                ? t('screening.settings.clearanceExpired', { date: fmtDate(c.day), until: fmtDate(c.expires) })
                : t('screening.settings.clearanceOn', { date: fmtDate(c.day), until: fmtDate(c.expires) })}
        </div>
        <label style={{ display: 'flex', alignItems: 'center', gap: 8, cursor: 'pointer' }}>
          <input type="checkbox" style={{ accentColor: 'var(--brand)' }} checked={checked} onChange={(e) => setChecked(e.target.checked)} />
          <span className="field-label">{t('screening.settings.clearance')}</span>
        </label>
        {checked && (
          <div className="field" style={{ maxWidth: 240 }}>
            <label className="field-label" htmlFor="set-clearance-day">{t('screening.settings.clearanceDate')}</label>
            <input id="set-clearance-day" className="form-input" type="date" max={localToday()} value={day} aria-invalid={future} onChange={(e) => setDay(e.target.value)} />
            {future && <span className="field-help status-bad">{t('screening.settings.clearanceFuture')}</span>}
          </div>
        )}
        <div aria-live="polite">
          {save.isSuccess && <span className="status-good">{t('screening.settings.clearanceSaved')}</span>}
          {save.isError && <span className="status-bad">{errorText(save.error)}</span>}
        </div>
      </div>
      <button type="button" className="btn" disabled={!checked || !day || future || save.isPending} aria-busy={save.isPending} onClick={() => save.mutate(day)}>
        {t('screening.settings.clearanceSave')}
      </button>
    </div>
  );
}

function ScreeningSection() {
  const { t } = useTranslation();
  const { data, isError, error } = useQuery({ queryKey: SCREENING_KEY, queryFn: api.screeningStatus });
  const [mode, setMode] = useState<'closed' | 'redo' | 'symptom'>('closed');
  const [submitted, setSubmitted] = useState(false);
  const latest = data?.latest;
  const toggle = (m: 'redo' | 'symptom') => {
    setMode(mode === m ? 'closed' : m);
    setSubmitted(false);
  };
  // A blocking result offers the doctor's OK right under it; the separate row would repeat it.
  const inlineClearance = !!latest && !data?.decision.plan_allowed && (mode === 'closed' || submitted);
  return (
    <section className="chart-card" id="screening" tabIndex={-1} style={{ outline: 'none' }} aria-labelledby="set-screening">
      <CardHeader icon={<ClipboardCheck size={18} color="var(--text-muted)" />} title={t('screening.title')} subtitle={t('screening.settings.subtitle')} />
      {isError && <p className="notice notice-bad" role="alert">{errorText(error)}</p>}
      <div className="settings-row">
        <div>
          <div id="set-screening" className="field-label">
            {latest ? t('screening.settings.last', { date: fmtDate(latest.day) }) : t('screening.settings.never')}
          </div>
          {data?.next_due && <div className="field-help">{t('screening.settings.nextDue', { date: fmtDate(data.next_due) })}</div>}
          {data?.decision.rescreen && <div className="status-warn">{t(`screening.banner.${data.decision.rescreen}`)}</div>}
        </div>
        <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
          <button type="button" className="btn" aria-expanded={mode === 'redo'} onClick={() => toggle('redo')}>
            {latest ? t('screening.settings.redo') : t('screening.settings.start')}
          </button>
          {latest && (
            <button type="button" className="btn" aria-expanded={mode === 'symptom'} onClick={() => toggle('symptom')}>
              {t('screening.settings.newSymptom')}
            </button>
          )}
        </div>
      </div>
      {mode === 'closed' && data && <ScreeningResult status={data} />}
      {mode !== 'closed' && (
        <ScreeningForm key={mode} initial={latest?.answers} newSymptom={mode === 'symptom'} onDone={() => setSubmitted(true)} />
      )}
      {!inlineClearance && <ClearanceRow />}
    </section>
  );
}

function countsText(c: ImportCounts): string {
  const parts = Object.entries(c).map(([k, v]) => `${k} ${fmtNum(v)}`);
  return parts.length ? parts.join(' · ') : i18n.t('settings.import.nothingNew');
}

function ImportRow({ icon, title, help, steps, extensions, run }: {
  icon: React.ReactNode; title: string; help: string; steps?: string[]; extensions: string[]; run: (path: string) => Promise<ImportCounts>;
}) {
  const { t } = useTranslation();
  const [path, setPath] = useState<string | null>(null);
  const job = useMutation({ mutationFn: run });
  const choose = async () => {
    const p = await pickFile(title, extensions);
    if (!p) return;
    setPath(p);
    job.mutate(p);
  };
  return (
    <div className="settings-row">
      <div style={{ minWidth: 0, flex: 1 }}>
        <div className="field-label" style={{ display: 'flex', alignItems: 'center', gap: 8 }}>{icon}{title}</div>
        <div className="field-help">{help}</div>
        {steps && (
          <ol className="field-help" style={{ margin: '6px 0 0', paddingLeft: 20, display: 'flex', flexDirection: 'column', gap: 4 }}>
            {steps.map((s) => <li key={s}>{s}</li>)}
          </ol>
        )}
        {path && <div className="field-help" style={{ wordBreak: 'break-all' }}>{path}</div>}
        <div aria-live="polite">
          {job.isPending && <span className="muted">{t('settings.import.running')}</span>}
          {job.isSuccess && <span className="status-good">{t('settings.import.done', { counts: countsText(job.data) })}</span>}
          {job.isError && <span className="status-bad">{errorText(job.error)}</span>}
        </div>
      </div>
      <button type="button" className="btn" onClick={choose} disabled={job.isPending} aria-busy={job.isPending}>
        <Upload size={16} aria-hidden />{t('settings.import.choose')}
      </button>
    </div>
  );
}

function ImportSection() {
  const { t } = useTranslation();
  const { data: labs } = useQuery({ queryKey: ['labSummary'], queryFn: api.labSummary });
  const flagged = labs?.results.filter((r) => r.flag).length ?? 0;
  return (
    <section className="chart-card" id="import-data" tabIndex={-1} style={{ outline: 'none' }}>
      <CardHeader icon={<Upload size={18} color="var(--text-muted)" />} title={t('settings.import.title')} />
      <ImportRow
        icon={<FileHeart size={16} aria-hidden />}
        title="Apple Health export"
        help={t('settings.import.appleHelp')}
        steps={[
          t('settings.import.appleStep1'),
          t('settings.import.appleStep2'),
          t('settings.import.appleStep3'),
          t('settings.import.appleStep4'),
        ]}
        extensions={['zip', 'xml']}
        run={api.importAppleExport}
      />
      <LabReportImport />
      <ImportRow
        icon={<FlaskConical size={16} aria-hidden />}
        title={t('settings.import.labsTitle')}
        help={
          labs
            ? t('settings.import.labsSummary', {
                date: fmtDate(labs.collected_on),
                source: labs.source,
                n: fmtNum(labs.results.length),
                flagged: fmtNum(flagged),
              })
            : t('settings.import.noLabs')
        }
        extensions={['json']}
        run={api.importLabs}
      />
      {!isTauri && <p className="field-help">{t('settings.import.devNote')}</p>}
    </section>
  );
}

function AppearanceSection() {
  const { t } = useTranslation();
  const { theme, setTheme } = useTheme();
  return (
    <section className="chart-card">
      <CardHeader icon={theme === 'dark' ? <Moon size={18} color="var(--text-muted)" /> : <Sun size={18} color="var(--text-muted)" />} title={t('settings.appearance.title')} />
      <div className="settings-row">
        <span className="field-label" id="set-lang">{t('common.lang.label')}</span>
        <LanguageSelect labelId="set-lang" />
      </div>
      <div className="settings-row">
        <span className="field-label" id="set-theme">{t('settings.appearance.theme')}</span>
        <div className="segmented" role="radiogroup" aria-labelledby="set-theme">
          {(['dark', 'light'] as const).map((th) => (
            <button
              key={th}
              type="button"
              role="radio"
              aria-checked={theme === th}
              className="preset-btn"
              style={{ display: 'inline-flex', alignItems: 'center', gap: 8 }}
              onClick={() => setTheme(th)}
            >
              {th === 'dark' ? <Moon size={16} aria-hidden /> : <Sun size={16} aria-hidden />}
              {t(`settings.appearance.${th}`)}
            </button>
          ))}
        </div>
      </div>
    </section>
  );
}

function AboutSection() {
  const { t } = useTranslation();
  return (
    <section className="chart-card">
      <CardHeader icon={<Info size={18} color="var(--text-muted)" />} title={t('settings.about.title')} />
      <p className="muted">{t('settings.about.body')}</p>
      <pre className="notice-text" tabIndex={0} aria-label="NOTICE">{NOTICE}</pre>
    </section>
  );
}

function SportSection() {
  const { t } = useTranslation();
  return (
    <section className="chart-card">
      <CardHeader icon={<Bike size={18} color="var(--text-muted)" />} title={t('settings.sport.title')} />
      <SportPicker />
    </section>
  );
}

export function SettingsPage() {
  return (
    <>
      <GarminSection />
      <SportSection />
      <ProfileSection />
      <ScreeningSection />
      <ImportSection />
      <AiSettingsSection />
      <AppearanceSection />
      <AboutSection />
    </>
  );
}
