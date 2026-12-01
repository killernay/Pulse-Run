import { useEffect, useRef, useState } from 'react';
import { usePrefersReducedMotion } from './usePrefersReducedMotion';

const easeOutCubic = (t: number) => 1 - Math.pow(1 - t, 3);

/** Animates from the previous value (0 on first run) to `target` with easeOutCubic. */
export function useCountUp(target: number | null, durationMs = 900): number | null {
  const reduced = usePrefersReducedMotion();
  const [value, setValue] = useState<number | null>(reduced || target == null ? target : 0);
  const fromRef = useRef(0);

  useEffect(() => {
    if (target == null || reduced || durationMs <= 0) {
      setValue(target);
      if (target != null) fromRef.current = target;
      return;
    }
    const from = fromRef.current;
    const start = performance.now();
    let raf = 0;
    const tick = (now: number) => {
      const p = Math.min(1, (now - start) / durationMs);
      const v = from + (target - from) * easeOutCubic(p);
      setValue(v);
      fromRef.current = v;
      if (p < 1) raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [target, durationMs, reduced]);

  return value;
}
