/**
 * Pulse Run design tokens for code that cannot read CSS variables directly (Plotly traces, three.js).
 * Values mirror docs/DESIGN.md and tokens.css; components never hard-code hex.
 */

export type ThemeName = 'dark' | 'light';

export interface ThemeTokens {
  bg: string;
  surface: string;
  surface2: string;
  border: string;
  text: string;
  textMuted: string;
  textSubtle: string;
  brand: string;
  onBrand: string;
  /** Effort series (current athlete data) = brand. */
  dataEffort: string;
  dataRecovery: string;
  dataNeutral: string;
  good: string;
  warn: string;
  bad: string;
  /** Chart gridlines. */
  grid: string;
  /** HR zones Z1→Z5: neutral → brand 40% → 70% → 100% → bad. */
  effortRamp: [string, string, string, string, string];
  /** Sleep stages awake → light → REM → deep: neutral → recovery 45% → 75% → 100%. */
  recoveryRamp: [string, string, string, string];
}

/** `#RRGGBB` at `alpha` as `rgba()`. */
export function alpha(hex: string, a: number): string {
  const n = parseInt(hex.slice(1), 16);
  return `rgba(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}, ${a})`;
}

function build(base: Omit<ThemeTokens, 'dataEffort' | 'grid' | 'effortRamp' | 'recoveryRamp'>, gridAlpha: number): ThemeTokens {
  return {
    ...base,
    dataEffort: base.brand,
    grid: alpha(base.textSubtle, gridAlpha),
    effortRamp: [base.dataNeutral, alpha(base.brand, 0.4), alpha(base.brand, 0.7), base.brand, base.bad],
    recoveryRamp: [base.dataNeutral, alpha(base.dataRecovery, 0.45), alpha(base.dataRecovery, 0.75), base.dataRecovery],
  };
}

export const THEMES: Record<ThemeName, ThemeTokens> = {
  dark: build(
    {
      bg: '#0E0F11',
      surface: '#16181C',
      surface2: '#1D2025',
      border: '#2A2E35',
      text: '#F2F3F5',
      textMuted: '#9AA1AC',
      textSubtle: '#6B7280',
      brand: '#FF5A1F',
      onBrand: '#111317',
      dataRecovery: '#5B8DEF',
      dataNeutral: '#8B929C',
      good: '#2BB673',
      warn: '#E0A100',
      bad: '#E5484D',
    },
    0.22,
  ),
  light: build(
    {
      bg: '#F6F6F4',
      surface: '#FFFFFF',
      surface2: '#F0F0EE',
      border: '#E4E4E1',
      text: '#111317',
      textMuted: '#5B6270',
      textSubtle: '#8A909A',
      brand: '#E8480F',
      onBrand: '#FFFFFF',
      dataRecovery: '#2F6BD8',
      dataNeutral: '#9AA0A8',
      good: '#14935A',
      warn: '#B57F00',
      bad: '#D1343A',
    },
    0.25,
  ),
};

export const FONT_DISPLAY = "'Barlow Condensed', 'IBM Plex Sans Thai', system-ui, sans-serif";
export const FONT_SANS = "'IBM Plex Sans Thai', system-ui, -apple-system, sans-serif";
