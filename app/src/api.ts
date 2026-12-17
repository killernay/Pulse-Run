/**
 * Typed client for the Pulse Run Tauri commands.
 *
 * Inside Tauri every call is an `invoke` (snake_case args, JSON results, errors rejected as a JSON
 * string `{code, message}`). In a plain browser (`npm run dev`, no `__TAURI_INTERNALS__`) a dev
 * fallback answers setup/AI/sync commands with local mock data; health data (dashboard, report,
 * plan, recovery, labs) only exists inside the app, so use `cargo tauri dev` to work on it.
 */
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import { openUrl } from '@tauri-apps/plugin-opener';
import i18n, { isLang, type Lang } from './i18n';
import { ecgGroup } from './features/ecg/ecg';
import { SYNTHETIC_RATE_HZ, syntheticEcg } from './features/ecg/synthetic';

// ── Shared ───────────────────────────────────────────────────────────────────

export type PlanKind = 'rest' | 'walk' | 'strength' | 'run' | 'long' | 'test' | 'ride' | 'long_ride' | 'ride_test';

/** Every plan kind, in display order. */
export const PLAN_KINDS: readonly PlanKind[] = ['rest', 'walk', 'strength', 'run', 'long', 'test', 'ride', 'long_ride', 'ride_test'];

/** A kind of exercise with its own plan and HR zones (pulse_core::sport). */
export type Sport = 'run' | 'ride';

/** Sport of a plan kind; null for rest, walk and strength days. */
export function kindSport(kind: PlanKind): Sport | null {
  if (kind === 'run' || kind === 'long' || kind === 'test') return 'run';
  if (kind === 'ride' || kind === 'long_ride' || kind === 'ride_test') return 'ride';
  return null;
}

// ── Exercise dashboard (pulse_core::exercise) ────────────────────────────────

export type FormZoneColor = 'purple' | 'blue' | 'green' | 'orange' | 'red';

export interface FormZone {
  color: FormZoneColor;
  label: string;
  /** Inclusive lower bound. */
  min: number | null;
  /** Exclusive upper bound. */
  max: number | null;
}

/** Garmin running-dynamics gauges; `balance` is the deviation of the left-foot share from 50%. */
export interface FormZones {
  cadence: FormZone[];
  gct_ms: FormZone[];
  vo_cm: FormZone[];
  vr_pct: FormZone[];
  balance: FormZone[];
}

export type FormZoneMetric = keyof FormZones;

/** Time-weighted running form over run laps. */
export interface RunForm {
  cadence: number | null;
  stride_cm: number | null;
  gct_ms: number | null;
  vo_cm: number | null;
  vr_pct: number | null;
  balance_left: number | null;
  power_w: number | null;
}

export interface ExerciseLap {
  index: number;
  kind: 'warmup' | 'run' | 'walk' | 'ride' | 'cooldown' | 'other';
  minutes: number;
  meters: number;
  pace_sec_per_km: number | null;
  avg_hr: number | null;
  max_hr: number | null;
  cadence: number | null;
  stride_cm: number | null;
  gct_ms: number | null;
  vo_cm: number | null;
  vr_pct: number | null;
  balance_left: number | null;
  power_w: number | null;
}

export interface RunSummary {
  run_laps: number;
  avg_pace_sec_per_km: number | null;
  avg_hr: number | null;
  max_hr: number | null;
  laps_over_cap: number;
  form: RunForm;
}

export interface ZoneMinutes {
  zone: number;
  low_bpm: number | null;
  minutes: number;
}

/** Lap check of a Garmin ride against the ride HR cap. */
export interface RideSummary {
  ride_laps: number;
  avg_speed_kmh: number | null;
  avg_hr: number | null;
  max_hr: number | null;
  laps_over_cap: number;
  power_w: number | null;
}

export interface ExerciseWorkout {
  id: string;
  name: string;
  /** Local wall-clock `YYYY-MM-DDTHH:MM`. */
  start_time: string;
  activity_type: string;
  duration_min: number;
  distance_km: number | null;
  avg_hr: number | null;
  max_hr: number | null;
  training_load: number | null;
  aerobic_te: number | null;
  avg_cadence: number | null;
  zones: ZoneMinutes[];
  laps: ExerciseLap[];
  run_summary: RunSummary | null;
  ride_summary: RideSummary | null;
  /** Cap the laps were checked against; null for a ride without ride zones and for Apple Health rides. */
  hr_cap: number | null;
}

export interface Readiness {
  score: number;
  /** Garmin level, e.g. PRIME / HIGH / MODERATE / LOW / POOR. */
  level: string;
  recovery_hours: number | null;
}

export interface ExerciseToday {
  date: string;
  readiness: Readiness | null;
  body_battery_high: number | null;
  rhr: number | null;
  hrv: number | null;
  latest_ecg: { recorded_at: string; classification: string; source: string; device: string | null } | null;
  last_sleep: { date: string; hours: number | null; source: string | null; score: number | null } | null;
  planned: { title: string; kind: PlanKind; detail: string; workout_key: string | null } | null;
}

export interface DailyPoint {
  date: string;
  readiness: number | null;
  rhr: number | null;
  hrv: number | null;
  body_battery_high: number | null;
  sleep_hours: number | null;
  sleep_score: number | null;
  load: number | null;
}

export interface WeekSummary {
  week_start: string;
  run_km: number;
  runs: number;
  minutes: number;
  load: number;
  moderate_min: number;
  vigorous_min: number;
  /** moderate + 2 × vigorous. */
  who_min: number;
}

/** One Garmin run in the pace-at-reference-HR model (`pulse_core::exercise::EfficiencySession`). */
export interface EfficiencySession {
  date: string;
  activity_id: string;
  name: string;
  /** Estimated pace at the reference HR; null when the fit puts it out of reach. */
  pace_sec_per_km: number | null;
  laps_used: number;
  /** Median run-lap duration, whole minutes. */
  interval_min: number | null;
  /** Effective tag (manual override when set, else the automatic rule). */
  strength_same_day: boolean;
  strength_auto: boolean;
  strength_override: boolean | null;
  low_readiness: boolean;
}

/** A 20′ test run: measured averages, not an estimate. */
export interface EfficiencyTest {
  date: string;
  activity_id: string;
  name: string;
  pace_sec_per_km: number | null;
  avg_hr: number | null;
}

export interface Efficiency {
  state: 'ok' | 'not_enough_data';
  ref_hr: number;
  slope_bpm_per_kmh: number | null;
  qualifying_sessions: number;
  min_sessions: number;
  /** Oldest first; empty when not_enough_data. */
  sessions: EfficiencySession[];
  /** Median of the latest untagged sessions. */
  trend_pace_sec_per_km: number | null;
  trend_sessions: number;
  tests: EfficiencyTest[];
}

export interface PlanAdherence {
  date: string;
  kind: PlanKind;
  title: string;
  /** null for future days and non-run days without an activity. */
  done: boolean | null;
  activity_ids: string[];
}

export interface FormTrendPoint extends RunForm {
  date: string;
  activity_id: string;
  name: string;
  pace_sec_per_km: number | null;
  chest_strap: boolean;
}

export interface ExerciseDashboard {
  generated_at: string;
  easy_hr: [number, number];
  /** Ride Easy range; null until the profile has ride zones. */
  ride_hr: [number, number] | null;
  who_targets: { good: number; best: number; too_much: number };
  today: ExerciseToday;
  daily: DailyPoint[];
  weekly: WeekSummary[];
  workouts: ExerciseWorkout[];
  efficiency: Efficiency;
  plan: PlanAdherence[];
  form_trend: FormTrendPoint[];
  form_zones: FormZones;
}

// ── Profile (pulse_core::doctor::Profile) ────────────────────────────────────

export interface Medication {
  name: string;
  /** e.g. anticoagulant_doac, beta_blocker, antiarrhythmic_amiodarone. */
  class: string;
}

/** Where a Sport's zones came from. */
export interface ZoneSource {
  /** talk_test | exercise_test | doctor_set | other */
  test: string;
  /** YYYY-MM-DD */
  date: string;
  /** Medication at the time. */
  medication: string;
}

export interface HrZones {
  easy: [number, number];
  talk_test_break: number;
  very_hard?: number;
  stop_alert: number;
  source?: ZoneSource | null;
}

/** Ride zones: the four values with their source, or the doctor's confirmation that the running values apply (then copied). */
export interface RideZones {
  same_as_run: boolean;
  easy?: [number, number];
  alert_high?: number;
  stop_alert?: number;
  source?: ZoneSource | null;
}

export interface Profile {
  display_name: string;
  birth_date: string;
  conditions: string[];
  medications: Medication[];
  hr_zones: HrZones;
  /** Watch HR alert ceiling for running steps. */
  alert_high: number;
  ride_zones?: RideZones | null;
}

/** The four HR values of one Sport (pulse_core::sport::SportZones). */
export interface SportZones {
  easy_low: number;
  easy_high: number;
  alert_high: number;
  stop: number;
}

export interface SportStatus {
  primary: Sport;
  /** The primary Sport was chosen at least once. */
  chosen: boolean;
  run_zones: SportZones;
  /** null until the profile has usable ride zones. */
  ride_zones: SportZones | null;
}

export interface SportChanged {
  status: SportStatus;
  plan_replaced: boolean;
  plan_seeded: boolean;
}

// ── Labs (pulse_core::labs) ──────────────────────────────────────────────────

export interface LabHistoryPoint {
  date: string;
  value: number;
}

export interface LabResult {
  key: string;
  name: string;
  value: number;
  unit: string;
  ref_low: number | null;
  ref_high: number | null;
  flag: 'H' | 'L' | null;
  previous: LabHistoryPoint | null;
}

export interface LabSummary {
  collected_on: string;
  source: string;
  notes: string[];
  results: LabResult[];
  /** Tests measured more than once, oldest first. */
  history: Record<string, LabHistoryPoint[]>;
}

// ── Doctor report (pulse_core::doctor) ───────────────────────────────────────

export interface DoctorReport {
  generated_at: string;
  period: { start: string; end: string; days: number };
  patient: {
    display_name: string | null;
    birth_date: string | null;
    conditions: string[] | null;
    medications: Partial<Medication>[] | null;
    hr_zones: Partial<HrZones> | null;
    ride_zones: Partial<RideZones> | null;
  };
  totals: {
    sessions: number;
    total_min: number;
    run_min: number;
    walk_min: number;
    ride_min: number;
    other_min: number;
    weekly_avg_min: number;
    km: number;
  };
  weeks: {
    week: string;
    days: number;
    sessions: number;
    run_min: number;
    walk_min: number;
    ride_min: number;
    other_min: number;
    km: number;
    avg_hr: number | null;
    max_hr: number | null;
    steps_per_day: number | null;
  }[];
  sessions: {
    date: string;
    time: string;
    logged_as: string;
    kind: string;
    source: string;
    minutes: number;
    km: number | null;
    avg_hr: number | null;
    max_hr: number | null;
    cadence: number | null;
  }[];
  rhythm: {
    ecg_counts_6mo: Record<string, number>;
    ecgs_in_period: { recorded_at: string; classification: string; source: string }[];
    af_burden_6mo: { week_start: string; pct: number }[];
  };
  vitals: {
    resting_hr: { period: number | null; prior_90d: number | null };
    walking_hr: { period: number | null; prior_90d: number | null };
    weight_kg: { first: [string, number] | null; last: [string, number] | null };
    spo2_min_pct: number | null;
    sleep_avg_h: number | null;
  };
  findings: { level: 'info' | 'watch' | 'action'; text: string }[];
  adjustments: string[];
  questions: string[];
  lab_results: LabSummary | null;
  labs_to_discuss: { test: string; why: string; last: string | null }[];
  /** Pre-exercise screening; null before the first one. */
  screening: ScreeningStatus | null;
}

// ── Recovery ─────────────────────────────────────────────────────────────────

export interface RecoveryDay {
  date: string;
  rhr: number | null;
  hrv: number | null;
  sleep_hours: number | null;
  sleep_score: number | null;
  readiness: number | null;
  body_battery_high: number | null;
}

export interface SleepNight {
  /** Evening the night starts (wake date − 1). */
  night: string;
  total_h: number;
  deep_h: number | null;
  rem_h: number | null;
  light_h: number | null;
  awake_h: number | null;
  score: number | null;
  source: string;
}

export interface Recovery {
  daily: RecoveryDay[];
  sleep_nights: SleepNight[];
}

// ── ECG viewer ───────────────────────────────────────────────────────────────

export interface EcgListItem {
  /** `apple` or `garmin`; with `recorded_at` it identifies the recording. */
  source: string;
  /** Local time of the recording (same key as `TodayData.latest_ecg.recorded_at`). */
  recorded_at: string;
  /** The device's classification (Garmin's is mapped to the Apple labels). */
  classification: string;
  /** Garmin: the watch model; Apple: the exported device id. */
  device: string | null;
  /** False for Apple recordings imported before waveforms were stored, and for Garmin recordings Garmin sent no samples for. */
  has_waveform: boolean;
}

export interface EcgWaveform {
  source: string;
  recorded_at: string;
  classification: string;
  /** e.g. "Lead I". */
  lead: string;
  sample_rate_hz: number;
  /** Unit of `samples`: "µV" (Apple Watch) or "mV" (Garmin). */
  unit: string;
  samples: number[];
}

// ── Plan (pulse_core::plan) ──────────────────────────────────────────────────

export interface PlanDay {
  date: string;
  /** Mon … Sun. */
  weekday: string;
  kind: PlanKind;
  title: string;
  detail: string;
  workout_key: string | null;
  est_min: number | null;
}

export interface HrRange {
  low: number;
  high: number;
}

export type WorkoutStep =
  | { type: 'warmup' | 'cooldown' | 'interval' | 'recovery'; seconds: number; hr?: HrRange }
  | { type: 'repeat'; iterations: number; steps: WorkoutStep[] };

export interface WorkoutDef {
  key: string;
  name: string;
  description: string;
  steps: WorkoutStep[];
  sport: Sport;
}

export interface PlanData {
  days: PlanDay[];
  workouts: WorkoutDef[];
  sport: SportStatus;
}

export interface PushResult {
  uploaded: number;
  replaced: number;
  reused: number;
  scheduled: number;
  unscheduled: number;
  already_scheduled: number;
}

// ── Screening (pulse_core::screening) ────────────────────────────────────────

export const SCREENING_CONDITIONS = ['heart', 'diabetes', 'kidney'] as const;
export const SCREENING_SYMPTOMS = ['chest', 'breath', 'dizzy', 'palp_new', 'palp_known_af', 'ankle', 'fatigue'] as const;
export const SCREENING_ADVISORY = ['injury', 'pregnancy', 'illness'] as const;
export const SCREENING_INTENSITIES = ['light', 'moderate', 'vigorous'] as const;

export type ScreeningCondition = (typeof SCREENING_CONDITIONS)[number];
export type ScreeningSymptom = (typeof SCREENING_SYMPTOMS)[number];
export type ScreeningAdvisory = (typeof SCREENING_ADVISORY)[number];
export type ScreeningIntensity = (typeof SCREENING_INTENSITIES)[number];

export interface ScreeningAnswers {
  /** Moderate exercise ≥30 min, 3 days a week, for the last 3 months. */
  active: boolean;
  conditions: ScreeningCondition[];
  symptoms: ScreeningSymptom[];
  /** Advice only; never blocks a plan. */
  advisory: ScreeningAdvisory[];
  intensity: ScreeningIntensity;
}

export type ScreeningOutcome = 'none' | 'before_vigorous' | 'before_any' | 'stop_and_see';
export type ScreeningReason = 'active_symptoms' | 'active_disease' | 'active_healthy' | 'inactive_symptoms' | 'inactive_disease' | 'inactive_healthy';
export type ScreeningHeadline = 'stop' | 'see_doctor_first' | 'moderate_only' | 'moderate' | 'cleared' | 'ok';
export type Rescreen = 'never_screened' | 'twelve_months' | 'conditions_changed';

export interface ScreeningDecision {
  /** null until a Screening has been submitted. */
  outcome: ScreeningOutcome | null;
  reason: ScreeningReason | null;
  headline: ScreeningHeadline | null;
  counted_symptoms: ScreeningSymptom[];
  cleared: boolean;
  cleared_for_outcome: boolean;
  plan_allowed: boolean;
  /** "Send to Garmin" allowed: training allowed, or no Screening yet (existing plans stay). */
  push_allowed: boolean;
  max_intensity: ScreeningIntensity | null;
  strides_allowed: boolean;
  advice: ScreeningAdvisory[];
  rescreen: Rescreen | null;
}

export interface ScreeningRecord {
  id: number;
  day: string;
  answers: ScreeningAnswers;
  /** Outcome when it was submitted. */
  outcome: ScreeningOutcome;
  new_symptom: boolean;
}

export interface ClearanceInfo {
  day: string;
  /** First day it no longer counts. */
  expires: string;
  valid: boolean;
  expired: boolean;
  symptoms_changed: boolean;
}

export interface ScreeningStatus {
  latest: ScreeningRecord | null;
  clearance: ClearanceInfo | null;
  decision: ScreeningDecision;
  next_due: string | null;
}

export interface ScreeningUpdated {
  status: ScreeningStatus;
  /** The plan was created by this update. */
  plan_seeded: boolean;
}

// ── Onboarding, auth, sync ───────────────────────────────────────────────────

export type GarminConnection = 'none' | 'api_key' | 'login' | 'both';

export interface OnboardingStatus {
  garmin: GarminConnection;
  profile_set: boolean;
  plan_set: boolean;
  first_sync_done: boolean;
}

/** `method` is where Garmin sent the code (e.g. email or an authenticator app). */
export type LoginResult = { status: 'done' } | { status: 'mfa_required'; method: string };

/** Backend sync message as a code (+ params); the UI localizes it (see `syncMessageText`). */
export type SyncMessage =
  | { code: 'running' }
  | { code: 'ok'; metrics: number; activities: number; sleep_nights: number; skipped: number }
  | { code: 'session_dead' | 'rate_limited' | 'blocked' | 'network' | 'not_connected' }
  | { code: 'failed'; detail: string };

export interface SyncStatus {
  running: boolean;
  last_ok: string | null;
  last_run: string | null;
  message: SyncMessage | null;
  next_run: string | null;
}

export type SyncStart = { status: 'started' | 'already_running' | 'not_connected' };

export type ImportCounts = Record<string, number>;

// ── Check-up report upload (crates/labscan, ai::lab_report) ──────────────────

/** One line read from the report; `bbox` is `[x, y, w, h]` as fractions of the page. */
export interface LabScanLine {
  page: number;
  text: string;
  bbox: [number, number, number, number];
}

export interface LabKnownTest {
  key: string;
  name: string;
  unit: string;
}

/** `lab_report_read`: what was read on this device. */
export interface LabScan {
  method: 'text_layer' | 'ocr';
  /** JPEG data URLs. */
  pages: { image: string; width: number; height: number }[];
  pages_skipped: number;
  lines: LabScanLine[];
  /** Everything read (for copying into the manual form). */
  text: string;
  /** Exactly what `lab_report_extract` sends: header lines removed. */
  ai_text: string;
  known_tests: LabKnownTest[];
}

export interface LabExtractedRow {
  key: string;
  name: string;
  value: number | null;
  unit: string;
  ref_low: number | null;
  ref_high: number | null;
  uncertain: boolean;
  reason: string;
}

export interface LabExtraction {
  collected_on: string | null;
  rows: LabExtractedRow[];
  model: string;
  cost_usd: number | null;
  tokens: AiTokens | null;
}

/** A row the user confirmed; `key` may be empty (derived from the name). */
export interface LabReviewedRow {
  key: string;
  name: string;
  value: number;
  unit: string;
  ref_low: number | null;
  ref_high: number | null;
}

/** Payload of 'data://changed': which writer changed the store. */
export interface DataChanged {
  source: 'sync' | 'garmin' | 'profile' | 'plan' | 'apple' | 'labs' | 'screening';
}

// ── AI coach (crates/ai, optional) ───────────────────────────────────────────

export type AiProvider = 'openrouter' | 'custom';

export interface AiSettings {
  /** The active provider has its key (and, for custom, a URL and a model). */
  configured: boolean;
  provider: AiProvider;
  /** OpenRouter model. */
  model: string;
  custom_base_url: string;
  custom_model: string;
  /** Custom endpoint's last connection test: plan proposals work (null = not tested since URL/model changed). */
  proposals_supported: boolean | null;
  openrouter_key: boolean;
  custom_key: boolean;
  share_conditions: boolean;
  consent: boolean;
}

export type AiSettingsInput = Pick<AiSettings, 'provider' | 'model' | 'custom_base_url' | 'custom_model' | 'share_conditions' | 'consent'>;

export interface AiKeyInfo {
  label: string | null;
  /** USD; null = unlimited. */
  limit_remaining: number | null;
  is_free_tier: boolean | null;
}

/** Token counts from a custom endpoint (shown instead of a cost); either may be missing. */
export interface AiTokens {
  prompt: number | null;
  completion: number | null;
}

export interface AiTestResult {
  /** OpenRouter only. */
  key: AiKeyInfo | null;
  model: string;
  cost_usd: number | null;
  /** Custom endpoint only. */
  tokens: AiTokens | null;
  /** Custom endpoint only: the test's plan proposal passed the app's checks. */
  proposals_supported: boolean | null;
}

export interface AiModel {
  id: string;
  name: string;
  prompt_usd_per_mtok: number;
  completion_usd_per_mtok: number;
  context_length: number | null;
}

export interface AiModelList {
  models: AiModel[];
  default_model: string;
  fetched_at: string;
  /** Refresh failed; an older copy. */
  stale: boolean;
}

export interface AiWeeklyReview {
  text_markdown: string;
  highlights: string[];
  model: string;
  cost_usd: number | null;
  /** Custom endpoint: token counts instead of a cost. */
  tokens: AiTokens | null;
  generated_at: string;
  /** Served from today's history (same provider, model, sharing and language; no new cost). */
  cached: boolean;
}

/** A review from the history. */
export interface AiSavedReview extends AiWeeklyReview {
  id: number;
  /** `YYYY-MM-DD` it was generated for. */
  day: string;
}

export interface AiAnswer {
  answer_markdown: string;
  /** Medical question: fixed "consult a doctor" answer. */
  refused: boolean;
  /** Emergency symptoms: fixed safety message, no model call. */
  emergency: boolean;
  /** null when no model was called. */
  model: string | null;
  cost_usd: number | null;
  tokens: AiTokens | null;
}

export interface AiChange {
  date: string;
  from_kind: string;
  to_kind: string;
  workout_key: string | null;
  reason: string;
}

export interface AiProposal {
  changes: AiChange[];
}

export interface AiViolation {
  code: string;
  date: string | null;
  message: string;
}

export interface AiProposalOutcome {
  proposal: AiProposal;
  valid: boolean;
  violations: AiViolation[];
  /** Set when the safety guard stopped the request (no model call). */
  refusal: string | null;
  emergency: boolean;
  model: string | null;
  cost_usd: number | null;
  tokens: AiTokens | null;
}

export interface AiDayBrief {
  kind: PlanKind;
  title: string;
  workout_key: string | null;
}

export interface AiDayDiff {
  date: string;
  before: AiDayBrief;
  after: AiDayBrief;
}

export type AiProposalState = 'pending' | 'cancelled' | { applied: AiDayDiff[] };

/** One stored chat item. */
export type AiItem = { id: number; thread_id: number; created_at: string } & (
  | { kind: 'user'; body: string }
  | { kind: 'answer'; body: AiAnswer }
  | { kind: 'proposal'; body: { outcome: AiProposalOutcome; state: AiProposalState } }
);

/** Items added by one question or plan-change request. */
export interface AiTurn {
  thread_id: number;
  items: AiItem[];
}

export interface AiThreadSummary {
  id: number;
  title: string;
  created_at: string;
  updated_at: string;
  message_count: number;
}

export interface AiThread {
  id: number;
  title: string;
  items: AiItem[];
}

// ── Errors ───────────────────────────────────────────────────────────────────

/** Backend error codes with their own text under `errors.*`; anything else shows the backend message. */
const ERROR_CODES = [
  'not_connected',
  'needs_login',
  'mfa_required',
  'bad_credentials',
  'rate_limited',
  'blocked',
  'session_dead',
  'no_mfa_pending',
  'network',
  'no_ride_zones',
  'not_found',
] as const;
type ErrorCode = (typeof ERROR_CODES)[number];
const isErrorCode = (c: string): c is ErrorCode => (ERROR_CODES as readonly string[]).includes(c);

export class ApiError extends Error {
  constructor(
    readonly code: string,
    message: string,
  ) {
    super(message);
    this.name = 'ApiError';
  }
}

/** Normalizes an invoke rejection (JSON string, object or Error) into an ApiError. */
function toApiError(err: unknown): ApiError {
  if (err instanceof ApiError) return err;
  let v: unknown = err;
  if (typeof v === 'string') {
    try {
      v = JSON.parse(v);
    } catch {
      return new ApiError('unknown', v as string);
    }
  }
  if (v && typeof v === 'object' && 'code' in v) {
    const { code, message } = v as { code: unknown; message?: unknown };
    return new ApiError(String(code), typeof message === 'string' ? message : String(code));
  }
  return new ApiError('unknown', err instanceof Error ? err.message : String(err));
}

/** Localized, user-facing text for any thrown value; `overrides` replace the text for specific codes. */
export function errorText(err: unknown, overrides?: Record<string, string>): string {
  const e = toApiError(err);
  return overrides?.[e.code] ?? (isErrorCode(e.code) ? i18n.t(`errors.${e.code}`) : e.message);
}

// ── Transport ────────────────────────────────────────────────────────────────

export const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    if (isTauri) return await invoke<T>(cmd, args);
    return (await devFallback(cmd, args ?? {})) as T;
  } catch (err) {
    throw toApiError(err);
  }
}

export type Unlisten = () => void;

/** Subscribes to a backend event; returns its unsubscribe function. */
export function onEvent<T extends SyncStatus | DataChanged>(name: 'sync://status' | 'data://changed', handler: (payload: T) => void): Unlisten {
  if (!isTauri) return devBus.on(name, handler as (p: unknown) => void);
  let unlisten: Unlisten | null = null;
  let disposed = false;
  listen<T>(name, (e) => handler(e.payload)).then((fn) => {
    if (disposed) fn();
    else unlisten = fn;
  });
  return () => {
    disposed = true;
    unlisten?.();
  };
}

/** Opens an http(s) URL in the system browser (a new tab in browser dev). */
export async function openExternal(url: string): Promise<void> {
  if (isTauri) await openUrl(url);
  else window.open(url, '_blank', 'noopener,noreferrer');
}

/** Native file picker; `null` when cancelled. */
export async function pickFile(title: string, extensions: string[]): Promise<string | null> {
  if (!isTauri) return window.prompt(`${title} (path)`)?.trim() || null;
  const picked = await open({ title, multiple: false, directory: false, filters: [{ name: title, extensions }] });
  return typeof picked === 'string' ? picked : null;
}

/** Print / Save as PDF. Inside the app the native print panel is needed (WKWebView ignores `window.print()`). */
export async function printPage(): Promise<void> {
  if (!isTauri) return window.print();
  await invoke('print_window');
}

// ── Commands ─────────────────────────────────────────────────────────────────

export const api = {
  onboardingStatus: () => call<OnboardingStatus>('onboarding_status'),

  garminLogin: (email: string, password: string) => call<LoginResult>('garmin_login', { email, password }),
  garminCompleteMfa: (code: string) => call<{ status: 'done' }>('garmin_complete_mfa', { code }),
  garminSetApiKey: (key: string) => call<{ status: 'done' }>('garmin_set_api_key', { key }),
  garminDisconnect: () => call<Record<string, never>>('garmin_disconnect'),

  /** Saved profile, or a pre-filled default when none is saved (see `onboarding_status.profile_set`). */
  profileGet: () => call<Profile>('profile_get'),
  profileSet: (profile: Profile) => call<unknown>('profile_set', { profile }),

  syncNow: () => call<SyncStart>('sync_now'),
  syncStatus: () => call<SyncStatus>('sync_status'),

  exerciseDashboard: (days: number) => call<ExerciseDashboard>('exercise_dashboard', { days }),
  /** Sets (true/false) or clears (null) the manual "strength the same day" tag of one run. */
  efficiencyTagSet: (activityId: string, strength: boolean | null) =>
    call<null>('efficiency_tag_set', { activity_id: activityId, strength }),
  doctorReport: (days: number) => call<DoctorReport>('doctor_report', { days }),
  recovery: (days: number) => call<Recovery>('recovery', { days }),

  /** ECG recordings of every source (Apple Watch, Garmin), newest first. */
  ecgList: (limit?: number) => call<EcgListItem[]>('ecg_list', { limit }),
  /** One recording's samples; rejects with code `not_found` when none are stored. */
  ecgWaveform: (source: string, recordedAt: string) => call<EcgWaveform>('ecg_waveform', { source, recorded_at: recordedAt }),

  planGet: () => call<PlanData>('plan_get'),
  planPushGarmin: () => call<PushResult>('plan_push_garmin'),

  sportGet: () => call<SportStatus>('sport_get'),
  /** Sets the primary Sport; `replacePlan` swaps the days after today for the new Sport's base plan. */
  sportSet: (sport: Sport, replacePlan: boolean) => call<SportChanged>('sport_set', { sport, replace_plan: replacePlan }),

  screeningStatus: () => call<ScreeningStatus>('screening_status'),
  /** `newSymptom`: reached through "report a new symptom" (ends the Clearance). */
  screeningSubmit: (answers: ScreeningAnswers, newSymptom = false) =>
    call<ScreeningUpdated>('screening_submit', { answers, new_symptom: newSymptom }),
  /** Doctor's OK dated `day` (YYYY-MM-DD). */
  screeningRecordClearance: (day: string) => call<ScreeningUpdated>('screening_record_clearance', { day }),

  importAppleExport: (path: string) => call<ImportCounts>('import_apple_export', { path }),
  importLabs: (path: string) => call<ImportCounts>('import_labs', { path }),
  labSummary: () => call<LabSummary | null>('lab_summary'),
  /** File extensions `labReportRead` accepts on this platform. */
  labReportExtensions: () => call<string[]>('lab_report_extensions'),
  /** Reads a check-up photo or PDF on this device; nothing is sent anywhere. */
  labReportRead: (path: string) => call<LabScan>('lab_report_read', { path }),
  /** Sends the header-stripped results text to the configured AI (key + consent required). */
  labReportExtract: (text: string) => call<LabExtraction>('lab_report_extract', { text }),
  /** Saves reviewed rows through the lab import (same tables as the JSON import). */
  labReportSave: (collectedOn: string, source: string, rows: LabReviewedRow[]) =>
    call<ImportCounts>('lab_report_save', { collected_on: collectedOn, source, rows }),

  aiSettingsGet: () => call<AiSettings>('ai_settings_get'),
  aiSettingsSet: (s: AiSettingsInput) => call<AiSettings>('ai_settings_set', { ...s }),
  /** Validates the key with OpenRouter, then stores it on this Mac (owner-only file). */
  aiSetKey: (key: string) => call<AiKeyInfo>('ai_set_key', { key }),
  aiClearKey: () => call<Record<string, never>>('ai_clear_key'),
  /** Stores the custom endpoint's key on this Mac (owner-only file); the connection test checks it. */
  aiSetCustomKey: (key: string) => call<AiSettings>('ai_set_custom_key', { key }),
  aiClearCustomKey: () => call<AiSettings>('ai_clear_custom_key'),
  /** Custom endpoint: one made-up plan-proposal request; records whether plan changes work. */
  aiTest: () => call<AiTestResult>('ai_test'),
  aiModels: (force = false) => call<AiModelList>('ai_models', { force }),
  /** Model ids from the custom endpoint's `/models`. */
  aiCustomModels: () => call<string[]>('ai_custom_models'),
  /** Generates this week's review, or serves today's from the history unless `force`. */
  aiWeeklyReview: (force = false) => call<AiWeeklyReview>('ai_weekly_review', { force }),
  /** Every saved review, newest first (no key needed). */
  aiReviews: () => call<AiSavedReview[]>('ai_reviews'),
  aiThreads: () => call<AiThreadSummary[]>('ai_threads'),
  aiThread: (id: number) => call<AiThread>('ai_thread', { id }),
  aiThreadDelete: (id: number) => call<Record<string, never>>('ai_thread_delete', { id }),
  /** Deletes every saved chat and review. */
  aiHistoryClear: () => call<Record<string, never>>('ai_history_clear'),
  /** Asks in `threadId` (a new thread when null); the question and answer are saved. */
  aiAsk: (question: string, threadId: number | null) => call<AiTurn>('ai_ask', { question, thread_id: threadId }),
  aiProposePlanChange: (requestText: string, threadId: number | null) =>
    call<AiTurn>('ai_propose_plan_change', { request_text: requestText, thread_id: threadId }),
  /** Applies a saved pending proposal (re-validated by the backend); never pushes to Garmin. */
  aiApplyProposal: (messageId: number) => call<AiItem>('ai_apply_proposal', { message_id: messageId }),
  aiProposalCancel: (messageId: number) => call<AiItem>('ai_proposal_cancel', { message_id: messageId }),

  /** Saved UI language, or null when never chosen. */
  uiLanguageGet: () => call<Lang | null>('ui_language_get'),
  /** Saves the UI language; the backend relabels the tray and answers AI calls in it. */
  uiLanguageSet: (lang: Lang) => call<Lang>('ui_language_set', { lang }),
};

/** True when the connection can upload workouts (needs a Garmin login, not just an API key). */
export const canPush = (g: GarminConnection | undefined) => g === 'login' || g === 'both';

// ── Browser-dev fallback ─────────────────────────────────────────────────────

const devBus = (() => {
  const handlers = new Map<string, Set<(p: unknown) => void>>();
  return {
    on(name: string, h: (p: unknown) => void): Unlisten {
      if (!handlers.has(name)) handlers.set(name, new Set());
      handlers.get(name)!.add(h);
      return () => handlers.get(name)?.delete(h);
    },
    emit(name: string, payload: unknown) {
      handlers.get(name)?.forEach((h) => h(payload));
    },
  };
})();

const MOCK_KEY = 'pulse.dev.mock';
/** Browser-dev stand-in for the backend `ui_language` setting. */
const DEV_LANG_KEY = 'pulse.dev.uiLanguage';

interface MockState {
  onboarding: OnboardingStatus;
  profile: Profile | null;
  /** Absent in sessions saved before Sports existed. */
  sport?: Sport;
  sync: SyncStatus;
}

function freshMock(onboarded: boolean): MockState {
  return {
    onboarding: onboarded
      ? { garmin: 'both', profile_set: true, plan_set: true, first_sync_done: true }
      : { garmin: 'none', profile_set: false, plan_set: true, first_sync_done: false },
    profile: null,
    sync: { running: false, last_ok: onboarded ? localIso(new Date()) : null, last_run: null, message: null, next_run: null },
  };
}

/** `?onboarding` in the URL starts the dev session at a fresh, unconnected state. */
function loadMock(): MockState {
  if (new URLSearchParams(window.location.search).has('onboarding')) return freshMock(false);
  try {
    const raw = sessionStorage.getItem(MOCK_KEY);
    if (raw) return JSON.parse(raw) as MockState;
  } catch {
    /* fresh below */
  }
  return freshMock(true);
}

let mock: MockState | null = null;
const mockState = () => (mock ??= loadMock());
const saveMock = () => sessionStorage.setItem(MOCK_KEY, JSON.stringify(mockState()));

function localIso(d: Date): string {
  const p = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}

/** Health data lives in the app's database; the browser has none. */
function needsApp(cmd: string): never {
  throw new ApiError('browser_dev', `${cmd} needs the Pulse Run app (cargo tauri dev)`);
}

function delay(ms: number): Promise<void> {
  const { promise, resolve } = Promise.withResolvers<void>();
  setTimeout(resolve, ms);
  return promise;
}
const DEFAULT_PROFILE: Profile = {
  display_name: '',
  birth_date: '',
  conditions: [],
  medications: [],
  hr_zones: { easy: [115, 128], talk_test_break: 135, very_hard: 150, stop_alert: 150 },
  alert_high: 133,
};

/** Browser-dev stand-in for `pulse_core::sport::status`. */
function mockSportStatus(s: MockState): SportStatus {
  const p = s.profile ?? DEFAULT_PROFILE;
  const run: SportZones = { easy_low: p.hr_zones.easy[0], easy_high: p.hr_zones.easy[1], alert_high: p.alert_high, stop: p.hr_zones.stop_alert };
  const r = p.ride_zones;
  const ride: SportZones | null = !r
    ? null
    : r.same_as_run
      ? run
      : r.easy && r.alert_high && r.stop_alert && r.source?.test && r.source.date
        ? { easy_low: r.easy[0], easy_high: r.easy[1], alert_high: r.alert_high, stop: r.stop_alert }
        : null;
  return { primary: s.sport ?? 'run', chosen: s.sport != null, run_zones: run, ride_zones: ride };
}

function startMockSync(): SyncStart {
  const s = mockState();
  if (s.sync.running) return { status: 'already_running' };
  if (s.onboarding.garmin === 'none') return { status: 'not_connected' };
  s.sync = { ...s.sync, running: true, last_run: localIso(new Date()), message: { code: 'running' } };
  devBus.emit('sync://status', s.sync);
  setTimeout(() => {
    const now = localIso(new Date());
    s.sync = { running: false, last_run: now, last_ok: now, message: null, next_run: null };
    s.onboarding.first_sync_done = true;
    saveMock();
    devBus.emit('sync://status', s.sync);
    devBus.emit('data://changed', { source: 'sync' } satisfies DataChanged);
  }, 2500);
  saveMock();
  return { status: 'started' };
}

const MOCK_ECG_CLASSES = ['Atrial Fibrillation', 'Sinus Rhythm', 'Sinus Rhythm', 'Atrial Fibrillation', 'Inconclusive', 'Sinus Rhythm', 'Atrial Fibrillation', 'Atrial Fibrillation', 'Sinus Rhythm', 'Atrial Fibrillation', 'Sinus Rhythm', 'Atrial Fibrillation', 'Sinus Rhythm', 'Atrial Fibrillation'];

function hashString(s: string): number {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return h >>> 0;
}

/**
 * Synthetic recordings, newest first. `?ecg=empty` lists none; `?ecg=nowaveform` lists recordings
 * imported before waveforms were stored; otherwise the three oldest lack a waveform.
 */
function mockEcgList(): EcgListItem[] {
  const mode = new URLSearchParams(window.location.search).get('ecg');
  if (mode === 'empty') return [];
  const base = new Date();
  base.setHours(7, 30, 0, 0);
  return MOCK_ECG_CLASSES.map((classification, i) => ({
    source: i % 4 === 1 ? 'garmin' : 'apple',
    recorded_at: localIso(new Date(base.getTime() - (i * 3 + 1) * 86_400_000 + (i % 3) * 3_600_000)),
    classification,
    device: i % 4 === 1 ? 'fenix 9 Pro - 51 mm' : 'Watch7,9',
    has_waveform: mode !== 'nowaveform' && i < MOCK_ECG_CLASSES.length - 3,
  }));
}

async function devFallback(cmd: string, args: Record<string, unknown>): Promise<unknown> {
  const s = mockState();
  switch (cmd) {
    case 'exercise_dashboard':
    case 'doctor_report':
    case 'plan_get':
    case 'recovery':
    case 'lab_summary':
    case 'lab_report_read':
    case 'lab_report_extract':
    case 'lab_report_save':
      return needsApp(cmd);
    case 'ecg_list':
      return mockEcgList().slice(0, typeof args.limit === 'number' ? args.limit : undefined);
    case 'ecg_waveform': {
      const item = mockEcgList().find((e) => e.source === args.source && e.recorded_at === args.recorded_at);
      if (!item?.has_waveform) throw new ApiError('not_found', `no ECG waveform at ${String(args.recorded_at)}`);
      await delay(120);
      const garmin = item.source === 'garmin';
      const samples = syntheticEcg(hashString(item.recorded_at), ecgGroup(item.classification) === 'af');
      return {
        source: item.source,
        recorded_at: item.recorded_at,
        classification: item.classification,
        lead: 'Lead I',
        sample_rate_hz: SYNTHETIC_RATE_HZ,
        unit: garmin ? 'mV' : 'µV',
        samples: garmin ? samples.map((v) => v / 1000) : samples,
      } satisfies EcgWaveform;
    }
    case 'lab_report_extensions':
      return ['pdf', 'jpg', 'jpeg', 'png'];
    case 'onboarding_status':
      await delay(150);
      return { ...s.onboarding };
    case 'garmin_login':
      await delay(600);
      if (!String(args.email).includes('@') || !args.password) throw new ApiError('bad_credentials', 'bad credentials');
      return { status: 'mfa_required', method: 'email' };
    case 'garmin_complete_mfa':
      await delay(500);
      if (String(args.code) === '000000') throw new ApiError('bad_credentials', 'wrong code');
      s.onboarding.garmin = s.onboarding.garmin === 'api_key' ? 'both' : 'login';
      saveMock();
      startMockSync(); // connecting auto-starts a sync, like the backend
      return { status: 'done' };
    case 'garmin_set_api_key':
      await delay(400);
      if (String(args.key).trim().length < 8) throw new ApiError('invalid', 'API key too short');
      s.onboarding.garmin = s.onboarding.garmin === 'login' ? 'both' : 'api_key';
      saveMock();
      startMockSync();
      return { status: 'done' };
    case 'garmin_disconnect':
      s.onboarding.garmin = 'none';
      saveMock();
      return {};
    case 'profile_get':
      return s.profile ?? DEFAULT_PROFILE;
    case 'profile_set':
      s.profile = args.profile as Profile;
      s.onboarding.profile_set = true;
      saveMock();
      devBus.emit('data://changed', { source: 'profile' } satisfies DataChanged);
      return {};
    case 'sport_get':
      return mockSportStatus(s);
    case 'sport_set': {
      const sport = args.sport as Sport;
      if (sport === 'ride' && args.replace_plan && !mockSportStatus(s).ride_zones) throw new ApiError('no_ride_zones', 'no ride HR zones in the profile');
      s.sport = sport;
      saveMock();
      return { status: mockSportStatus(s), plan_replaced: false, plan_seeded: false } satisfies SportChanged;
    }
    case 'sync_now':
      return startMockSync();
    case 'sync_status':
      return { ...s.sync };
    case 'plan_push_garmin':
      // Never pushes to the real Garmin account from the browser.
      await delay(800);
      if (s.onboarding.garmin === 'none') throw new ApiError('not_connected', 'not connected');
      if (!canPush(s.onboarding.garmin)) throw new ApiError('needs_login', 'login required');
      return { uploaded: 0, replaced: 0, reused: 4, scheduled: 0, unscheduled: 0, already_scheduled: 9 } satisfies PushResult;
    case 'import_apple_export':
    case 'import_labs':
      await delay(600);
      return cmd === 'import_labs' ? { panels: 1, results: 12 } : { metrics: 1240, workouts: 32, sleep: 60, ecg: 4 };
    case 'ui_language_get': {
      const v = localStorage.getItem(DEV_LANG_KEY);
      return isLang(v) ? v : null;
    }
    case 'ui_language_set':
      if (!isLang(args.lang)) throw new ApiError('invalid', `unknown language ${String(args.lang)}`);
      localStorage.setItem(DEV_LANG_KEY, args.lang);
      return args.lang;
    case 'screening_status':
    case 'screening_submit':
    case 'screening_record_clearance':
      return screeningDevFallback(cmd, args);
    case 'ai_settings_get':
    case 'ai_settings_set':
    case 'ai_set_key':
    case 'ai_clear_key':
    case 'ai_set_custom_key':
    case 'ai_clear_custom_key':
    case 'ai_custom_models':
    case 'ai_test':
    case 'ai_models':
    case 'ai_weekly_review':
    case 'ai_reviews':
    case 'ai_threads':
    case 'ai_thread':
    case 'ai_thread_delete':
    case 'ai_history_clear':
    case 'ai_ask':
    case 'ai_propose_plan_change':
    case 'ai_apply_proposal':
    case 'ai_proposal_cancel':
      return aiDevFallback(cmd, args);
    default:
      throw new ApiError('unknown', `No dev fallback for ${cmd}`);
  }
}

// Browser-dev Screening: keeps answers in memory and follows the ACSM branches roughly (no
// 12-month expiry), so the blocking result and the doctor's OK can be exercised.
let screeningMock: ScreeningStatus = {
  latest: null,
  clearance: null,
  next_due: null,
  decision: {
    outcome: null, reason: null, headline: null, counted_symptoms: [], cleared: false, cleared_for_outcome: false,
    plan_allowed: false, push_allowed: true, max_intensity: null, strides_allowed: false, advice: [], rescreen: 'never_screened',
  },
};

function mockDecision(latest: ScreeningRecord, clearance: ClearanceInfo | null): ScreeningDecision {
  const a = latest.answers;
  const counted = a.symptoms.filter((s) => s !== 'palp_known_af');
  const disease = a.conditions.length > 0;
  const outcome: ScreeningOutcome = counted.length
    ? a.active ? 'stop_and_see' : 'before_any'
    : disease ? (a.active ? 'before_vigorous' : 'before_any') : 'none';
  const reason = `${a.active ? 'active' : 'inactive'}_${counted.length ? 'symptoms' : disease ? 'disease' : 'healthy'}` as ScreeningReason;
  const cleared = !!clearance && (counted.length === 0 || clearance.day >= latest.day);
  const blocked = (outcome === 'stop_and_see' || outcome === 'before_any') && !cleared;
  const headline: ScreeningHeadline = blocked
    ? outcome === 'stop_and_see' ? 'stop' : 'see_doctor_first'
    : outcome === 'before_vigorous' && !cleared ? 'moderate' : cleared && outcome !== 'none' ? 'cleared' : 'ok';
  return {
    outcome, reason, headline, counted_symptoms: counted, cleared: !!clearance, cleared_for_outcome: cleared,
    plan_allowed: !blocked, push_allowed: !blocked, max_intensity: blocked ? null : a.intensity,
    strides_allowed: !blocked && (outcome === 'none' || cleared), advice: a.advisory, rescreen: null,
  };
}

async function screeningDevFallback(cmd: string, args: Record<string, unknown>): Promise<unknown> {
  await delay(200);
  const today = localIso(new Date()).slice(0, 10);
  if (cmd === 'screening_submit') {
    const answers = args.answers as ScreeningAnswers;
    const latest: ScreeningRecord = { id: (screeningMock.latest?.id ?? 0) + 1, day: today, answers, outcome: 'none', new_symptom: !!args.new_symptom };
    const decision = mockDecision(latest, screeningMock.clearance);
    screeningMock = { ...screeningMock, latest: { ...latest, outcome: decision.outcome ?? 'none' }, decision };
  } else if (cmd === 'screening_record_clearance') {
    const day = String(args.day);
    const clearance = { day, expires: day, valid: true, expired: false, symptoms_changed: false };
    screeningMock = { ...screeningMock, clearance, decision: screeningMock.latest ? mockDecision(screeningMock.latest, clearance) : screeningMock.decision };
  }
  if (cmd === 'screening_status') return screeningMock;
  devBus.emit('data://changed', { source: 'screening' } satisfies DataChanged);
  return { status: screeningMock, plan_seeded: false } satisfies ScreeningUpdated;
}

// Browser-dev AI coach: never calls an AI endpoint; answers canned data so the UI states can be exercised.
type AiMockThread = Omit<AiThreadSummary, 'message_count'> & { items: AiItem[] };

const aiMock: { settings: AiSettings; threads: AiMockThread[]; reviews: AiSavedReview[]; nextId: number } = {
  threads: [],
  reviews: [],
  nextId: 1,
  settings: {
    configured: false,
    provider: 'openrouter',
    model: 'anthropic/claude-haiku-4.5',
    custom_base_url: '',
    custom_model: '',
    proposals_supported: null,
    openrouter_key: false,
    custom_key: false,
    share_conditions: false,
    consent: false,
  },
};

function aiMockView(s: AiSettings): AiSettings {
  s.configured = s.provider === 'openrouter' ? s.openrouter_key : s.custom_key && !!s.custom_base_url && !!s.custom_model;
  return { ...s };
}

/** Saves a user turn and its reply like the backend: in `threadId`, or a new thread titled after the text. */
function aiMockAppend(threadId: unknown, text: string, reply: Pick<AiItem, 'kind' | 'body'>): AiTurn {
  const now = new Date().toISOString();
  let thread = aiMock.threads.find((x) => x.id === threadId);
  if (threadId != null && !thread) throw new ApiError('invalid', 'conversation not found');
  const q = text.trim();
  if (!thread) {
    const title = q.replace(/\s+/g, ' ');
    thread = { id: aiMock.nextId++, title: title.length > 60 ? `${title.slice(0, 59).trimEnd()}…` : title, created_at: now, updated_at: now, items: [] };
    aiMock.threads.push(thread);
  }
  const id = thread.id;
  const items = [{ kind: 'user', body: q }, reply].map((it) => ({ ...it, id: aiMock.nextId++, thread_id: id, created_at: now }) as AiItem);
  thread.items.push(...items);
  thread.updated_at = now;
  // Copies, like the JSON a real command answers: the query cache must not share the mock's objects.
  return structuredClone({ thread_id: id, items });
}

function aiMockSettle(messageId: unknown, state: AiProposalState): AiItem {
  const it = aiMock.threads.flatMap((x) => x.items).find((x) => x.id === messageId);
  if (!it || it.kind !== 'proposal') throw new ApiError('invalid', 'proposal not found');
  if (it.body.state !== 'pending') throw new ApiError('invalid', 'this proposal was already applied or cancelled');
  it.body = { ...it.body, state };
  return structuredClone(it);
}

async function aiDevFallback(cmd: string, args: Record<string, unknown>): Promise<unknown> {
  const s = aiMock.settings;
  await delay(cmd === 'ai_settings_get' ? 50 : 500);
  const custom = s.provider === 'custom';
  const tokens = custom ? { prompt: 1800, completion: 240 } : null;
  const cost = (usd: number) => (custom ? null : usd);
  // History needs no key or consent.
  switch (cmd) {
    case 'ai_reviews':
      return [...aiMock.reviews];
    case 'ai_threads':
      return aiMock.threads
        .map(({ items, ...t }) => ({ ...t, message_count: items.length }) satisfies AiThreadSummary)
        .sort((a, b) => b.updated_at.localeCompare(a.updated_at) || b.id - a.id);
    case 'ai_thread': {
      const t = aiMock.threads.find((x) => x.id === args.id);
      if (!t) throw new ApiError('invalid', 'conversation not found');
      return structuredClone({ id: t.id, title: t.title, items: t.items }) satisfies AiThread;
    }
    case 'ai_thread_delete':
      aiMock.threads = aiMock.threads.filter((x) => x.id !== args.id);
      return {};
    case 'ai_history_clear':
      aiMock.threads = [];
      aiMock.reviews = [];
      return {};
    case 'ai_proposal_cancel':
      return aiMockSettle(args.message_id, 'cancelled');
    case 'ai_apply_proposal': {
      const it = aiMock.threads.flatMap((x) => x.items).find((x) => x.id === args.message_id);
      const changes = it?.kind === 'proposal' ? it.body.outcome.proposal.changes : [];
      return aiMockSettle(args.message_id, {
        applied: changes.map((c) => ({
          date: c.date,
          before: { kind: c.from_kind as PlanKind, title: '', workout_key: null },
          after: { kind: c.to_kind as PlanKind, title: '', workout_key: c.workout_key },
        })),
      });
    }
  }
  // Mirrors the code-side guard: the fixed answer comes before any setup check.
  if (cmd === 'ai_ask' && /chest pain/i.test(String(args.question))) {
    const answer: AiAnswer = { answer_markdown: '(dev mock) **Stop exercising now.** Call 1669 if symptoms continue.', refused: true, emergency: true, model: null, cost_usd: null, tokens: null };
    return aiMockAppend(args.thread_id, String(args.question), { kind: 'answer', body: answer });
  }
  switch (cmd) {
    case 'ai_settings_get':
      return aiMockView(s);
    case 'ai_settings_set': {
      const url = String(args.custom_base_url ?? '').trim().replace(/\/+$/, '');
      if (url && !/^https:\/\/[^/?#@]+|^http:\/\/(localhost|127\.0\.0\.1|\[::1\])(:\d+)?(\/|$)/.test(url)) throw new ApiError('invalid', 'base URL: https:// is required');
      const model = String(args.custom_model ?? '').trim();
      if (url !== s.custom_base_url || model !== s.custom_model) s.proposals_supported = null;
      const host = (p: unknown, u: string) => (p === 'openrouter' ? 'openrouter.ai' : u ? new URL(u).host : '');
      const consent = host(args.provider, url) === host(s.provider, s.custom_base_url) && !!args.consent;
      Object.assign(s, { provider: args.provider, model: args.model, custom_base_url: url, custom_model: model, share_conditions: args.share_conditions, consent });
      return aiMockView(s);
    }
    case 'ai_set_key':
      if (String(args.key).trim().length < 20) throw new ApiError('invalid', 'key too short');
      s.openrouter_key = true;
      return { label: 'sk-or-v1-dev…', limit_remaining: null, is_free_tier: false } satisfies AiKeyInfo;
    case 'ai_clear_key':
      s.openrouter_key = false;
      return {};
    case 'ai_set_custom_key':
      if (!String(args.key).trim()) throw new ApiError('invalid', 'empty key');
      s.custom_key = true;
      return aiMockView(s);
    case 'ai_clear_custom_key':
      s.custom_key = false;
      return aiMockView(s);
    case 'ai_custom_models':
      if (!s.custom_base_url || !s.custom_key) throw new ApiError('ai_not_configured', 'no custom URL or key');
      if (s.custom_base_url.includes('localhost')) throw new ApiError('ai_api', '(dev mock) /models not available');
      return ['gpt-4.1', 'gpt-4.1-mini'];
    case 'ai_test':
      if (!aiMockView(s).configured) throw new ApiError('ai_not_configured', 'no key');
      if (custom) {
        // Mirrors 9router's Codex models, which drop response_format.
        s.proposals_supported = !s.custom_model.includes('codex');
        return { key: null, model: s.custom_model, cost_usd: null, tokens: { prompt: 1400, completion: 50 }, proposals_supported: s.proposals_supported } satisfies AiTestResult;
      }
      return { key: { label: 'sk-or-v1-dev…', limit_remaining: null, is_free_tier: false }, model: s.model, cost_usd: 0.000004, tokens: null, proposals_supported: null } satisfies AiTestResult;
    case 'ai_models':
      return {
        models: [
          { id: 'anthropic/claude-haiku-4.5', name: 'Anthropic: Claude Haiku 4.5', prompt_usd_per_mtok: 1, completion_usd_per_mtok: 5, context_length: 200000 },
          { id: 'openai/gpt-4.1-mini', name: 'OpenAI: GPT-4.1 Mini', prompt_usd_per_mtok: 0.4, completion_usd_per_mtok: 1.6, context_length: 1047576 },
        ],
        default_model: 'anthropic/claude-haiku-4.5',
        fetched_at: new Date().toISOString(),
        stale: false,
      } satisfies AiModelList;
  }
  if (!aiMockView(s).configured) throw new ApiError('ai_not_configured', 'no key');
  if (!s.consent) throw new ApiError('ai_no_consent', 'no consent');
  const model = custom ? s.custom_model : s.model;
  switch (cmd) {
    case 'ai_weekly_review': {
      const day = localIso(new Date()).slice(0, 10);
      const hit = aiMock.reviews.find((r) => r.day === day && r.model === model);
      if (hit && !args.force) return { ...hit, cached: true } satisfies AiWeeklyReview;
      const review: AiSavedReview = {
        id: aiMock.nextId++,
        day,
        text_markdown: '### Overview\n(dev mock) **3 runs** this week, average HR under the cap.\n\n### Next week\n- Stick to the plan\n- Get 7 h of sleep',
        highlights: ['(dev mock) HR stayed under the cap every run', 'Cadence improved slightly'],
        model,
        cost_usd: cost(0.0021),
        tokens,
        generated_at: new Date().toISOString(),
        cached: false,
      };
      aiMock.reviews.unshift(review);
      return review satisfies AiWeeklyReview;
    }
    case 'ai_ask': {
      const answer: AiAnswer = { answer_markdown: `(dev mock) Answer to: **${String(args.question)}**`, refused: false, emergency: false, model, cost_usd: cost(0.0009), tokens };
      return aiMockAppend(args.thread_id, String(args.question), { kind: 'answer', body: answer });
    }
    case 'ai_propose_plan_change': {
      if (custom && s.proposals_supported !== true) throw new ApiError('ai_proposals_unsupported', 'proposal test not passed');
      const outcome: AiProposalOutcome = {
        proposal: { changes: [{ date: localIso(new Date()).slice(0, 10), from_kind: 'walk', to_kind: 'rest', workout_key: null, reason: '(dev mock) extra rest' }] },
        valid: true,
        violations: [],
        refusal: null,
        emergency: false,
        model,
        cost_usd: cost(0.0015),
        tokens,
      };
      return aiMockAppend(args.thread_id, String(args.request_text), { kind: 'proposal', body: { outcome, state: 'pending' } });
    }
    default:
      throw new ApiError('unknown', `No dev fallback for ${cmd}`);
  }
}
