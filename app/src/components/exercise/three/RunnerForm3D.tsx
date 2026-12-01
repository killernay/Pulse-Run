import { useEffect, useRef, useState } from 'react';
import { Pause, Play } from 'lucide-react';
import * as THREE from 'three';
import type { ExerciseDashboard, FormZoneMetric, RunForm } from '../../../api';
import type { ThemeName } from '../../../theme/tokens';
import { fmtBalance, longerStanceSide, referenceForm, sideText, zoneOf, type FormFocus } from '../../../lib/formReview';
import { useTranslation } from 'react-i18next';
import { vars } from '../shared';
import {
  DEFAULT_FORM, FormInput, Gait, Palette, Pose, Rig,
  addLights, applyPose, clamp, computePose, createPose, createRig, createRigKit, createRigMaterials,
  createStage, deriveGait, fadeTexture, frac, hipYAt, nearestRestTime, paintRig, prefersReducedMotion, qualityColor, readPalette, restTime, smooth, Stage,
} from './runnerRig';

type FormZones = ExerciseDashboard['form_zones'];
type View = 'side' | 'rear' | 'oblique';
type GhostMode = 'none' | 'prev' | 'ref';

export interface RunnerForm3DProps {
  form: RunForm;
  /** Previous chest-strap run to race as a ghost, with its display date. */
  ghost: { form: RunForm; dateLabel: string } | null;
  zones: FormZones;
  theme: ThemeName;
  /** Review row being hovered/focused/pinned: what to highlight in the scene. */
  focus: FormFocus | null;
}

const VO_SCALE = 3;
const SPEEDS = [0.25, 0.5, 1] as const;
const VIEWS: { key: View }[] = [
  { key: 'side' },
  { key: 'rear' },
  { key: 'oblique' },
];

// World layout (m). Runner faces +x on a treadmill: the belt moves toward −x.
const MAIN_Z = 0;
const GHOST_Z = -1.15;
const LANE_W = 1.0;
const TRACK_X0 = -3.6;
const TRACK_X1 = 2.2;
const TRAIL_N = 240;
const RING_POOL = 8;
const RING_LIFE = 0.45;
const FOOT_Z = 0.095;
const TRAIL_HALF = 0.012;
const TRAIL_HALF_FOCUS = 0.024;
const MARKER_W = 0.008;

const PRESETS: Record<View, { pos: THREE.Vector3; target: THREE.Vector3 }> = {
  side: { pos: new THREE.Vector3(-0.8, 1.15, 4.1), target: new THREE.Vector3(-0.8, 0.9, -0.3) },
  rear: { pos: new THREE.Vector3(-3.6, 1.35, -0.4), target: new THREE.Vector3(0.2, 0.82, -0.45) },
  oblique: { pos: new THREE.Vector3(1.9, 1.9, 3.4), target: new THREE.Vector3(-0.7, 0.85, -0.4) },
};

interface Resolved extends FormInput { vr: number; estimated: boolean }

function resolveForm(f: RunForm): Resolved {
  const r: FormInput = {
    cadence: f.cadence ?? DEFAULT_FORM.cadence,
    strideCm: f.stride_cm ?? DEFAULT_FORM.strideCm,
    gctMs: f.gct_ms ?? DEFAULT_FORM.gctMs,
    voCm: f.vo_cm ?? DEFAULT_FORM.voCm,
    balanceLeft: f.balance_left ?? DEFAULT_FORM.balanceLeft,
  };
  const estimated = [f.cadence, f.stride_cm, f.gct_ms, f.vo_cm, f.balance_left].some((v) => v == null);
  return { ...r, vr: f.vr_pct ?? (r.voCm / r.strideCm) * 100, estimated };
}

/**
 * Hip-trail height: the pelvis path with its rise exaggerated VO_SCALE× from the mid-stance low point. Only the
 * trail is exaggerated; the mannequin moves with the real VO so its knees stay realistic.
 */
const waveY = (g: Gait, hipY: number) => g.low + (hipY - g.low) * VO_SCALE;

/** Copy of `src` scaled about its own bounding-box centre: an inverted-hull outline shell. */
function hullGeometry(src: THREE.BufferGeometry, sx: number, sy: number, sz: number): THREE.BufferGeometry {
  const g = src.clone();
  g.computeBoundingBox();
  const c = g.boundingBox!.getCenter(new THREE.Vector3());
  g.translate(-c.x, -c.y, -c.z);
  g.scale(sx, sy, sz);
  g.translate(c.x, c.y, c.z);
  return g;
}

// ── Hip trajectory trail (ring buffer → ribbon) ──────────────────────────────

class Trail {
  readonly mesh: THREE.Mesh;
  readonly dot: THREE.Mesh;
  half = TRAIL_HALF;
  private readonly ys = new Float32Array(TRAIL_N);
  private readonly ds = new Float32Array(TRAIL_N);
  private readonly pos: Float32Array;
  private readonly attr: THREE.BufferAttribute;
  private head = 0;
  private lastD = 0;
  private spacing = 0.01;

  constructor(readonly material: THREE.MeshBasicMaterial, dotGeo: THREE.BufferGeometry, private readonly z: number) {
    this.pos = new Float32Array(TRAIL_N * 2 * 3);
    this.attr = new THREE.BufferAttribute(this.pos, 3);
    this.attr.setUsage(THREE.DynamicDrawUsage);
    const index: number[] = [];
    for (let i = 0; i < TRAIL_N - 1; i++) {
      const a = i * 2;
      index.push(a, a + 1, a + 2, a + 1, a + 3, a + 2);
    }
    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', this.attr);
    geo.setIndex(index);
    this.mesh = new THREE.Mesh(geo, material);
    this.mesh.frustumCulled = false;
    this.mesh.renderOrder = 10;
    this.dot = new THREE.Mesh(dotGeo, material);
    this.dot.renderOrder = 11;
    this.dot.position.z = z;
  }

  /** Window = last 4 steps (2 strides); history is refilled analytically from the gait. */
  reset(g: Gait, t: number, belt: number) {
    const window = 4 * g.strideM;
    this.spacing = window / (TRAIL_N - 1);
    for (let i = 0; i < TRAIL_N; i++) {
      const back = (window * (TRAIL_N - 1 - i)) / (TRAIL_N - 1);
      this.ds[i] = belt - back;
      this.ys[i] = waveY(g, hipYAt(g, t - back / g.speed));
    }
    this.head = 0;
    this.lastD = this.ds[TRAIL_N - 1];
  }

  update(g: Gait, t: number, belt: number, hipY: number) {
    for (let k = 0; belt - this.lastD >= this.spacing && k < TRAIL_N; k++) {
      this.lastD += this.spacing;
      this.ds[this.head] = this.lastD;
      this.ys[this.head] = waveY(g, hipYAt(g, t - (belt - this.lastD) / g.speed));
      this.head = (this.head + 1) % TRAIL_N;
    }
    const half = this.half;
    const p = this.pos;
    for (let j = 0; j < TRAIL_N; j++) {
      const idx = (this.head + j) % TRAIL_N;
      const last = j === TRAIL_N - 1;
      const x = last ? 0 : this.ds[idx] - belt;
      const y = last ? hipY : this.ys[idx];
      const o = j * 6;
      p[o] = x; p[o + 1] = y + half; p[o + 2] = this.z;
      p[o + 3] = x; p[o + 4] = y - half; p[o + 5] = this.z;
    }
    this.attr.needsUpdate = true;
    this.dot.position.y = hipY;
  }
}

// ── Moving belt marks (show the ground passing under the planted foot) ───────

class BeltTicks {
  readonly group = new THREE.Group();
  private readonly ticks: THREE.Mesh[] = [];
  private readonly gap = 0.5;

  constructor(geo: THREE.BufferGeometry, readonly material: THREE.MeshBasicMaterial, z: number) {
    const n = Math.ceil((TRACK_X1 - TRACK_X0) / this.gap);
    for (let i = 0; i < n; i++) {
      const m = new THREE.Mesh(geo, material);
      m.position.set(0, 0.004, z);
      this.ticks.push(m);
      this.group.add(m);
    }
  }

  update(belt: number) {
    const range = TRACK_X1 - TRACK_X0;
    for (let i = 0; i < this.ticks.length; i++) {
      let x = (i * this.gap - belt) % range;
      if (x < 0) x += range;
      const t = this.ticks[i];
      t.position.x = TRACK_X0 + x;
      t.scale.z = clamp(Math.min(x, range - x) / 0.8, 0, 1);
    }
  }
}

// ── HTML labels anchored to projected scene points ───────────────────────────

/** Overlay elements the controller positions every frame (React owns their content). */
interface Overlay { vo: HTMLElement; wave: HTMLElement; footL: HTMLElement; footR: HTMLElement; ghost: HTMLElement }
const OVERLAY_KEYS = ['vo', 'wave', 'footL', 'footR', 'ghost'] as const;

// ── Scene controller ─────────────────────────────────────────────────────────

interface Controller {
  setParams(main: Resolved, ghost: Resolved | null, longSide: number): void;
  setColors(p: Palette, ringColor: string): void;
  setPlaying(on: boolean): void;
  setSpeed(s: number): void;
  setView(v: View): void;
  /** Highlight what a review row refers to; `color` = that metric's status color (outlines). */
  setFocus(f: FormFocus | null, color: string): void;
  dispose(): void;
}

function createController(host: HTMLElement, reduced: boolean, overlay: Overlay): Controller | null {
  const tmpPos = new THREE.Vector3();
  const tmpTarget = new THREE.Vector3();
  const camPos = new THREE.Vector3();
  const camTarget = new THREE.Vector3();
  const proj = new THREE.Vector3();
  let view: View = 'side';
  let viewScale = 1;
  let snapCamera = true;
  let width = 1;
  let height = 1;

  let playing = false;
  let speedMul = 0.5;
  let simTime = 0;
  const belt = [0, 0];
  let gMain = deriveGait(DEFAULT_FORM);
  let gGhost: Gait | null = null;
  let longSide = -1;
  let pal: Palette | null = null;
  let focus: FormFocus | null = null;
  const poseMain: Pose = createPose();
  const poseGhost: Pose = createPose();
  const prevStance = [false, false];
  // Hip-wave peak cycle phases [left, right] and the marker pair (older, newer peak) in world x.
  const peakPhase = [0, 0];
  const peakX = [0, 0];
  let peaksOk = false;
  // Ghost lane label width (it is right-aligned to its anchor), measured when its text changes.
  let ghostLabelW = 0;
  // Last written label positions (x, y, shown) to skip redundant DOM writes.
  const labelPos = new Float32Array(OVERLAY_KEYS.length * 3).fill(NaN);

  const desired = (out: THREE.Vector3, which: 'pos' | 'target') => {
    const p = PRESETS[view];
    if (which === 'target') return out.copy(p.target);
    return out.copy(p.pos).sub(p.target).multiplyScalar(viewScale).add(p.target);
  };

  const stage: Stage | null = createStage(host, {
    fov: 34,
    onResize(w, h) {
      width = w;
      height = h;
      viewScale = clamp(2.1 / (w / h), 1, 2.3);
      snapCamera = true;
    },
    onFrame(dt) {
      const sdt = playing ? dt * speedMul : 0;
      simTime += sdt;
      belt[0] += gMain.speed * sdt;
      if (gGhost) belt[1] += gGhost.speed * sdt;
      step(sdt);
      desired(tmpPos, 'pos');
      desired(tmpTarget, 'target');
      const f = snapCamera || reduced ? 1 : 1 - Math.exp(-dt * 4.5);
      snapCamera = false;
      camPos.lerp(tmpPos, f);
      camTarget.lerp(tmpTarget, f);
      stage!.camera.position.copy(camPos);
      stage!.camera.lookAt(camTarget);
      stage!.camera.updateMatrixWorld();
      placeLabels();
      return camPos.distanceToSquared(tmpPos) > 1e-5 || camTarget.distanceToSquared(tmpTarget) > 1e-5;
    },
  });
  if (!stage) return null;
  const { scene, camera } = stage;
  addLights(scene);

  // Track: both lanes on one faded strip, static lane borders, moving belt marks per lane.
  const fade = fadeTexture(0.16);
  const trackMat = new THREE.MeshStandardMaterial({ roughness: 1, metalness: 0, transparent: true, alphaMap: fade, depthWrite: false });
  const trackGeo = new THREE.PlaneGeometry(TRACK_X1 - TRACK_X0, MAIN_Z - GHOST_Z + LANE_W + 0.1);
  trackGeo.rotateX(-Math.PI / 2);
  const track = new THREE.Mesh(trackGeo, trackMat);
  track.position.set((TRACK_X0 + TRACK_X1) / 2, 0, (MAIN_Z + GHOST_Z) / 2);
  scene.add(track);

  const lineMat = new THREE.MeshBasicMaterial({ transparent: true, alphaMap: fade, depthWrite: false });
  const lineGeo = new THREE.PlaneGeometry(TRACK_X1 - TRACK_X0, 0.025);
  lineGeo.rotateX(-Math.PI / 2);
  [MAIN_Z + LANE_W / 2, (MAIN_Z + GHOST_Z) / 2, GHOST_Z - LANE_W / 2].forEach((z) => {
    const l = new THREE.Mesh(lineGeo, lineMat);
    l.position.set((TRACK_X0 + TRACK_X1) / 2, 0.003, z);
    scene.add(l);
  });

  const tickGeo = new THREE.PlaneGeometry(0.035, LANE_W * 0.86);
  tickGeo.rotateX(-Math.PI / 2);
  const ticksMain = new BeltTicks(tickGeo, new THREE.MeshBasicMaterial({ transparent: true, opacity: 0.55, depthWrite: false }), MAIN_Z);
  const ticksGhost = new BeltTicks(tickGeo, new THREE.MeshBasicMaterial({ transparent: true, opacity: 0.3, depthWrite: false }), GHOST_Z);
  scene.add(ticksMain.group, ticksGhost.group);

  // Runners.
  const kit = createRigKit();
  const main: Rig = createRig(kit, createRigMaterials(1));
  main.root.position.z = MAIN_Z;
  const ghost: Rig = createRig(kit, createRigMaterials(0.35));
  ghost.root.position.z = GHOST_Z;
  scene.add(main.root, ghost.root);

  // Leg outlines (inverted hulls) for the cadence / balance highlights, one material per leg so each can pulse.
  const hulls = { thigh: hullGeometry(kit.thigh, 1.5, 1.08, 1.5), shin: hullGeometry(kit.shin, 1.6, 1.08, 1.6), foot: hullGeometry(kit.foot, 1.22, 1.8, 1.6) };
  const outlineMat = [0, 1].map(() => new THREE.MeshBasicMaterial({ side: THREE.BackSide, transparent: true, depthWrite: false }));
  const outlines = main.legs.map((leg, i) => {
    const mk = (g: THREE.BufferGeometry, parent: THREE.Group) => {
      const m = new THREE.Mesh(g, outlineMat[i]);
      m.visible = false;
      parent.add(m);
      return m;
    };
    return { thigh: mk(hulls.thigh, leg.hip), shin: mk(hulls.shin, leg.knee), foot: mk(hulls.foot, leg.ankle) };
  });

  // Hip trails + VO reference lines (lowest / highest pelvis height of the main runner).
  const dotGeo = new THREE.SphereGeometry(0.035, 10, 8);
  const trailMat = () => new THREE.MeshBasicMaterial({ side: THREE.DoubleSide, transparent: true, depthTest: false, depthWrite: false });
  const trailMain = new Trail(trailMat(), dotGeo, MAIN_Z + 0.02);
  const trailGhost = new Trail(trailMat(), dotGeo, GHOST_Z + 0.02);
  trailGhost.material.opacity = 0.75;
  scene.add(trailMain.mesh, trailMain.dot, trailGhost.mesh, trailGhost.dot);

  const refGeo = new THREE.BoxGeometry(1, 1, 1);
  const refMat = new THREE.MeshBasicMaterial({ transparent: true, opacity: 0.45, depthTest: false, depthWrite: false });
  const bar = (mat: THREE.Material) => {
    const m = new THREE.Mesh(refGeo, mat);
    m.renderOrder = 9;
    scene.add(m);
    return m;
  };
  const refLines = [bar(refMat), bar(refMat)];

  // Wave markers: amplitude (VO) bracket at the newer peak, wavelength (step) bracket between two peaks.
  const ampMat = new THREE.MeshBasicMaterial({ transparent: true, depthTest: false, depthWrite: false });
  const waveMat = new THREE.MeshBasicMaterial({ transparent: true, depthTest: false, depthWrite: false });
  const amp = { line: bar(ampMat), a: bar(ampMat), b: bar(ampMat) };
  const wave = { line: bar(waveMat), a: bar(waveMat), b: bar(waveMat) };
  const markers = [amp.line, amp.a, amp.b, wave.line, wave.a, wave.b];

  // Foot-strike rings (pooled) + contact rings shown for the whole stance in GCT focus.
  const ringGeo = new THREE.RingGeometry(0.07, 0.1, 24);
  ringGeo.rotateX(-Math.PI / 2);
  const rings = Array.from({ length: RING_POOL }, () => {
    const mesh = new THREE.Mesh(ringGeo, new THREE.MeshBasicMaterial({ transparent: true, depthWrite: false, side: THREE.DoubleSide }));
    mesh.visible = false;
    mesh.position.y = 0.006;
    scene.add(mesh);
    return { mesh, mat: mesh.material as THREE.MeshBasicMaterial, age: RING_LIFE };
  });
  let ringCursor = 0;
  const contactMat = new THREE.MeshBasicMaterial({ transparent: true, opacity: 0.95, depthWrite: false, side: THREE.DoubleSide });
  const contact = [0, 1].map((i) => {
    const m = new THREE.Mesh(ringGeo, contactMat);
    m.visible = false;
    m.position.set(0, 0.007, MAIN_Z + (i === 0 ? -FOOT_Z : FOOT_Z));
    m.scale.setScalar(2);
    scene.add(m);
    return m;
  });

  function syncGhostVisibility() {
    const on = gGhost != null;
    ghost.root.visible = on;
    trailGhost.mesh.visible = on;
    trailGhost.dot.visible = on;
    ticksGhost.group.visible = on;
  }

  function resetHistory() {
    trailMain.reset(gMain, simTime, belt[0]);
    if (gGhost) trailGhost.reset(gGhost, simTime, belt[1]);
    computePose(gMain, simTime, poseMain);
    prevStance[0] = poseMain.legs[0].stance;
    prevStance[1] = poseMain.legs[1].stance;
    const window = 4 * gMain.strideM;
    refLines.forEach((m, i) => {
      m.scale.set(window + 0.15, 0.006, 0.006);
      m.position.set(-window / 2 + 0.075, gMain.low + i * gMain.bob * VO_SCALE, MAIN_Z + 0.02);
    });
    // Pelvis peaks at mid-flight of each step: cycle phase (0.5 + stance) / 2 for the left step, +0.5 for the right.
    peakPhase[0] = (0.5 + gMain.stance[0]) / 2;
    peakPhase[1] = (1.5 + gMain.stance[1]) / 2;
  }

  /** Two consecutive past peaks with the older one ≥ 1.5 steps behind the runner (slides with the trail). */
  function findPeaks() {
    const g = gMain;
    const t = simTime;
    const xMax = -1.5 * g.strideM;
    const n = Math.floor(t / g.cycle);
    let newer = NaN;
    peaksOk = false;
    for (let k = n; k >= n - 3 && !peaksOk; k--) {
      for (let j = 1; j >= 0; j--) {
        const tp = (k + peakPhase[j]) * g.cycle;
        if (tp > t) continue;
        const x = -g.speed * (t - tp);
        if (x <= xMax) {
          if (!Number.isNaN(newer)) {
            peakX[0] = x;
            peakX[1] = newer;
            peaksOk = true;
          }
          break;
        }
        newer = x;
      }
    }
  }

  function placeMarkers() {
    findPeaks();
    const show = peaksOk;
    for (const m of markers) m.visible = show;
    if (!show) return;
    const z = MAIN_Z + 0.02;
    const amplitude = gMain.bob * VO_SCALE;
    const low = gMain.low;
    const top = low + amplitude;
    const x1 = peakX[0], x2 = peakX[1];
    // Amplitude: vertical bar from the low line to the peak, with end caps.
    amp.line.scale.set(MARKER_W, amplitude, MARKER_W);
    amp.line.position.set(x2, low + amplitude / 2, z);
    amp.a.scale.set(0.08, MARKER_W, MARKER_W);
    amp.a.position.set(x2, low, z);
    amp.b.scale.set(0.08, MARKER_W, MARKER_W);
    amp.b.position.set(x2, top, z);
    // Wavelength: horizontal bar above the peaks, peak to peak, with end caps.
    const yw = top + 0.07;
    wave.line.scale.set(x2 - x1, MARKER_W, MARKER_W);
    wave.line.position.set((x1 + x2) / 2, yw, z);
    wave.a.scale.set(MARKER_W, 0.06, MARKER_W);
    wave.a.position.set(x1, yw, z);
    wave.b.scale.set(MARKER_W, 0.06, MARKER_W);
    wave.b.position.set(x2, yw, z);
  }

  /** Project a world point; writes screen px into proj.x / proj.y and returns whether it is in front of the camera. */
  function toScreen(x: number, y: number, z: number): boolean {
    proj.set(x, y, z).project(camera);
    const ok = proj.z > -1 && proj.z < 1;
    proj.x = ((proj.x + 1) / 2) * width;
    proj.y = ((1 - proj.y) / 2) * height;
    return ok;
  }

  function writeLabel(slot: number, el: HTMLElement, visible: boolean, x: number, y: number) {
    const o = slot * 3;
    // Anchors outside the stage would leave a clipped pill at the edge: hide them.
    const shown = visible && x >= 0 && x <= width && y >= 0 && y <= height;
    const s = shown ? 1 : 0;
    if (labelPos[o + 2] !== s) {
      labelPos[o + 2] = s;
      el.style.visibility = shown ? 'visible' : 'hidden';
    }
    if (!shown || (Math.abs(labelPos[o] - x) < 0.25 && Math.abs(labelPos[o + 1] - y) < 0.25)) return;
    labelPos[o] = x;
    labelPos[o + 1] = y;
    el.style.transform = `translate3d(${x.toFixed(1)}px, ${y.toFixed(1)}px, 0)`;
  }

  function placeLabels() {
    const z = MAIN_Z + 0.02;
    const top = gMain.low + gMain.bob * VO_SCALE;
    // Wave labels hide when the trail is seen edge-on (rear view).
    let waveShown = false;
    let wx = 0, wy = 0;
    if (peaksOk && toScreen(peakX[0], top + 0.07, z)) {
      const sx = proj.x;
      if (toScreen(peakX[1], top + 0.07, z)) {
        waveShown = Math.abs(proj.x - sx) > 36;
        wx = (proj.x + sx) / 2;
        wy = proj.y;
      }
    }
    writeLabel(1, overlay.wave, waveShown, wx, wy);
    const voShown = waveShown && toScreen(peakX[1] + 0.06, (gMain.low + top) / 2, z);
    writeLabel(0, overlay.vo, voShown, proj.x, proj.y);
    for (let i = 0; i < 2; i++) {
      // Anchor under the sole (ankle minus foot height), so a swinging foot's label follows the foot.
      const leg = poseMain.legs[i];
      const shown = toScreen(leg.ankleX, Math.max(0, leg.ankleY - 0.07), MAIN_Z + (i === 0 ? -FOOT_Z : FOOT_Z));
      writeLabel(2 + i, i === 0 ? overlay.footL : overlay.footR, shown, proj.x, proj.y);
    }
    const ghostShown = gGhost != null && toScreen(-4 * gGhost.strideM, gGhost.low + gGhost.bob * VO_SCALE + 0.12, GHOST_Z);
    writeLabel(4, overlay.ghost, ghostShown, Math.max(proj.x, ghostLabelW + 6), proj.y);
  }

  function step(sdt: number) {
    computePose(gMain, simTime, poseMain);
    applyPose(main, poseMain);
    trailMain.update(gMain, simTime, belt[0], waveY(gMain, poseMain.hipY));
    ticksMain.update(belt[0]);
    for (let i = 0; i < 2; i++) {
      const st = poseMain.legs[i].stance;
      if (st && !prevStance[i] && sdt > 0) {
        const r = rings[ringCursor];
        ringCursor = (ringCursor + 1) % RING_POOL;
        r.age = 0;
        r.mesh.visible = true;
        r.mesh.position.x = poseMain.legs[i].ballX;
        r.mesh.position.z = MAIN_Z + (i === 0 ? -FOOT_Z : FOOT_Z);
      }
      prevStance[i] = st;
      const c = contact[i];
      c.visible = focus === 'gct' && st;
      c.position.x = poseMain.legs[i].ballX;
    }
    for (const r of rings) {
      if (r.age >= RING_LIFE) continue;
      r.age += sdt;
      r.mesh.position.x -= gMain.speed * sdt;
      const a = Math.min(1, r.age / RING_LIFE);
      r.mesh.scale.setScalar(1 + 2.2 * a);
      r.mat.opacity = 0.9 * (1 - a);
      if (a >= 1) r.mesh.visible = false;
    }
    if (focus === 'cadence') {
      // Each leg's outline flashes at its own touchdown (left at cycle phase 0, right at 0.5).
      const c = frac(simTime / gMain.cycle);
      for (let i = 0; i < 2; i++) {
        const since = frac(c - i * 0.5) * gMain.cycle;
        outlineMat[i].opacity = reduced || !playing ? 0.9 : 0.3 + 0.7 * (1 - smooth(0, 0.6 * (gMain.cycle / 2), since));
      }
    }
    placeMarkers();
    if (gGhost && ghost.root.visible) {
      computePose(gGhost, simTime, poseGhost);
      applyPose(ghost, poseGhost);
      trailGhost.update(gGhost, simTime, belt[1], waveY(gGhost, poseGhost.hipY));
      ticksGhost.update(belt[1]);
    }
  }

  /** Legs share the body color; only the foot that stays down longer gets the --warn tint (it means something). */
  function paintMain(p: Palette) {
    paintRig(main.materials, p);
    if (longSide >= 0) main.materials.foot[longSide].color.set(p.warn);
  }

  function applyFocus() {
    const trailFocus = focus === 'vo' || focus === 'vr' || focus === 'stride';
    trailMain.half = trailFocus ? TRAIL_HALF_FOCUS : TRAIL_HALF;
    ampMat.opacity = focus === 'vo' || focus === 'vr' ? 1 : 0.4;
    waveMat.opacity = focus === 'stride' || focus === 'vr' ? 1 : 0.4;
    for (let i = 0; i < 2; i++) {
      const o = outlines[i];
      const legs = focus === 'cadence';
      // Balance: outline the longer-stance foot, or both feet when even.
      const foot = legs || (focus === 'balance' && (longSide < 0 || longSide === i));
      o.thigh.visible = legs;
      o.shin.visible = legs;
      o.foot.visible = foot;
      outlineMat[i].opacity = 0.9;
    }
  }

  syncGhostVisibility();
  resetHistory();
  applyFocus();

  return {
    setParams(m, g, side) {
      gMain = deriveGait(m);
      gGhost = g ? deriveGait(g) : null;
      longSide = side;
      ghostLabelW = overlay.ghost.offsetWidth;
      if (pal) paintMain(pal);
      if (!playing) simTime = restTime(gMain);
      syncGhostVisibility();
      resetHistory();
      applyFocus();
      stage.invalidate();
    },
    setColors(p, ringColor) {
      pal = p;
      paintMain(p);
      paintRig(ghost.materials, p, p.neutral, p.neutral);
      ghost.materials.body.color.set(p.neutral);
      trackMat.color.set(p.surface2);
      lineMat.color.set(p.border);
      ticksMain.material.color.set(p.subtle);
      ticksGhost.material.color.set(p.subtle);
      trailMain.material.color.set(p.brand);
      trailGhost.material.color.set(p.neutral);
      refMat.color.set(p.neutral);
      ampMat.color.set(p.text);
      waveMat.color.set(p.text);
      rings.forEach((r) => r.mat.color.set(ringColor));
      contactMat.color.set(ringColor);
      stage.invalidate();
    },
    setPlaying(on) {
      playing = on;
      if (!on) {
        // Freeze on a representative mid-flight frame, never a random mid-squat instant.
        simTime = nearestRestTime(gMain, simTime);
        for (const r of rings) {
          r.age = RING_LIFE;
          r.mesh.visible = false;
        }
        resetHistory();
      }
      stage.setContinuous(on);
    },
    setSpeed(s) {
      speedMul = s;
    },
    setView(v) {
      view = v;
      stage.invalidate();
    },
    setFocus(f, color) {
      focus = f;
      outlineMat.forEach((mat) => mat.color.set(color));
      applyFocus();
      stage.invalidate();
    },
    dispose() {
      stage.dispose();
      Object.values(kit).forEach((g) => g.dispose()); // idempotent; covers parts not currently in the scene
    },
  };
}

// ── Component ────────────────────────────────────────────────────────────────

/** label null = localized stride name. */
const HUD: { metric: FormZoneMetric | null; label: string | null; text: (f: RunForm) => string | null; value: (f: RunForm) => number | null }[] = [
  { metric: 'cadence', label: 'Cadence', value: (f) => f.cadence, text: (f) => (f.cadence == null ? null : `${Math.round(f.cadence)} spm`) },
  { metric: null, label: null, value: (f) => f.stride_cm, text: (f) => (f.stride_cm == null ? null : `${Math.round(f.stride_cm)} cm`) },
  { metric: 'gct_ms', label: 'GCT', value: (f) => f.gct_ms, text: (f) => (f.gct_ms == null ? null : `${Math.round(f.gct_ms)} ms`) },
  { metric: 'vo_cm', label: 'VO', value: (f) => f.vo_cm, text: (f) => (f.vo_cm == null ? null : `${f.vo_cm.toFixed(1)} cm`) },
  { metric: 'vr_pct', label: 'VR', value: (f) => f.vr_pct, text: (f) => (f.vr_pct == null ? null : `${f.vr_pct.toFixed(1)}%`) },
  { metric: 'balance', label: 'L/R', value: (f) => f.balance_left, text: (f) => (f.balance_left == null ? null : fmtBalance(f.balance_left)) },
];

export default function RunnerForm3D({ form, ghost, zones, theme, focus }: RunnerForm3DProps) {
  const { t } = useTranslation();
  const hostRef = useRef<HTMLDivElement>(null);
  const voRef = useRef<HTMLSpanElement>(null);
  const waveRef = useRef<HTMLSpanElement>(null);
  const footLRef = useRef<HTMLSpanElement>(null);
  const footRRef = useRef<HTMLSpanElement>(null);
  const ghostRef = useRef<HTMLSpanElement>(null);
  const ctrlRef = useRef<Controller | null>(null);
  const [reduced] = useState(prefersReducedMotion);
  const [noGL, setNoGL] = useState(false);
  const [playing, setPlaying] = useState(!reduced);
  const [speed, setSpeed] = useState<number>(0.5);
  const [view, setView] = useState<View>('side');
  const [mode, setMode] = useState<GhostMode>('none');
  const [palette, setPalette] = useState<Palette>(() => readPalette(theme));

  const ghostMode: GhostMode = mode === 'prev' && !ghost ? 'none' : mode;
  const main = resolveForm(form);
  const ghostR = ghostMode === 'prev' && ghost ? resolveForm(ghost.form) : ghostMode === 'ref' ? resolveForm(referenceForm(form)) : null;
  const side = longerStanceSide(form.balance_left);
  const longSide = side === 'left' ? 0 : side === 'right' ? 1 : -1;
  const gctZone = zoneOf(zones, 'gct_ms', form.gct_ms);
  const ringColor = gctZone ? qualityColor(palette, gctZone.color) : palette.neutral;
  // Outline = status of the highlighted metric (cadence band; balance: warn on the longer-stance foot, else good).
  const cadZone = zoneOf(zones, 'cadence', form.cadence);
  const focusColor = focus === 'balance'
    ? (longSide >= 0 ? palette.warn : palette.good)
    : focus === 'cadence' && cadZone ? qualityColor(palette, cadZone.color) : palette.text;

  useEffect(() => {
    const ctrl = createController(hostRef.current!, reduced, {
      vo: voRef.current!, wave: waveRef.current!, footL: footLRef.current!, footR: footRRef.current!, ghost: ghostRef.current!,
    });
    if (!ctrl) {
      setNoGL(true);
      return;
    }
    ctrlRef.current = ctrl;
    return () => {
      ctrl.dispose();
      ctrlRef.current = null;
    };
  }, [reduced]);

  // Theme tokens are applied to :root by App's effect, which runs after ours: read them a frame later.
  useEffect(() => {
    const id = requestAnimationFrame(() => setPalette(readPalette(theme)));
    return () => cancelAnimationFrame(id);
  }, [theme]);

  const paramKey = JSON.stringify([main, ghostR, longSide]);
  useEffect(() => {
    ctrlRef.current?.setParams(main, ghostR, longSide);
  }, [paramKey]);
  useEffect(() => { ctrlRef.current?.setColors(palette, ringColor); }, [palette, ringColor]);
  useEffect(() => { ctrlRef.current?.setPlaying(playing); }, [playing]);
  useEffect(() => { ctrlRef.current?.setSpeed(speed); }, [speed]);
  useEffect(() => { ctrlRef.current?.setView(view); }, [view]);
  useEffect(() => { ctrlRef.current?.setFocus(focus, focusColor); }, [focus, focusColor]);

  if (noGL) {
    return <p className="r3d-nogl">{t('form.runner.noGL')}</p>;
  }

  const vr = main.vr.toFixed(1);
  const vo = main.voCm.toFixed(1);
  const stride = Math.round(main.strideCm);
  const summary = t('form.runner.summary', { cadence: Math.round(main.cadence), stride, gct: Math.round(main.gctMs), vo, vr });
  const refLabel = t('form.runner.refLabel');
  const ghostLabel = ghostMode === 'ref' ? refLabel : ghost ? t('form.runner.prevWithDate', { date: ghost.dateLabel }) : '';
  const waveFocus = focus === 'vo' || focus === 'vr' || focus === 'stride';
  const ampOn = focus === 'vo' || focus === 'vr';
  const lenOn = focus === 'stride' || focus === 'vr';
  const ref = ghostR && ghostMode === 'ref' ? ghostR : null;

  return (
    <div className="r3d">
      <div className="r3d-stage">
        <div ref={hostRef} className="r3d-canvas" role="img" aria-label={summary} />
        <div className="r3d-tags" aria-hidden>
          <span ref={voRef} className={`r3d-tag r3d-tag--vo${ampOn ? ' is-on' : ''}`}>
            {t('form.runner.tagAmp')}{ampOn && <b> {vo} cm</b>}
          </span>
          <span ref={waveRef} className={`r3d-tag r3d-tag--wave${lenOn ? ' is-on' : ''}`}>
            {t('form.runner.tagLen')}{lenOn && <b> {stride} cm</b>}
          </span>
          <span ref={footLRef} className={`r3d-tag r3d-tag--foot r3d-tag--foot-l${longSide === 0 ? ' is-warn' : ''}`}>{sideText('left')}</span>
          <span ref={footRRef} className={`r3d-tag r3d-tag--foot r3d-tag--foot-r${longSide === 1 ? ' is-warn' : ''}`}>{sideText('right')}</span>
          <span ref={ghostRef} className="r3d-tag r3d-tag--ghost">{ghostLabel}</span>
        </div>
        <div className="r3d-hud">
          {HUD.map((h, k) => {
            const text = h.text(form);
            const zone = h.metric ? zoneOf(zones, h.metric, h.value(form)) : null;
            return (
              <span key={k} className="chip r3d-chip">
                {h.metric && <span className="ex-zdot" style={vars({ '--dot': zone ? qualityColor(palette, zone.color) : palette.neutral })} aria-hidden />}
                {h.label ?? t('form.review.label.stride_cm')} <b>{text ?? '—'}</b>
              </span>
            );
          })}
          {main.estimated && <span className="chip r3d-chip r3d-est">{t('form.runner.estimated')}</span>}
        </div>
        <div className="r3d-legend" aria-hidden>
          {ghostR && <span><i className="r3d-ghost-key" style={{ borderColor: palette.neutral }} />{ghostLabel}</span>}
          {side && <span><i style={{ background: palette.warn }} />{t('form.runner.longerSide', { side: sideText(side) })}</span>}
          <span className="r3d-legend-note">{t('form.runner.legendNote')}</span>
        </div>
      </div>
      <div className={`r3d-wave${waveFocus ? ' is-on' : ''}`}>
        <span className="r3d-wave-key" style={{ background: palette.brand }} aria-hidden />
        <span>
          {t('form.runner.wave', { vr, vo, stride })}
          <small> · {t('form.runner.waveNote')}</small>
        </span>
      </div>

      <div className="r3d-bar">
        <button
          type="button"
          className="preset-btn r3d-play"
          onClick={() => setPlaying((p) => !p)}
          aria-label={t(playing ? 'form.anim.pauseAria' : 'form.anim.playAria')}
        >
          {playing ? <Pause size={16} aria-hidden /> : <Play size={16} aria-hidden />}
          {t(playing ? 'form.anim.pause' : 'form.anim.play')}
        </button>
        <div className="r3d-group" role="group" aria-label={t('form.anim.speedGroup')}>
          {SPEEDS.map((s) => (
            <button key={s} type="button" className={`preset-btn${speed === s ? ' active' : ''}`} aria-pressed={speed === s}
              aria-label={t('form.anim.speed', { s })} onClick={() => setSpeed(s)}>
              {s}×
            </button>
          ))}
        </div>
        <div className="r3d-group" role="group" aria-label={t('form.runner.viewGroup')}>
          {VIEWS.map((v) => (
            <button key={v.key} type="button" className={`preset-btn${view === v.key ? ' active' : ''}`} aria-pressed={view === v.key}
              onClick={() => setView(v.key)}>
              {t(`form.runner.view.${v.key}`)}
            </button>
          ))}
        </div>
        <div className="r3d-group" role="radiogroup" aria-label={t('form.runner.compareGroup')}>
          <button type="button" role="radio" className="preset-btn" aria-checked={ghostMode === 'none'} onClick={() => setMode('none')}>
            {t('form.runner.compareNone')}
          </button>
          <button type="button" role="radio" className="preset-btn" aria-checked={ghostMode === 'prev'} disabled={!ghost}
            title={ghost ? t('form.runner.comparePrevTitle', { date: ghost.dateLabel }) : t('form.runner.comparePrevNone')}
            onClick={() => setMode('prev')}>
            {t('form.runner.comparePrev')}{ghost && ` (${ghost.dateLabel})`}
          </button>
          <button type="button" role="radio" className="preset-btn" aria-checked={ghostMode === 'ref'} onClick={() => setMode('ref')}>
            {t('form.runner.compareRef')}
          </button>
        </div>
      </div>
      {ref && (
        <p className="r3d-note">
          {t('form.runner.refNote', { label: refLabel, stride })}{' '}
          {main.voCm < ref.voCm - 0.05
            ? t('form.runner.refLower')
            : main.voCm > ref.voCm + 0.05
              ? t('form.runner.refHigher')
              : t('form.runner.refSame')}
        </p>
      )}
    </div>
  );
}
