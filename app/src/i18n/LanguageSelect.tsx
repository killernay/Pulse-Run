import { useEffect } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { api, errorText } from '../api';
import { LANGS, applyLang, currentLang, isLang, useLang, type Lang } from './index';

const LANG_KEY = ['uiLanguage'] as const;

/**
 * Aligns the UI with the backend `ui_language` setting once per session: a saved choice wins;
 * with none saved, the language picked at startup (cache or system locale) is saved so the tray
 * and the AI coach use it too.
 */
export function useLanguageBootstrap() {
  const saved = useQuery({ queryKey: LANG_KEY, queryFn: api.uiLanguageGet, staleTime: Infinity });
  useEffect(() => {
    if (!saved.isSuccess) return;
    if (isLang(saved.data)) applyLang(saved.data);
    else void api.uiLanguageSet(currentLang()).catch((e) => console.error('ui_language_set failed', e));
  }, [saved.isSuccess, saved.data]);
}

/** Switches the language now, then saves it (tray, notifications and AI follow the backend setting). */
function useSetLanguage() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (lang: Lang) => {
      applyLang(lang);
      return api.uiLanguageSet(lang);
    },
    onSuccess: (lang) => {
      qc.setQueryData(LANG_KEY, lang);
      // Today's AI review is cached per language: fetch the one for the new language.
      void qc.invalidateQueries({ queryKey: ['aiWeeklyReview'] });
    },
  });
}

/** `ไทย | English` segmented control. */
export function LanguageSelect({ labelId }: { labelId: string }) {
  const { t } = useTranslation();
  const lang = useLang();
  const set = useSetLanguage();
  return (
    <>
      <div className="segmented" role="radiogroup" aria-labelledby={labelId}>
        {LANGS.map((l) => (
          <button
            key={l}
            type="button"
            role="radio"
            lang={l}
            aria-checked={lang === l}
            className="preset-btn"
            style={{ display: 'inline-flex', alignItems: 'center', gap: 8 }}
            onClick={() => lang !== l && set.mutate(l)}
          >
            {t(`common.lang.${l}`)}
          </button>
        ))}
      </div>
      {set.isError && <p className="status-bad" role="alert">{errorText(set.error)}</p>}
    </>
  );
}
