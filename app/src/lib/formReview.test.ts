import { beforeAll, describe, expect, it } from 'vitest';
import i18n from '../i18n';
import type { FormZones, RunForm } from '../api';
import { cueText, noAction, referenceForm, reviewForm, zoneOf } from './formReview';

// Garmin bands as served by pulse_core (exercise dashboard, 2026-11).
const ZONES: FormZones = {
  cadence: [
    { color: 'red', label: '<5%', min: null, max: 151 },
    { color: 'orange', label: '5–29%', min: 151, max: 163 },
    { color: 'green', label: '30–69%', min: 163, max: 174 },
    { color: 'blue', label: '70–95%', min: 174, max: 186 },
    { color: 'purple', label: '>95%', min: 186, max: null },
  ],
  gct_ms: [
    { color: 'purple', label: '>95%', min: null, max: 218 },
    { color: 'blue', label: '70–95%', min: 218, max: 249 },
    { color: 'green', label: '30–69%', min: 249, max: 278 },
    { color: 'orange', label: '5–29%', min: 278, max: 309 },
    { color: 'red', label: '<5%', min: 309, max: null },
  ],
  vo_cm: [
    { color: 'purple', label: '>95%', min: null, max: 6.4 },
    { color: 'blue', label: '70–95%', min: 6.4, max: 8.2 },
    { color: 'green', label: '30–69%', min: 8.2, max: 9.8 },
    { color: 'orange', label: '5–29%', min: 9.8, max: 11.6 },
    { color: 'red', label: '<5%', min: 11.6, max: null },
  ],
  vr_pct: [
    { color: 'purple', label: '>95%', min: null, max: 6.1 },
    { color: 'blue', label: '70–95%', min: 6.1, max: 7.5 },
    { color: 'green', label: '30–69%', min: 7.5, max: 8.7 },
    { color: 'orange', label: '5–29%', min: 8.7, max: 10.2 },
    { color: 'red', label: '<5%', min: 10.2, max: null },
  ],
  balance: [
    { color: 'green', label: '', min: 0, max: 0.75 },
    { color: 'orange', label: '', min: 0.75, max: 2.25 },
    { color: 'red', label: '', min: 2.25, max: null },
  ],
};

/** An easy RW 4/1 x9 run (chest strap). */
const RW41: RunForm = { cadence: 178.3, stride_cm: 63.3, gct_ms: 261.1, vo_cm: 5.7, vr_pct: 8.9, balance_left: 50.0, power_w: 202.2 };

const run = (over: Partial<RunForm>): RunForm => ({ ...RW41, ...over });
const item = (f: RunForm, metric: string, prev?: RunForm) => reviewForm(f, ZONES, prev).items.find((i) => i.metric === metric)!;

beforeAll(async () => {
  await i18n.changeLanguage('th');
});

describe('reviewForm', () => {
  it('26 Nov RW 4/1: good verdict, VR explained by slow base pace', () => {
    const r = reviewForm(RW41, ZONES);
    expect(r.verdict.level).toBe('good');
    expect(r.verdict.title).toBe('ท่าวิ่งดี');
    expect(r.verdict.summary).toContain('pace ช้า');
    const vr = r.items.find((i) => i.metric === 'vr_pct')!;
    expect(vr.status).toBe('warn');
    expect(vr.explained).toBe(true);
    expect(vr.actionable).toBe(false);
    expect(vr.cue).toBe(cueText('vrPace'));
    expect(vr.meaning).toContain('pace ช้า');
  });

  it('maps Garmin bands to statuses', () => {
    expect(item(RW41, 'cadence').status).toBe('good'); // blue
    expect(item(RW41, 'vo_cm').status).toBe('good'); // purple
    expect(item(RW41, 'gct_ms').status).toBe('neutral'); // green
    expect(item(run({ gct_ms: 290 }), 'gct_ms').status).toBe('warn'); // orange
    expect(item(run({ gct_ms: 320 }), 'gct_ms').status).toBe('bad'); // red
  });

  it('stride has no band and no action', () => {
    const s = item(RW41, 'stride_cm');
    expect(s.status).toBe('neutral');
    expect(s.zone).toBeNull();
    expect(s.cue).toBe(noAction());
    expect(s.meaning).toContain('เร็วขึ้น');
  });

  it('VR warn is not explained when VO is not good or stride is long', () => {
    const highVo = item(run({ vo_cm: 9 }), 'vr_pct');
    expect(highVo.explained).toBe(false);
    expect(highVo.actionable).toBe(true);
    expect(highVo.cue).toBe(cueText('vo'));
    const longStride = item(run({ stride_cm: 70 }), 'vr_pct');
    expect(longStride.explained).toBe(false);
    expect(reviewForm(run({ stride_cm: 70 }), ZONES).verdict.level).toBe('ok');
  });

  it('cadence below 170 cues quicker shorter steps', () => {
    const c = item(run({ cadence: 165 }), 'cadence');
    expect(c.status).toBe('neutral');
    expect(c.cue).toBe(cueText('cadence'));
    expect(item(RW41, 'cadence').cue).toBe(noAction());
    // A neutral band with a tip does not lower the verdict.
    const r = reviewForm(run({ cadence: 165 }), ZONES);
    expect(r.verdict.level).toBe('good');
    expect(r.verdict.summary).toContain(cueText('cadence'));
  });

  it('GCT warn/bad cues light quick feet; one actionable warn → ok', () => {
    const f = run({ gct_ms: 290 });
    expect(item(f, 'gct_ms').cue).toBe(cueText('gct'));
    const r = reviewForm(f, ZONES);
    expect(r.verdict.level).toBe('ok');
    expect(r.verdict.summary).toContain(cueText('gct'));
  });

  it('VO warn/bad cues running tall', () => {
    expect(item(run({ vo_cm: 10.5 }), 'vo_cm').cue).toBe(cueText('vo'));
    expect(item(run({ vo_cm: 12 }), 'vo_cm').status).toBe('bad');
  });

  it('balance beyond ±0.75 warns and names the longer-stance side', () => {
    const left = item(run({ balance_left: 51.2 }), 'balance_left');
    expect(left.status).toBe('warn');
    expect(left.meaning).toContain('เท้าซ้าย');
    expect(left.cue).toContain('ข้างซ้าย');
    expect(left.cue).toContain('เอ็นร้อยหวาย');
    const right = item(run({ balance_left: 47 }), 'balance_left');
    expect(right.status).toBe('bad');
    expect(right.meaning).toContain('เท้าขวา');
    const even = item(run({ balance_left: 50.5 }), 'balance_left');
    expect(even.status).toBe('good');
    expect(even.cue).toBe(noAction());
  });

  it('two or more issues → work, bad first', () => {
    const r = reviewForm(run({ gct_ms: 290, vo_cm: 12, vr_pct: 11 }), ZONES);
    expect(r.verdict.level).toBe('work');
    expect(r.verdict.title).toBe('ท่าวิ่งควรปรับ');
    expect(r.verdict.summary).toContain('3 เรื่อง');
    expect(r.verdict.summary).toContain(`VO: ${cueText('vo')}`);
  });

  it('skips missing metrics', () => {
    const r = reviewForm(run({ balance_left: null, gct_ms: null }), ZONES);
    expect(r.items.map((i) => i.metric)).not.toContain('balance_left');
    expect(r.items.map((i) => i.metric)).not.toContain('gct_ms');
  });

  it('delta vs previous chest-strap run', () => {
    const prev = run({ cadence: 172, gct_ms: 270, vo_cm: 5.7, stride_cm: 66, balance_left: 51 });
    expect(item(RW41, 'cadence', prev).delta).toMatchObject({ dir: 'better', text: 'ดีขึ้น' });
    expect(item(RW41, 'gct_ms', prev).delta).toMatchObject({ dir: 'better' });
    expect(item(RW41, 'vo_cm', prev).delta).toMatchObject({ dir: 'same', text: 'เท่าเดิม' });
    expect(item(RW41, 'stride_cm', prev).delta).toMatchObject({ dir: 'changed', text: 'สั้นลง' });
    expect(item(RW41, 'balance_left', prev).delta).toMatchObject({ dir: 'better' });
    expect(item(run({ cadence: 168 }), 'cadence', prev).delta).toMatchObject({ dir: 'worse', text: 'แย่ลง' });
    expect(item(RW41, 'cadence').delta).toBeNull();
  });
});

describe('zoneOf / referenceForm', () => {
  it('matches balance on |L − 50|', () => {
    expect(zoneOf(ZONES, 'balance', 49.5)?.color).toBe('green');
    expect(zoneOf(ZONES, 'balance', 48.5)?.color).toBe('orange');
  });

  it('reference runner = Garmin blue targets with the user stride', () => {
    const ref = referenceForm(RW41);
    expect(ref).toMatchObject({ cadence: 180, gct_ms: 240, vo_cm: 7, vr_pct: 7, balance_left: 50, stride_cm: 63.3 });
    expect(zoneOf(ZONES, 'cadence', ref.cadence)?.color).toBe('blue');
    expect(zoneOf(ZONES, 'gct_ms', ref.gct_ms)?.color).toBe('blue');
    expect(zoneOf(ZONES, 'vo_cm', ref.vo_cm)?.color).toBe('blue');
    expect(zoneOf(ZONES, 'vr_pct', ref.vr_pct)?.color).toBe('blue');
  });
});
