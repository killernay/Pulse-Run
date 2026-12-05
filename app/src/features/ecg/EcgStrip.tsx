import { useId, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import type { EcgWaveform } from '../../api';
import { fmtDateTime, fmtNum } from '../../i18n/format';
import { LEAD_MM, ROW_MM, ROW_SECONDS, STRIP_WIDTH_MM, buildStrip, gridPaths } from './ecg';

/** One recording drawn on standard ECG paper (SVG in millimetres, so it stays crisp at any width). */
export function EcgStrip({ wave }: { wave: EcgWaveform }) {
  const { t } = useTranslation();
  const clipBase = useId();
  const strip = useMemo(() => buildStrip(wave.samples, wave.sample_rate_hz, wave.unit), [wave]);
  const grid = useMemo(() => (strip ? gridPaths(STRIP_WIDTH_MM, strip.heightMm) : null), [strip]);

  if (!strip || !grid) return <p className="notice" role="note">{t('ecg.unitUnsupported', { unit: wave.unit })}</p>;

  const label = t('ecg.stripLabel', {
    when: fmtDateTime(wave.recorded_at),
    classification: wave.classification || t('ecg.unclassified'),
    lead: wave.lead,
    seconds: fmtNum(strip.seconds, 0),
  });

  return (
    <div className="ecg-scroll" role="region" aria-label={t('ecg.scrollLabel')} tabIndex={0}>
      <svg className="ecg-svg" viewBox={`0 0 ${STRIP_WIDTH_MM} ${strip.heightMm}`} role="img" aria-label={label}>
        <defs>
          {strip.baselines.map((_, r) => (
            <clipPath key={r} id={`${clipBase}-${r}`}>
              <rect x={LEAD_MM} y={r * ROW_MM} width={STRIP_WIDTH_MM - LEAD_MM} height={ROW_MM} />
            </clipPath>
          ))}
        </defs>
        <rect className="ecg-paper" width={STRIP_WIDTH_MM} height={strip.heightMm} />
        <path className="ecg-grid ecg-grid-minor" d={grid.minor} />
        <path className="ecg-grid ecg-grid-major" d={grid.major} />
        {strip.traces.map((d, r) => (
          <g key={r}>
            <path className="ecg-cal" d={strip.calibration[r]} />
            <text className="ecg-time" x={1} y={r * ROW_MM + 5}>{r * ROW_SECONDS} s</text>
            <path className="ecg-trace" d={d} clipPath={`url(#${clipBase}-${r})`} />
          </g>
        ))}
      </svg>
    </div>
  );
}
