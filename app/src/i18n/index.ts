import i18n from 'i18next';
import { initReactI18next, useTranslation } from 'react-i18next';
import th from '../locales/th.json';
import en from '../locales/en.json';

/** UI languages; matches the backend `ui_language` setting. */
export type Lang = 'th' | 'en';
export const LANGS: readonly Lang[] = ['th', 'en'];

/** Last applied language, so the first paint after a restart is already right. */
const CACHE_KEY = 'pulse.lang';

export const isLang = (v: unknown): v is Lang => v === 'th' || v === 'en';

/** System locale → `th` for Thai, `en` for everything else. */
export function systemLang(): Lang {
  const langs = typeof navigator === 'undefined' ? [] : (navigator.languages ?? [navigator.language]);
  return langs[0]?.toLowerCase().startsWith('th') ? 'th' : 'en';
}

function cachedLang(): Lang | null {
  try {
    const v = localStorage.getItem(CACHE_KEY);
    return isLang(v) ? v : null;
  } catch {
    return null;
  }
}

function applyDocumentLang(lang: Lang) {
  if (typeof document !== 'undefined') document.documentElement.lang = lang;
}

const initial = cachedLang() ?? systemLang();
applyDocumentLang(initial);

void i18n.use(initReactI18next).init({
  resources: { th: { translation: th }, en: { translation: en } },
  lng: initial,
  fallbackLng: false,
  supportedLngs: [...LANGS],
  interpolation: { escapeValue: false },
  returnNull: false,
  initAsync: false,
});

/** Current UI language. */
export const currentLang = (): Lang => (isLang(i18n.language) ? i18n.language : 'th');

/** Switches the UI language now (resources are bundled, so this is synchronous in effect). */
export function applyLang(lang: Lang) {
  applyDocumentLang(lang);
  try {
    localStorage.setItem(CACHE_KEY, lang);
  } catch {
    /* private mode: the backend setting still holds it */
  }
  if (i18n.language !== lang) void i18n.changeLanguage(lang);
}

/** Current language; re-renders the caller on change. */
export function useLang(): Lang {
  const { i18n: inst } = useTranslation();
  return isLang(inst.language) ? inst.language : 'th';
}

export default i18n;
