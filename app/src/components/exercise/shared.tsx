import React from 'react';
import { useCountUp } from '../../hooks/useCountUp';

/** CSS custom properties (e.g. --i stagger index) as a style object. */
export const vars = (o: Record<string, string | number>) => o as React.CSSProperties;

const emptyStyle: React.CSSProperties = { textAlign: 'center', padding: '40px 0', color: 'var(--text-muted)', fontSize: '0.88rem' };

export function Empty({ children }: { children: React.ReactNode }) {
  return <div style={emptyStyle}>{children}</div>;
}

/** Rounded count-up for numeric display; null stays null. */
export function CountUp({ value, digits = 0 }: { value: number | null; digits?: number }) {
  const v = useCountUp(value);
  return <>{v == null ? '—' : v.toFixed(digits)}</>;
}

export function CardHeader({ icon, title, subtitle, right }: {
  icon: React.ReactNode; title: string; subtitle?: React.ReactNode; right?: React.ReactNode;
}) {
  return (
    <div className="chart-header">
      <div className="chart-title-group">
        <h2>{icon}{title}</h2>
        {subtitle && <p className="chart-subtitle">{subtitle}</p>}
      </div>
      {right && <div className="chart-controls">{right}</div>}
    </div>
  );
}
