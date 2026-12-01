/**
 * Shared three.js building blocks for the Exercise tab:
 * - palette: Pulse Run tokens read from CSS variables (fallbacks live only here),
 * - gait model: running dynamics (cadence, stride, GCT, VO, L/R balance) → pose over time,
 * - procedural low-poly mannequin + 2-bone leg IK,
 * - stage: renderer lifecycle (setAnimationLoop, visibility/offscreen pausing, resize, dispose).
 * Everything here is built once; per-frame code only mutates transforms.
 */
import * as THREE from 'three';
import type { FormZoneColor } from '../../../api';
import { THEMES, type ThemeName } from '../../../theme/tokens';

// ── Palette ──────────────────────────────────────────────────────────────────

export interface Palette {
  brand: string; neutral: string; good: string; warn: string; bad: string;
  text: string; surface: string; surface2: string; border: string; subtle: string;
}

/** Fallbacks from the static theme tokens when a CSS variable is absent. */
const FALLBACK: Record<ThemeName, Palette> = Object.fromEntries(
  (Object.keys(THEMES) as ThemeName[]).map((name) => {
    const t = THEMES[name];
    const palette: Palette = {
      brand: t.brand, neutral: t.dataNeutral, good: t.good, warn: t.warn, bad: t.bad,
      text: t.text, surface: t.surface, surface2: t.surface2, border: t.border, subtle: t.textSubtle,
    };
    return [name, palette];
  }),
) as Record<ThemeName, Palette>;

const CSS_VAR: Record<keyof Palette, string> = {
  brand: '--brand', neutral: '--data-neutral', good: '--good', warn: '--warn', bad: '--bad',
  text: '--text', surface: '--surface', surface2: '--surface-2', border: '--border', subtle: '--text-subtle',
};

/** Scene constants (lighting and the contact shadow, not theme colours); kept beside the fallbacks. */
const SCENE = { light: 0xffffff, ground: 0x444444, shadow: 0x000000 } as const;

/** Current token values from :root (opaque #hex / rgb() only, else the fallback). */
export function readPalette(theme: ThemeName): Palette {
  const cs = typeof document !== 'undefined' ? getComputedStyle(document.documentElement) : null;
  const out = { ...FALLBACK[theme] };
  if (!cs) return out;
  (Object.keys(CSS_VAR) as (keyof Palette)[]).forEach((k) => {
    const v = cs.getPropertyValue(CSS_VAR[k]).trim();
    if (/^#[0-9a-f]{3,8}$/i.test(v) || /^rgb\(/i.test(v)) out[k] = v;
  });
  return out;
}

/** Garmin form band → Pulse Run meaning color (purple/blue good, green average, orange fair, red poor). */
export function qualityColor(p: Palette, zone: FormZoneColor | null | undefined): string {
  switch (zone) {
    case 'purple': case 'blue': return p.good;
    case 'orange': return p.warn;
    case 'red': return p.bad;
    default: return p.neutral;
  }
}

/** HR vs the easy cap: within / near (≤ cap+5) / over. */
export function hrStatusColor(p: Palette, hr: number, cap: number): string {
  return hr <= cap ? p.good : hr <= cap + 5 ? p.warn : p.bad;
}

export const prefersReducedMotion = () =>
  typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches === true;

// ── Gait model ───────────────────────────────────────────────────────────────

export interface FormInput { cadence: number; strideCm: number; gctMs: number; voCm: number; balanceLeft: number }

export const DEFAULT_FORM: FormInput = { cadence: 170, strideCm: 70, gctMs: 270, voCm: 7, balanceLeft: 50 };

export interface Gait {
  cadence: number;
  /** Two steps (left + right), seconds. */
  cycle: number;
  /** Ground/belt speed, m/s = step length × step frequency. */
  speed: number;
  strideM: number;
  /** Fraction of the gait cycle each foot is on the ground [left, right]. */
  stance: [number, number];
  /** Ground distance each foot travels backwards while planted [left, right]. */
  reach: [number, number];
  /** Real pelvis rise (VO), m. Diagrams may exaggerate it; the body never does (legs must reach the ground). */
  bob: number;
  /** Pelvis height at mid-stance: HIP_LOW, or lower when a long ground contact would otherwise overstretch the leg. */
  low: number;
  strideScale: number;
}

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
const frac = (v: number) => v - Math.floor(v);
const smooth = (e0: number, e1: number, x: number) => {
  const t = clamp((x - e0) / (e1 - e0), 0, 1);
  return t * t * (3 - 2 * t);
};
const lerp = (a: number, b: number, t: number) => a + (b - a) * t;

export function deriveGait(f: FormInput): Gait {
  const cadence = clamp(f.cadence, 120, 220);
  const step = 60 / cadence;
  const strideM = clamp(f.strideCm / 100, 0.3, 1.6);
  const speed = strideM / step;
  // gct is per step; balance splits it between feet (left share = balance_left %).
  const gct = clamp(f.gctMs / 1000, 0.1, step * 0.85);
  const bl = clamp(f.balanceLeft, 35, 65) / 100;
  const tL = clamp(2 * gct * bl, 0.08, step * 0.9);
  const tR = clamp(2 * gct * (1 - bl), 0.08, step * 0.9);
  const cycle = 2 * step;
  const g: Gait = {
    cadence, cycle, speed, strideM,
    stance: [tL / cycle, tR / cycle],
    // Visual contact length capped so the 0.9 m mannequin leg can span it with a bent knee.
    reach: [Math.min(0.6, speed * tL), Math.min(0.6, speed * tR)],
    bob: clamp(f.voCm / 100, 0.01, 0.12),
    low: HIP_LOW,
    strideScale: strideM / 0.7,
  };
  // The pelvis at touchdown / toe-off sits `rise` above its low point; keep ≥ ~16° knee flexion there.
  const reachD = 2 * L1 * Math.cos(0.14);
  for (let i = 0; i < 2; i++) {
    const rise = (g.bob * (1 - Math.cos(2 * Math.PI * g.stance[i]))) / 2;
    for (const u of [0, 1]) {
      stanceFoot(g, i, u);
      g.low = Math.min(g.low, foot.ankleY + Math.sqrt(Math.max(0, reachD * reachD - foot.ankleX * foot.ankleX)) - rise);
    }
  }
  return g;
}

const L1 = 0.45; // thigh
const L2 = 0.45; // shin
/** Ball of the foot relative to the ankle with the foot flat. */
const BALL_X = 0.16;
const BALL_Y = -0.07;
/**
 * Pelvis height at mid-stance (lowest point of the bob): standing hip height (L1 + L2 + 0.07 ankle) minus a
 * ~5 cm dip, which gives ~30° stance knee flexion at mid-stance and ~20° at touchdown.
 */
export const HIP_LOW = 0.925;
/** Foot pitch (rad, negative = toes down) at touchdown (midfoot) and toe-off (heel up). */
const TD_PITCH = -0.18;
const TO_PITCH = -0.55;
/** Swing keyframes (fraction of swing): knee flexion peak, then hip flexion peak. */
const K1 = 0.3;
const K2 = 0.7;
/** Knee flexion while the thigh swings through to its flexion peak, rad (~55°). */
const KNEE_LATE = 0.95;

/** Pelvis height: lowest at mid-stance, highest at mid-flight of every step. */
export function hipYAt(g: Gait, t: number): number {
  const c = frac(t / g.cycle);
  const left = c < 0.5;
  const q = left ? c * 2 : c * 2 - 1;
  const sf = 2 * g.stance[left ? 0 : 1];
  return g.low + (g.bob * (1 - Math.cos(2 * Math.PI * (q - sf / 2)))) / 2;
}

export interface LegState { ballX: number; ankleX: number; ankleY: number; pitch: number; stance: boolean }
export interface Pose { hipY: number; legs: [LegState, LegState] }

export const createPose = (): Pose => ({
  hipY: HIP_LOW,
  legs: [
    { ballX: 0, ankleX: 0, ankleY: 0, pitch: 0, stance: false },
    { ballX: 0, ankleX: 0, ankleY: 0, pitch: 0, stance: false },
  ],
});

/** Mid-flight cycle phases [after left toe-off, after right toe-off] (the pelvis peaks). */
const flightPhase = (g: Gait, side: number) => (side === 0 ? (0.5 + g.stance[0]) / 2 : (1.5 + g.stance[1]) / 2);

/** Representative static time: mid-flight, left leg just pushed off, right leg reaching for touchdown. */
export const restTime = (g: Gait) => flightPhase(g, 0) * g.cycle;

/** The mid-flight time nearest to t (used when pausing, so the frozen frame is a representative pose). */
export function nearestRestTime(g: Gait, t: number): number {
  const base = Math.floor(t / g.cycle) * g.cycle;
  let best = base + flightPhase(g, 0) * g.cycle;
  for (let k = -1; k <= 1; k++) {
    for (let side = 0; side < 2; side++) {
      const c = base + (k + flightPhase(g, side)) * g.cycle;
      if (Math.abs(c - t) < Math.abs(best - t)) best = c;
    }
  }
  return best;
}

// Scratch (no per-frame allocation).
const foot = { ballX: 0, pitch: 0, ankleX: 0, ankleY: 0 };
const ik = { thigh: 0, knee: 0 };

/** Planted foot at stance progress u ∈ [0, 1]: midfoot contact, heel settles, heel lifts into toe-off. */
function stanceFoot(g: Gait, i: number, u: number) {
  const reach = g.reach[i];
  const td = reach * 0.45 + 0.05;
  foot.ballX = td - reach * u;
  foot.pitch = TD_PITCH * (1 - smooth(0, 0.22, u)) + TO_PITCH * smooth(0.62, 1, u);
  const cp = Math.cos(foot.pitch), sp = Math.sin(foot.pitch);
  foot.ankleX = foot.ballX - (BALL_X * cp - BALL_Y * sp);
  foot.ankleY = -(BALL_X * sp + BALL_Y * cp);
}

/** Sagittal two-bone IK, knee bending forward: thigh angle from vertical (+ = flexion) and knee flexion (rad). */
function legIK(dx: number, dy: number) {
  const D = clamp(Math.hypot(dx, dy), 0.08, L1 + L2 - 1e-3);
  const alpha = Math.acos(clamp((L1 * L1 + D * D - L2 * L2) / (2 * L1 * D), -1, 1));
  const beta = Math.acos(clamp((L1 * L1 + L2 * L2 - D * D) / (2 * L1 * L2), -1, 1));
  ik.thigh = Math.atan2(dx, -dy) + alpha;
  ik.knee = Math.PI - beta;
}

function hermite(w: number, x0: number, x1: number, v0: number, v1: number, m0: number, m1: number) {
  const h = x1 - x0, u = (w - x0) / h, u2 = u * u, u3 = u2 * u;
  return (2 * u3 - 3 * u2 + 1) * v0 + (u3 - 2 * u2 + u) * h * m0 + (-2 * u3 + 3 * u2) * v1 + (u3 - u2) * h * m1;
}

/** Swing curve through (0, a), (K1, b), (K2, c), (1, d); mb / mc = slopes at the inner keys (0 at a peak). */
function swingCurve(w: number, a: number, b: number, c: number, d: number, mb: number, mc: number) {
  if (w < K1) return hermite(w, 0, K1, a, b, (b - a) / K1, mb);
  if (w < K2) return hermite(w, K1, K2, b, c, mb, mc);
  return hermite(w, K2, 1, c, d, mc, (d - c) / (1 - K2));
}

/**
 * Pose at time t. Left touches down at cycle phase 0, right at 0.5. Stance: the planted foot moves backward at
 * belt speed and the leg follows by IK (knee ~20° at touchdown, ~30° mid-stance, hip extended ~10–15° at
 * toe-off). Swing: joint-angle keyframes joined to the stance angles at toe-off and touchdown — knee flexion
 * peaks ~90–110° early in swing, hip flexion peaks ~30–40° before the thigh retracts to touchdown.
 */
export function computePose(g: Gait, t: number, out: Pose): Pose {
  const c = frac(t / g.cycle);
  out.hipY = hipYAt(g, t);
  const kneePeak = clamp(1.6 + 0.25 * (g.strideScale - 1), 1.55, 1.9);
  const hipPeak = clamp(0.56 + 0.12 * (g.strideScale - 1), 0.52, 0.7);
  for (let i = 0; i < 2; i++) {
    const p = i === 0 ? c : frac(c + 0.5);
    const s = g.stance[i];
    const leg = out.legs[i];
    if (p < s) {
      stanceFoot(g, i, p / s);
      leg.ballX = foot.ballX;
      leg.pitch = foot.pitch;
      leg.ankleX = foot.ankleX;
      leg.ankleY = foot.ankleY;
      leg.stance = true;
      continue;
    }
    const w = (p - s) / (1 - s);
    // Joint angles where this swing starts (toe-off) and ends (next touchdown).
    stanceFoot(g, i, 1);
    legIK(foot.ankleX, foot.ankleY - hipYAt(g, t - (p - s) * g.cycle));
    const th0 = ik.thigh, k0 = ik.knee, off0 = TO_PITCH - (th0 - k0);
    stanceFoot(g, i, 0);
    legIK(foot.ankleX, foot.ankleY - hipYAt(g, t + (1 - p) * g.cycle));
    const th1 = ik.thigh, k1 = ik.knee, off1 = TD_PITCH - (th1 - k1);

    const thigh = swingCurve(w, th0, 0, hipPeak, th1, (hipPeak - th0) / K2, 0);
    const knee = swingCurve(w, k0, kneePeak, KNEE_LATE, k1, 0, (k1 - kneePeak) / (1 - K1));
    const shin = thigh - knee;
    // Foot follows the shin; the ankle angle blends from toe-off to touchdown.
    const pitch = shin + lerp(off0, off1, smooth(0, 1, w));
    const cp = Math.cos(pitch), sp = Math.sin(pitch);
    leg.ankleX = L1 * Math.sin(thigh) + L2 * Math.sin(shin);
    leg.ankleY = out.hipY - L1 * Math.cos(thigh) - L2 * Math.cos(shin);
    // A swinging foot never scuffs through the ground (only matters for very long contacts / low pelvis).
    const lowest = Math.min(leg.ankleY + BALL_X * sp + BALL_Y * cp, leg.ankleY + BALL_Y);
    if (lowest < 0) leg.ankleY -= lowest;
    leg.pitch = pitch;
    leg.ballX = leg.ankleX + BALL_X * cp - BALL_Y * sp;
    leg.stance = false;
  }
  return out;
}

// ── Mannequin ────────────────────────────────────────────────────────────────

export interface RigKit {
  head: THREE.BufferGeometry; neck: THREE.BufferGeometry; torso: THREE.BufferGeometry; pelvis: THREE.BufferGeometry;
  upperArm: THREE.BufferGeometry; forearm: THREE.BufferGeometry; thigh: THREE.BufferGeometry; shin: THREE.BufferGeometry;
  foot: THREE.BufferGeometry; shadow: THREE.BufferGeometry;
}

/** Shared low-poly body-part geometries, pivots at the joint (parts hang along −y). */
export function createRigKit(): RigKit {
  const torso = new THREE.CapsuleGeometry(0.125, 0.3, 2, 7);
  torso.scale(0.85, 1, 1.25);
  const pelvis = new THREE.CapsuleGeometry(0.1, 0.12, 2, 7);
  pelvis.rotateX(Math.PI / 2);
  pelvis.scale(0.95, 1, 1);
  const hang = (g: THREE.BufferGeometry, dy: number) => g.translate(0, dy, 0);
  const foot = new THREE.BoxGeometry(0.26, 0.07, 0.1);
  foot.translate(0.07, -0.035, 0);
  const shadow = new THREE.CircleGeometry(0.28, 18);
  shadow.rotateX(-Math.PI / 2);
  return {
    head: new THREE.IcosahedronGeometry(0.105, 1),
    neck: new THREE.CylinderGeometry(0.04, 0.045, 0.1, 6),
    torso,
    pelvis,
    upperArm: hang(new THREE.CapsuleGeometry(0.042, 0.2, 2, 6), -0.14),
    forearm: hang(new THREE.CapsuleGeometry(0.038, 0.19, 2, 6), -0.13),
    thigh: hang(new THREE.CapsuleGeometry(0.068, L1 - 0.1, 2, 7), -L1 / 2),
    shin: hang(new THREE.CapsuleGeometry(0.052, L2 - 0.08, 2, 7), -L2 / 2),
    foot,
    shadow,
  };
}

export interface RigMaterials {
  body: THREE.MeshStandardMaterial;
  leg: [THREE.MeshStandardMaterial, THREE.MeshStandardMaterial];
  foot: [THREE.MeshStandardMaterial, THREE.MeshStandardMaterial];
  shadow: THREE.MeshBasicMaterial;
}

export function createRigMaterials(opacity = 1): RigMaterials {
  const std = () => new THREE.MeshStandardMaterial({
    flatShading: true, roughness: 0.75, metalness: 0,
    transparent: opacity < 1, opacity, depthWrite: opacity >= 1,
  });
  return {
    body: std(),
    leg: [std(), std()],
    foot: [std(), std()],
    shadow: new THREE.MeshBasicMaterial({ color: SCENE.shadow, transparent: true, opacity: 0.18 * opacity, depthWrite: false }),
  };
}

/** Body = text color pulled toward the surface; legs + feet = `left` / `right`, or the body color when omitted. */
export function paintRig(m: RigMaterials, p: Palette, left?: string, right?: string) {
  m.body.color.set(p.text).lerp(new THREE.Color(p.surface), 0.3);
  const legs: [string | undefined, string | undefined] = [left, right];
  for (let i = 0; i < 2; i++) {
    const c = legs[i];
    if (c) m.leg[i].color.set(c);
    else m.leg[i].color.copy(m.body.color);
    m.foot[i].color.copy(m.leg[i].color);
  }
}

interface LegRig { hip: THREE.Group; knee: THREE.Group; ankle: THREE.Group }
interface ArmRig { shoulder: THREE.Group }

export interface Rig {
  root: THREE.Group;
  hips: THREE.Group;
  torso: THREE.Group;
  legs: [LegRig, LegRig];
  arms: [ArmRig, ArmRig];
  materials: RigMaterials;
  /** Thigh angles from the last applyPose [left, right]. */
  thigh: [number, number];
}

/** Runner faces +x; left side is −z, right side is +z. */
export function createRig(kit: RigKit, materials: RigMaterials): Rig {
  const mesh = (g: THREE.BufferGeometry, m: THREE.Material) => new THREE.Mesh(g, m);
  const root = new THREE.Group();
  const shadow = mesh(kit.shadow, materials.shadow);
  shadow.position.y = 0.003;
  shadow.scale.set(1.5, 1, 0.9);
  shadow.renderOrder = -1;
  root.add(shadow);

  const hips = new THREE.Group();
  hips.position.y = HIP_LOW;
  root.add(hips);
  const pelvis = mesh(kit.pelvis, materials.body);
  pelvis.position.y = 0.04;
  hips.add(pelvis);

  const torso = new THREE.Group();
  torso.position.y = 0.08;
  torso.rotation.z = -0.09; // ~5° forward lean
  hips.add(torso);
  const chest = mesh(kit.torso, materials.body);
  chest.position.y = 0.26;
  const neck = mesh(kit.neck, materials.body);
  neck.position.y = 0.56;
  const head = mesh(kit.head, materials.body);
  head.position.set(0.02, 0.67, 0);
  torso.add(chest, neck, head);

  const arms = [-1, 1].map((side) => {
    const shoulder = new THREE.Group();
    shoulder.position.set(0, 0.46, side * 0.2);
    shoulder.add(mesh(kit.upperArm, materials.body));
    const elbow = new THREE.Group();
    elbow.position.y = -0.28;
    elbow.rotation.z = 1.57; // ~90° elbow
    elbow.add(mesh(kit.forearm, materials.body));
    shoulder.add(elbow);
    torso.add(shoulder);
    return { shoulder };
  }) as [ArmRig, ArmRig];

  const legs = [-1, 1].map((side, i) => {
    const hip = new THREE.Group();
    hip.position.z = side * 0.095;
    hip.add(mesh(kit.thigh, materials.leg[i]));
    const knee = new THREE.Group();
    knee.position.y = -L1;
    knee.add(mesh(kit.shin, materials.leg[i]));
    const ankle = new THREE.Group();
    ankle.position.y = -L2;
    ankle.add(mesh(kit.foot, materials.foot[i]));
    knee.add(ankle);
    hip.add(knee);
    hips.add(hip);
    return { hip, knee, ankle };
  }) as [LegRig, LegRig];

  return { root, hips, torso, legs, arms, materials, thigh: [0, 0] };
}

/** Two-bone IK in the sagittal plane (knee bends forward), arms counter-swing, torso counter-rotates. */
export function applyPose(rig: Rig, pose: Pose) {
  rig.hips.position.y = pose.hipY;
  for (let i = 0; i < 2; i++) {
    const st = pose.legs[i];
    legIK(st.ankleX, st.ankleY - pose.hipY);
    const leg = rig.legs[i];
    leg.hip.rotation.z = ik.thigh;
    leg.knee.rotation.z = -ik.knee;
    leg.ankle.rotation.z = st.pitch - (ik.thigh - ik.knee);
    rig.thigh[i] = ik.thigh;
  }
  const twist = rig.thigh[1] - rig.thigh[0];
  rig.hips.rotation.y = 0.06 * twist;
  rig.torso.rotation.y = -0.18 * twist;
  // Each arm swings opposite its own leg, about a slightly forward-held centre.
  for (let i = 0; i < 2; i++) rig.arms[i].shoulder.rotation.z = -0.75 * (rig.thigh[i] - 0.17);
}

// ── Disposal ─────────────────────────────────────────────────────────────────

/** Dispose every geometry, material and texture below `root` (each once). */
export function disposeObject(root: THREE.Object3D) {
  const geos = new Set<THREE.BufferGeometry>();
  const mats = new Set<THREE.Material>();
  root.traverse((o) => {
    const m = o as THREE.Mesh;
    if (m.geometry) geos.add(m.geometry);
    if (m.material) (Array.isArray(m.material) ? m.material : [m.material]).forEach((x) => mats.add(x));
  });
  geos.forEach((g) => g.dispose());
  mats.forEach((mat) => {
    Object.values(mat).forEach((v) => { if (v instanceof THREE.Texture) v.dispose(); });
    mat.dispose();
  });
}

/** Horizontal alpha fade (opaque middle, transparent ends) as a procedural alphaMap. */
export function fadeTexture(fadeFrac = 0.18): THREE.DataTexture {
  const w = 64;
  const data = new Uint8Array(w * 4);
  for (let i = 0; i < w; i++) {
    const u = i / (w - 1);
    const a = Math.round(255 * smooth(0, fadeFrac, u) * smooth(0, fadeFrac, 1 - u));
    data.set([a, a, a, 255], i * 4);
  }
  const tex = new THREE.DataTexture(data, w, 1, THREE.RGBAFormat);
  tex.magFilter = THREE.LinearFilter;
  tex.minFilter = THREE.LinearFilter;
  tex.needsUpdate = true;
  return tex;
}

// ── Stage ────────────────────────────────────────────────────────────────────

export interface Stage {
  renderer: THREE.WebGLRenderer;
  scene: THREE.Scene;
  camera: THREE.PerspectiveCamera;
  /** Run the loop continuously (playing) or only on demand. */
  setContinuous(on: boolean): void;
  /** Render at least one more frame (keeps going while onFrame reports busy). */
  invalidate(): void;
  dispose(): void;
}

export interface StageOptions {
  fov: number;
  /** Advance the scene; return true while something still animates without play (e.g. a camera move). */
  onFrame(dt: number): boolean;
  /** Called synchronously during createStage too, so it receives the camera rather than the stage. */
  onResize(width: number, height: number, camera: THREE.PerspectiveCamera): void;
}

/**
 * Renderer + loop policy: renderer.setAnimationLoop drives frames; the loop is detached (null) when the
 * document is hidden, the host is offscreen, or nothing needs to move. Returns null when WebGL is unavailable.
 */
export function createStage(host: HTMLElement, opts: StageOptions): Stage | null {
  let renderer: THREE.WebGLRenderer;
  try {
    renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
  } catch {
    return null;
  }
  renderer.setClearColor(SCENE.shadow, 0); // fully transparent: the card surface shows through
  renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
  const canvas = renderer.domElement;
  canvas.style.display = 'block';
  canvas.style.width = '100%';
  canvas.style.height = '100%';
  canvas.setAttribute('aria-hidden', 'true');
  host.appendChild(canvas);

  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(opts.fov, 1, 0.1, 100);

  let continuous = false;
  let pending = true;
  let running = false;
  let onScreen = true;
  let docVisible = !document.hidden;
  let last = 0;

  const stop = () => {
    renderer.setAnimationLoop(null);
    running = false;
  };
  const loop = (time: number) => {
    const dt = last ? Math.min(0.1, (time - last) / 1000) : 0;
    last = time;
    pending = false;
    const busy = opts.onFrame(dt);
    renderer.render(scene, camera);
    if (!continuous && !busy && !pending) stop();
  };
  const sync = () => {
    const active = docVisible && onScreen;
    if (active && (continuous || pending) && !running) {
      running = true;
      last = 0;
      renderer.setAnimationLoop(loop);
    } else if (!active && running) {
      stop();
    }
  };

  const resize = () => {
    const w = Math.max(1, host.clientWidth);
    const h = Math.max(1, host.clientHeight);
    renderer.setSize(w, h, false);
    camera.aspect = w / h;
    opts.onResize(w, h, camera);
    camera.updateProjectionMatrix();
    pending = true;
    sync();
  };
  const ro = new ResizeObserver(resize);
  ro.observe(host);
  const io = new IntersectionObserver((entries) => {
    onScreen = entries[entries.length - 1].isIntersecting;
    sync();
  });
  io.observe(host);
  const onVisibility = () => {
    docVisible = !document.hidden;
    sync();
  };
  document.addEventListener('visibilitychange', onVisibility);
  resize();

  return {
    renderer, scene, camera,
    setContinuous(on) {
      continuous = on;
      pending = true;
      sync();
    },
    invalidate() {
      pending = true;
      sync();
    },
    dispose() {
      stop();
      ro.disconnect();
      io.disconnect();
      document.removeEventListener('visibilitychange', onVisibility);
      disposeObject(scene);
      renderer.dispose();
      renderer.forceContextLoss();
      canvas.remove();
    },
  };
}

/** Hemisphere + key directional light, shared setup. */
export function addLights(scene: THREE.Scene) {
  const hemi = new THREE.HemisphereLight(SCENE.light, SCENE.ground, 2.2);
  const key = new THREE.DirectionalLight(SCENE.light, 2.2);
  key.position.set(2, 4, 3);
  scene.add(hemi, key);
}

export { clamp, frac, smooth, lerp };
