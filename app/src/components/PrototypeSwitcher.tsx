// PROTOTYPE switcher (throwaway, branch prototype/lab-upload only). Hidden in production builds.
import { useEffect } from 'react';

export function readVariant(keys: string[]): string {
  const v = new URLSearchParams(window.location.search).get('variant') ?? keys[0];
  return keys.includes(v) ? v : keys[0];
}

export function PrototypeSwitcher({ variants, current, onChange }: {
  variants: { key: string; name: string }[]; current: string; onChange: (key: string) => void;
}) {
  const idx = Math.max(0, variants.findIndex((v) => v.key === current));
  const go = (d: number) => {
    const next = variants[(idx + d + variants.length) % variants.length].key;
    const url = new URL(window.location.href);
    url.searchParams.set('variant', next);
    window.history.replaceState(null, '', url);
    onChange(next);
  };
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement;
      if (t.closest('input, textarea, [contenteditable]')) return;
      if (e.key === 'ArrowLeft') go(-1);
      if (e.key === 'ArrowRight') go(1);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });
  if (import.meta.env.PROD) return null;
  const v = variants[idx];
  return (
    <div style={{ position: 'fixed', bottom: 18, left: '50%', transform: 'translateX(-50%)', zIndex: 9999, display: 'flex', alignItems: 'center', gap: 10,
      background: '#fff', color: '#111', borderRadius: 999, padding: '6px 10px', boxShadow: '0 6px 24px rgba(0,0,0,.35)', fontSize: 14 }}>
      <button type="button" onClick={() => go(-1)} style={{ border: 0, background: '#eee', borderRadius: 999, width: 28, height: 28, cursor: 'pointer' }}>←</button>
      <b>PROTOTYPE · {v.key}</b><span>({v.name})</span>
      <button type="button" onClick={() => go(1)} style={{ border: 0, background: '#eee', borderRadius: 999, width: 28, height: 28, cursor: 'pointer' }}>→</button>
    </div>
  );
}
