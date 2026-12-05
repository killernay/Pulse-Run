import React, { useEffect, useRef, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { Activity, Bot, CalendarDays, Gauge, HeartPulse, Settings, Stethoscope } from 'lucide-react';
import { api, type OnboardingStatus } from './api';
import { useBackendEvents, SyncPill } from './sync';
import { useTheme } from './theme/theme';
import { ExerciseTab } from './components/ExerciseTab';
import { TrainingTab } from './components/TrainingTab';
import { DoctorReportTab } from './components/DoctorReportTab';
import { RecoveryPage } from './pages/RecoveryPage';
import { CoachPage } from './pages/CoachPage';
import { SettingsPage } from './pages/SettingsPage';
import { Onboarding } from './pages/Onboarding';
import { useLanguageBootstrap } from './i18n/LanguageSelect';
import type { EcgFocus } from './features/ecg/EcgCard';

type Page = 'exercise' | 'recovery' | 'plan' | 'coach' | 'doctor' | 'settings';

const NAV: { page: Page; icon: React.ReactNode }[] = [
  { page: 'exercise', icon: <Gauge size={18} aria-hidden /> },
  { page: 'recovery', icon: <HeartPulse size={18} aria-hidden /> },
  { page: 'plan', icon: <CalendarDays size={18} aria-hidden /> },
  { page: 'coach', icon: <Bot size={18} aria-hidden /> },
  { page: 'doctor', icon: <Stethoscope size={18} aria-hidden /> },
  { page: 'settings', icon: <Settings size={18} aria-hidden /> },
];

const needsOnboarding = (s: OnboardingStatus) => s.garmin === 'none' || !s.profile_set;

function Sidebar({ page, onNavigate }: { page: Page; onNavigate: (p: Page) => void }) {
  const { t } = useTranslation();
  const refs = useRef<(HTMLButtonElement | null)[]>([]);

  // Up/Down/Home/End move focus within the nav list.
  const onKey = (e: React.KeyboardEvent, i: number) => {
    const last = NAV.length - 1;
    const next =
      e.key === 'ArrowDown' ? (i === last ? 0 : i + 1)
      : e.key === 'ArrowUp' ? (i === 0 ? last : i - 1)
      : e.key === 'Home' ? 0
      : e.key === 'End' ? last
      : null;
    if (next == null) return;
    e.preventDefault();
    refs.current[next]?.focus();
  };

  return (
    <aside className="sidebar">
      <div className="sidebar-brand">
        <span className="sidebar-mark" aria-hidden><Activity size={18} /></span>
        <span className="sidebar-name">Pulse Run</span>
      </div>
      <nav className="nav" aria-label={t('nav.menu')}>
        {NAV.map((n, i) => (
          <button
            key={n.page}
            ref={(el) => {
              refs.current[i] = el;
            }}
            type="button"
            className="nav-item"
            aria-current={page === n.page ? 'page' : undefined}
            aria-keyshortcuts={`Meta+${i + 1}`}
            onClick={() => onNavigate(n.page)}
            onKeyDown={(e) => onKey(e, i)}
          >
            {n.icon}
            <span className="nav-label">{t(`nav.${n.page}.label`)}</span>
            <span className="nav-sub" aria-hidden>{t(`nav.${n.page}.sub`)}</span>
          </button>
        ))}
      </nav>
      <div className="sidebar-foot">
        <SyncPill />
      </div>
    </aside>
  );
}

export function App() {
  const { t } = useTranslation();
  useBackendEvents();
  useLanguageBootstrap();
  const { theme } = useTheme();
  const [page, setPage] = useState<Page>('exercise');
  const [ecgFocus, setEcgFocus] = useState<EcgFocus | null>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const status = useQuery({ queryKey: ['onboarding'], queryFn: api.onboardingStatus });
  // Sticky for the session: once the wizard opens it stays until finished, even as steps update the status.
  const [wizard, setWizard] = useState<'unknown' | 'open' | 'closed'>('unknown');

  useEffect(() => {
    if (wizard !== 'unknown') return;
    if (status.data) setWizard(needsOnboarding(status.data) ? 'open' : 'closed');
    else if (status.isError) setWizard('closed');
  }, [status.data, status.isError, wizard]);

  // ⌘1…⌘6 switch pages (NAV order).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.metaKey || e.altKey || e.ctrlKey) return;
      const n = NAV[Number(e.key) - 1];
      if (!n) return;
      e.preventDefault();
      navigate(n.page);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });

  /** Opens `p`; with `section`, scrolls to and focuses the element with that id instead of the title. */
  const navigate = (p: Page, section?: string) => {
    setPage(p);
    requestAnimationFrame(() => {
      const target = section ? document.getElementById(section) : null;
      if (target) {
        target.scrollIntoView({ block: 'start' });
        target.focus({ preventScroll: true });
      } else {
        headingRef.current?.focus();
      }
    });
  };

  /** Today's ECG tile: open the Recovery page's ECG card on that recording. */
  const openEcg = (at: string) => {
    setEcgFocus((f) => ({ at, nonce: (f?.nonce ?? 0) + 1 }));
    navigate('recovery');
  };

  if (wizard === 'unknown') return <div className="onb" aria-busy="true" />;
  if (wizard === 'open' && status.data) {
    return <Onboarding status={status.data} onFinish={() => setWizard('closed')} />;
  }

  return (
    <div className="app">
      <a className="skip-link" href="#main">{t('nav.skip')}</a>
      <Sidebar page={page} onNavigate={navigate} />
      <main className="main" id="main">
        <div className="main-inner">
          <header className="page-head no-print">
            <div>
              <h1 className="page-title" ref={headingRef} tabIndex={-1} style={{ outline: 'none' }}>{t(`nav.${page}.title`)}</h1>
              <p className="page-sub">{t(`nav.${page}.subtitle`)}</p>
            </div>
          </header>
          {page === 'exercise' && <ExerciseTab theme={theme} onOpenSettings={(s) => navigate('settings', s)} onOpenCoach={() => navigate('coach')} onOpenEcg={openEcg} />}
          {page === 'recovery' && <RecoveryPage theme={theme} ecgFocus={ecgFocus} onOpenSettings={(s) => navigate('settings', s)} />}
          {page === 'plan' && <TrainingTab onOpenSettings={(s) => navigate('settings', s)} />}
          {page === 'coach' && <CoachPage onOpenSettings={(s) => navigate('settings', s)} />}
          {page === 'doctor' && <DoctorReportTab />}
          {page === 'settings' && <SettingsPage />}
        </div>
      </main>
    </div>
  );
}
