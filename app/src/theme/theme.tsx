import React, { createContext, useCallback, useContext, useState } from 'react';
import type { ThemeName } from './tokens';

const STORAGE_KEY = 'pulse.theme';

/** Saved theme, dark by default. */
export function savedTheme(): ThemeName {
  try {
    return localStorage.getItem(STORAGE_KEY) === 'light' ? 'light' : 'dark';
  } catch {
    return 'dark';
  }
}

/**
 * Writes the theme to :root before React re-renders, so components that read CSS variables during
 * render (Plotly wrapper, three.js palettes) see the new values.
 */
export function applyTheme(theme: ThemeName) {
  document.documentElement.dataset.theme = theme;
}

interface ThemeCtx {
  theme: ThemeName;
  setTheme: (t: ThemeName) => void;
}

const Ctx = createContext<ThemeCtx | null>(null);

export function ThemeProvider({ children }: { children: React.ReactNode }) {
  const [theme, setState] = useState<ThemeName>(savedTheme);
  const setTheme = useCallback((t: ThemeName) => {
    applyTheme(t);
    try {
      localStorage.setItem(STORAGE_KEY, t);
    } catch {
      /* storage unavailable: theme still applies for this session */
    }
    setState(t);
  }, []);
  return <Ctx.Provider value={{ theme, setTheme }}>{children}</Ctx.Provider>;
}

export function useTheme(): ThemeCtx {
  const ctx = useContext(Ctx);
  if (!ctx) throw new Error('useTheme outside ThemeProvider');
  return ctx;
}
