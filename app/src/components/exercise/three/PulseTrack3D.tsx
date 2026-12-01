import { useEffect, useRef, useState } from 'react';
import { Pause, Play } from 'lucide-react';
import * as THREE from 'three';
import type { ThemeName } from '../../../theme/tokens';
import { useTranslation } from 'react-i18next';
import { fmtDayMonth, fmtPace, fmtPaceUnit, unit } from '../../../i18n/format';
import {
  Palette, Pose, Rig, Stage,
  addLights, applyPose, computePose, createPose, createRig, createRigKit, createRigMaterials, createStage,
  deriveGait, disposeObject, fadeTexture, frac, Gait, hrStatusColor, paintRig, prefersReducedMotion, readPalette,
} from './runnerRig';

export interface EfficiencyPoint { date: string; activity_id: string; pace_sec_per_km: number; avg_hr: number }

export interface PulseTrack3DProps {
  points: EfficiencyPoint[];
  /** Easy-HR cap (bpm). */
  cap: number;
  theme: ThemeName;
  /** Called once when WebGL is unavailable so the parent can fall back to its 2D chart. */
  onUnavailable?: () => void;
}

const MAX_LANES = 6;
const CADENCE = 175;
const RIG_SCALE = 0.5;
const LANE_W = 1;
const START_X = -3.6;
const FINISH_X = 4.8;
const TRACK_X0 = -6.4;
const TRACK_X1 = 5.6;
const LABEL_X = -6.2;
const FINISH_HOLD = 1.2;

interface Lane { point: EfficiencyPoint; speed: number; eff: number }

/** HR per km/h: avg_hr ÷ speed. Lower = the same speed costs fewer heartbeats. */
const hrPerKmh = (p: EfficiencyPoint) => p.avg_hr / (3600 / p.pace_sec_per_km);

function buildLanes(points: EfficiencyPoint[]): Lane[] {
  return [...points]
    .filter((p) => p.pace_sec_per_km > 0 && p.avg_hr > 0)
    .sort((a, b) => a.date.localeCompare(b.date))
    .slice(-MAX_LANES)
    .reverse() // lane 0 = newest, nearest the camera
    .map((point) => ({ point, speed: 1000 / point.pace_sec_per_km, eff: hrPerKmh(point) }));
}

function heartGeometry(): THREE.ExtrudeGeometry {
  const s = new THREE.Shape();
  s.moveTo(5, 5);
  s.bezierCurveTo(5, 5, 4, 0, 0, 0);
  s.bezierCurveTo(-6, 0, -6, 7, -6, 7);
  s.bezierCurveTo(-6, 11, -3, 15.4, 5, 19);
  s.bezierCurveTo(12, 15.4, 16, 11, 16, 7);
  s.bezierCurveTo(16, 7, 16, 0, 10, 0);
  s.bezierCurveTo(7, 0, 5, 5, 5, 5);
  const g = new THREE.ExtrudeGeometry(s, { depth: 3, bevelEnabled: true, bevelSegments: 1, bevelSize: 1, bevelThickness: 1, curveSegments: 8 });
  g.center();
  g.rotateZ(Math.PI); // the shape is drawn tip-up
  g.scale(0.013, 0.013, 0.013);
  return g;
}

interface LaneObj { rig: Rig; heart: THREE.Mesh; heartMat: THREE.MeshStandardMaterial; gait: Gait; pose: Pose; z: number; ws: number; hr: number }

interface Controller {
  setLanes(lanes: Lane[], cap: number, p: Palette): void;
  setColors(p: Palette): void;
  setPlaying(on: boolean): void;
  dispose(): void;
}

function createController(host: HTMLElement, onLabels: (pos: { x: number; y: number }[], width: number) => void): Controller | null {
  let playing = false;
  let t = 0;
  let objs: LaneObj[] = [];
  let cap = 0;
  let raceDur = 1;
  const tmp = new THREE.Vector3();
  const lanesGroup = new THREE.Group();
  const kit = createRigKit();
  const heartGeo = heartGeometry();

  const laneZ = (i: number, n: number) => ((n - 1) / 2 - i) * LANE_W;

  const stage: Stage | null = createStage(host, {
    fov: 36,
    onResize(w, h, cam) {
      const k = Math.min(2.2, Math.max(1, 2.0 / (w / h)));
      cam.position.set(-0.6 * k, 6.4 * k, 7.6 * k);
      cam.lookAt(0, 0.2, 0);
      cam.updateProjectionMatrix();
      cam.updateMatrixWorld();
      objs.forEach((o) => o.heart.quaternion.copy(cam.quaternion));
      onLabels(objs.map((o) => {
        tmp.set(LABEL_X, 0, o.z).project(cam);
        return { x: ((tmp.x + 1) / 2) * w, y: ((1 - tmp.y) / 2) * h };
      }), w);
    },
    onFrame(dt) {
      if (playing) t += dt;
      update();
      return false;
    },
  });
  if (!stage) {
    Object.values(kit).forEach((g) => g.dispose());
    heartGeo.dispose();
    return null;
  }
  const { scene, camera } = stage;
  addLights(scene);
  scene.add(lanesGroup);

  // Track surface, lane lines, start and finish lines (rebuilt with the lane count).
  const fade = fadeTexture(0.1);
  const trackMat = new THREE.MeshStandardMaterial({ roughness: 1, metalness: 0, transparent: true, alphaMap: fade, depthWrite: false });
  const lineMat = new THREE.MeshBasicMaterial({ transparent: true, alphaMap: fade, depthWrite: false });
  const markMat = new THREE.MeshBasicMaterial({ transparent: true, opacity: 0.8, depthWrite: false });
  const trackGroup = new THREE.Group();
  scene.add(trackGroup);

  function buildTrack(n: number) {
    trackGroup.children.slice().forEach((c) => {
      c.removeFromParent();
      (c as THREE.Mesh).geometry.dispose();
    });
    const len = TRACK_X1 - TRACK_X0;
    const cx = (TRACK_X0 + TRACK_X1) / 2;
    const plane = (w: number, d: number, x: number, z: number, mat: THREE.Material, y: number) => {
      const g = new THREE.PlaneGeometry(w, d);
      g.rotateX(-Math.PI / 2);
      const m = new THREE.Mesh(g, mat);
      m.position.set(x, y, z);
      trackGroup.add(m);
    };
    plane(len, n * LANE_W + 0.2, cx, 0, trackMat, 0);
    for (let i = 0; i <= n; i++) plane(len, 0.025, cx, (n / 2 - i) * LANE_W, lineMat, 0.003);
    plane(0.06, n * LANE_W, START_X, 0, markMat, 0.004);
    plane(0.06, n * LANE_W, FINISH_X, 0, markMat, 0.004);
  }

  function clearLanes() {
    objs.forEach((o) => {
      lanesGroup.remove(o.rig.root, o.heart);
      const mats = new Set<THREE.Material>();
      o.rig.root.traverse((c) => { if ((c as THREE.Mesh).material) mats.add((c as THREE.Mesh).material as THREE.Material); });
      mats.add(o.heartMat);
      mats.forEach((m) => m.dispose()); // geometries are the shared kit / heart
    });
    objs = [];
  }

  function paint(p: Palette) {
    objs.forEach((o, i) => {
      const accent = i === 0 ? p.brand : p.neutral; // the newest run is the athlete's current data
      paintRig(o.rig.materials, p, accent, accent);
      // Heart = HR status vs the easy cap; flat colour, the beat is shown by scale only.
      o.heartMat.color.set(hrStatusColor(p, o.hr, cap));
    });
    trackMat.color.set(p.surface2);
    lineMat.color.set(p.border);
    markMat.color.set(p.subtle);
  }

  /** Race clock: everyone starts together, the fastest reaches the finish, short hold, restart. */
  function update() {
    const cycle = raceDur + FINISH_HOLD;
    const lap = Math.floor(t / cycle);
    const tr = t - lap * cycle;
    for (const o of objs) {
      const finishT = (FINISH_X - START_X) / o.ws;
      const run = Math.min(tr, finishT);
      o.rig.root.position.x = START_X + o.ws * run;
      computePose(o.gait, lap * cycle + run, o.pose);
      applyPose(o.rig, o.pose);
      // Heart beats in real time at the run's average HR: "lub" then a smaller "dub".
      const ph = frac((t * o.hr) / 60);
      const amp = Math.exp(-ph * 12) + (ph > 0.16 ? 0.5 * Math.exp(-(ph - 0.16) * 12) : 0);
      o.heart.position.set(o.rig.root.position.x, 1.12, o.z);
      o.heart.scale.setScalar(1 + 0.28 * Math.min(1.2, amp));
    }
  }

  return {
    setLanes(lanes, capBpm, p) {
      clearLanes();
      cap = capBpm;
      const n = lanes.length;
      buildTrack(Math.max(1, n));
      objs = lanes.map((lane, i) => {
        const rig = createRig(kit, createRigMaterials(1));
        rig.root.scale.setScalar(RIG_SCALE);
        const z = laneZ(i, n);
        rig.root.position.z = z;
        const heartMat = new THREE.MeshStandardMaterial({ flatShading: true, roughness: 0.6, metalness: 0 });
        const heart = new THREE.Mesh(heartGeo, heartMat);
        heart.quaternion.copy(camera.quaternion);
        lanesGroup.add(rig.root, heart);
        // Gait in rig-local metres: belt speed = the run's real speed, so feet stay planted while the root moves.
        const gait = deriveGait({ cadence: CADENCE, strideCm: (lane.speed / (CADENCE / 60)) * 100, gctMs: 260, voCm: 7, balanceLeft: 50 });
        return { rig, heart, heartMat, gait, pose: createPose(), z, ws: lane.speed * RIG_SCALE, hr: lane.point.avg_hr };
      });
      const fastest = Math.max(0.1, ...objs.map((o) => o.ws));
      raceDur = (FINISH_X - START_X) / fastest;
      if (!playing) t = raceDur * 0.7; // static frame with the field spread out
      paint(p);
      stage.invalidate();
      // Re-run layout so labels match the new lanes.
      const w = host.clientWidth, h = host.clientHeight;
      if (w > 0 && h > 0) {
        onLabels(objs.map((o) => {
          tmp.set(LABEL_X, 0, o.z).project(camera);
          return { x: ((tmp.x + 1) / 2) * w, y: ((1 - tmp.y) / 2) * h };
        }), w);
      }
    },
    setColors(p) {
      paint(p);
      stage.invalidate();
    },
    setPlaying(on) {
      playing = on;
      stage.setContinuous(on);
    },
    dispose() {
      clearLanes();
      stage.dispose();
      disposeObject(trackGroup);
      Object.values(kit).forEach((g) => g.dispose());
      heartGeo.dispose();
      fade.dispose();
    },
  };
}

export default function PulseTrack3D({ points, cap, theme, onUnavailable }: PulseTrack3DProps) {
  const { t } = useTranslation();
  const hostRef = useRef<HTMLDivElement>(null);
  const ctrlRef = useRef<Controller | null>(null);
  const [reduced] = useState(prefersReducedMotion);
  const [noGL, setNoGL] = useState(false);
  const [playing, setPlaying] = useState(!reduced);
  const [palette, setPalette] = useState<Palette>(() => readPalette(theme));
  const [labels, setLabels] = useState<{ pos: { x: number; y: number }[]; width: number }>({ pos: [], width: 0 });

  const lanes = buildLanes(points);
  const oldest = lanes[lanes.length - 1];

  useEffect(() => {
    const ctrl = createController(hostRef.current!, (pos, width) => setLabels({ pos, width }));
    if (!ctrl) {
      setNoGL(true);
      onUnavailable?.();
      return;
    }
    ctrlRef.current = ctrl;
    return () => {
      ctrl.dispose();
      ctrlRef.current = null;
    };
  }, [reduced]);

  // App applies the theme to :root in its own (later) effect: read tokens a frame after the change.
  useEffect(() => {
    const id = requestAnimationFrame(() => setPalette(readPalette(theme)));
    return () => cancelAnimationFrame(id);
  }, [theme]);

  const laneKey = JSON.stringify(lanes.map((l) => [l.point.activity_id, l.point.pace_sec_per_km, l.point.avg_hr]));
  useEffect(() => {
    ctrlRef.current?.setLanes(lanes, cap, palette);
  }, [laneKey, cap]);
  useEffect(() => { ctrlRef.current?.setColors(palette); }, [palette]);
  useEffect(() => { ctrlRef.current?.setPlaying(playing); }, [playing]);

  if (noGL) {
    return <p className="r3d-nogl">{t('form.track.noGL')}</p>;
  }

  const trend = (l: Lane) => {
    if (l === oldest) return { text: t('form.track.trend.base'), color: palette.neutral, label: t('form.track.trend.baseLabel') };
    const d = l.eff - oldest.eff;
    if (d < -0.05) return { text: `↓ ${Math.abs(d).toFixed(1)}`, color: palette.good, label: t('form.track.trend.better', { d: Math.abs(d).toFixed(1) }) };
    if (d > 0.05) return { text: `↑ ${d.toFixed(1)}`, color: palette.bad, label: t('form.track.trend.worse', { d: d.toFixed(1) }) };
    return { text: t('form.track.trend.same'), color: palette.neutral, label: t('form.track.trend.sameLabel') };
  };
  const showOverlay = labels.width >= 560 && labels.pos.length === lanes.length;

  return (
    <div className="r3d">
      <div className="r3d-stage r3d-stage--track">
        <div
          ref={hostRef}
          className="r3d-canvas"
          role="img"
          aria-label={t('form.track.aria', { n: lanes.length })}
        />
        {showOverlay && lanes.map((l, i) => (
          <span key={l.point.activity_id} className="r3d-lane-label" style={{ left: Math.max(6, labels.pos[i].x), top: labels.pos[i].y }} aria-hidden>
            <i style={{ background: hrStatusColor(palette, l.point.avg_hr, cap) }} />
            {fmtDayMonth(l.point.date)} · {fmtPaceUnit(l.point.pace_sec_per_km)} · HR {Math.round(l.point.avg_hr)}
          </span>
        ))}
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
        <p className="r3d-caption">
          <b>{t('form.track.captionBold')}</b> · {t('form.track.caption', { cap, warn: cap + 5 })}
        </p>
      </div>

      <table className="ex-table r3d-lanes">
        <caption className="r3d-sr">{t('form.track.tableCaption')}</caption>
        <thead>
          <tr>
            <th className="l">{t('form.track.col.date')}</th>
            <th>pace {unit('perKm')}</th>
            <th>HR</th>
            <th title={t('form.track.col.effTitle')}>{t('form.track.col.eff')}</th>
            <th>{t('form.track.col.vsOldest')}</th>
          </tr>
        </thead>
        <tbody>
          {lanes.map((l) => {
            const tr = trend(l);
            return (
              <tr key={l.point.activity_id}>
                <td className="l">{fmtDayMonth(l.point.date)}</td>
                <td>{fmtPace(l.point.pace_sec_per_km)}</td>
                <td>
                  <span className="ex-zval">
                    <span className="ex-zdot" style={{ background: hrStatusColor(palette, l.point.avg_hr, cap) }} aria-hidden />
                    {Math.round(l.point.avg_hr)}
                  </span>
                </td>
                <td>{l.eff.toFixed(1)}</td>
                <td style={{ color: tr.color }} aria-label={tr.label}>{tr.text}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <p className="r3d-note">{t('form.track.note')}</p>
    </div>
  );
}
