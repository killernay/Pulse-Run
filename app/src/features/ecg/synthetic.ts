/** Browser-dev only: a synthetic 30 s Lead I trace (512 Hz, µV). Not a real recording. */

const RATE = 512;
const SECONDS = 30;

/** Small deterministic PRNG so a recording looks the same on every load. */
function rng(seed: number): () => number {
  let a = seed >>> 0 || 1;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const bump = (t: number, c: number, w: number, a: number) => a * Math.exp(-((t - c) ** 2) / (2 * w * w));

/** One beat of P, Q, R, S and T waves around `r` (seconds); no P wave when `p` is false. */
function beat(t: number, r: number, p: boolean): number {
  const d = t - r;
  return (
    (p ? bump(d, -0.16, 0.025, 110) : 0) +
    bump(d, -0.03, 0.009, -120) +
    bump(d, 0, 0.012, 1050) +
    bump(d, 0.032, 0.010, -260) +
    bump(d, 0.25, 0.05, 280)
  );
}

/** Regular rhythm (`af` false) or an irregularly irregular one with a fibrillating baseline. */
export function syntheticEcg(seed: number, af: boolean): number[] {
  const rand = rng(seed);
  const beats: number[] = [];
  let t = 0.4;
  while (t < SECONDS + 1) {
    beats.push(t);
    t += af ? 0.36 + rand() * 0.75 : 0.86 + (rand() - 0.5) * 0.03;
  }
  const f1 = 5 + rand() * 2;
  const f2 = 8.3 + rand() * 1.5;
  const out: number[] = new Array(SECONDS * RATE);
  let wander = 0;
  for (let i = 0; i < out.length; i++) {
    const s = i / RATE;
    let v = 0;
    for (const r of beats) if (Math.abs(s - r) < 0.5) v += beat(s, r, !af);
    if (af) v += 28 * Math.sin(2 * Math.PI * f1 * s) + 18 * Math.sin(2 * Math.PI * f2 * s + 1);
    wander += (rand() - 0.5) * 2;
    v += 40 * Math.sin(2 * Math.PI * 0.25 * s) + wander * 0.05 + (rand() - 0.5) * 14;
    out[i] = Math.round(v * 1000) / 1000;
  }
  return out;
}

export const SYNTHETIC_RATE_HZ = RATE;
