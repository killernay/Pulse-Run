import { useMemo } from 'react';
import Plotly from 'plotly.js-dist-min';
import createPlotlyComponent from 'react-plotly.js/factory';
import { THEMES, FONT_SANS, type ThemeName, type ThemeTokens } from '../theme/tokens';
import { usePrefersReducedMotion } from '../hooks/usePrefersReducedMotion';
import { useLang } from '../i18n';

const Plot = createPlotlyComponent(Plotly);

/** Plotly's Thai date locale (month/day names for date axes and hover headers), built from Intl. */
function registerThaiLocale() {
  const names = (opts: Intl.DateTimeFormatOptions, n: number, at: (i: number) => Date) =>
    Array.from({ length: n }, (_, i) => new Intl.DateTimeFormat('th-TH', opts).format(at(i)));
  const month = (i: number) => new Date(2024, i, 1);
  const day = (i: number) => new Date(2024, 0, 7 + i); // 7 Jan 2024 is a Sunday
  Plotly.register({
    moduleType: 'locale',
    name: 'th',
    dictionary: {},
    format: {
      days: names({ weekday: 'long' }, 7, day),
      shortDays: names({ weekday: 'short' }, 7, day),
      months: names({ month: 'long' }, 12, month),
      shortMonths: names({ month: 'short' }, 12, month),
      date: '%d/%m/%Y',
    },
  });
}
registerThaiLocale();

/** Loose trace / layout objects: callers build plain Plotly JSON. */
type PlotObject = Record<string, unknown>;

export interface PlotlyChartProps {
  theme: ThemeName;
  /** Wrapper height in px (Plotly needs an explicit box). */
  height: number;
  data: PlotObject[];
  layout?: PlotObject;
  /** Accessible name for the chart region. */
  label?: string;
}

interface ChartChrome {
  text: string;
  muted: string;
  border: string;
  surface2: string;
  grid: string;
  font: string;
  colorway: string[];
}

/** Chart chrome colours from the live CSS variables, falling back to the static tokens. */
function chrome(theme: ThemeName): ChartChrome {
  const t: ThemeTokens = THEMES[theme];
  const cs = getComputedStyle(document.documentElement);
  const v = (name: string, fallback: string) => cs.getPropertyValue(name).trim() || fallback;
  return {
    text: v('--text', t.text),
    muted: v('--text-muted', t.textMuted),
    border: v('--border', t.border),
    surface2: v('--surface-2', t.surface2),
    grid: t.grid,
    font: v('--font-sans', FONT_SANS),
    colorway: [t.brand, t.dataRecovery, t.dataNeutral],
  };
}

const isAxis = (key: string) => /^[xy]axis\d*$/.test(key);

/** Merges caller layout over the themed base; axis objects merge key by key. */
function themedLayout(c: ChartChrome, layout: PlotObject, reduced: boolean): PlotObject {
  const axis = {
    gridcolor: c.grid,
    linecolor: c.border,
    zerolinecolor: c.border,
    tickfont: { size: 11, color: c.muted },
    title: { font: { size: 11, color: c.muted } },
    automargin: true,
  };
  const out: PlotObject = {
    autosize: true,
    paper_bgcolor: 'rgba(0,0,0,0)',
    plot_bgcolor: 'rgba(0,0,0,0)',
    font: { family: c.font, size: 12, color: c.muted },
    colorway: c.colorway,
    margin: { l: 48, r: 16, t: 24, b: 40 },
    hovermode: 'x unified',
    hoverlabel: { bgcolor: c.surface2, bordercolor: c.border, font: { family: c.font, color: c.text, size: 12 } },
    legend: { orientation: 'h', y: -0.18, font: { color: c.muted, size: 11 }, bgcolor: 'rgba(0,0,0,0)' },
    xaxis: { ...axis },
    yaxis: { ...axis },
    ...(reduced ? { transition: { duration: 0 } } : {}),
  };
  for (const [key, value] of Object.entries(layout)) {
    if (isAxis(key) && value && typeof value === 'object') {
      const v = value as PlotObject;
      out[key] = { ...axis, ...v, title: typeof v.title === 'object' ? { ...axis.title, ...(v.title as PlotObject) } : v.title ?? axis.title };
    } else {
      out[key] = value;
    }
  }
  return out;
}

const CONFIG = { displayModeBar: false, displaylogo: false, responsive: true } as const;
const CONFIG_BY_LANG = { th: { ...CONFIG, locale: 'th' }, en: { ...CONFIG, locale: 'en' } } as const;

export function PlotlyChart({ theme, height, data, layout = {}, label }: PlotlyChartProps) {
  const reduced = usePrefersReducedMotion();
  const lang = useLang();
  const c = useMemo(() => chrome(theme), [theme]);
  return (
    <div className="plot" style={{ height }} role="figure" aria-label={label}>
      <Plot
        key={lang}
        data={data as unknown as Plotly.Data[]}
        layout={themedLayout(c, layout, reduced) as Partial<Plotly.Layout>}
        config={CONFIG_BY_LANG[lang]}
        useResizeHandler
        style={{ width: '100%', height: '100%' }}
      />
    </div>
  );
}
