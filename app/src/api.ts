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

// ── Shared ───────────────────────────────────────────────────────────────────

export type PlanKind = 'rest' | 'walk' | 'strength' | 'run' | 'long' | 'test';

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
  kind: 'warmup' | 'run' | 'walk' | 'cooldown' | 'other';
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
  latest_ecg: { recorded_at: string; classification: string } | null;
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

export interface EfficiencyPoint {
  date: string;
  activity_id: string;
  pace_sec_per_km: number | null;
  avg_hr: number | null;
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
  who_targets: { good: number; best: number; too_much: number };
  today: ExerciseToday;
  daily: DailyPoint[];
  weekly: WeekSummary[];
  workouts: ExerciseWorkout[];
  efficiency: EfficiencyPoint[];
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

export interface HrZones {
  easy: [number, number];
  talk_test_break: number;
  very_hard?: number;
  stop_alert: number;
}

export interface Profile {
  display_name: string;
  birth_date: string;
  conditions: string[];
  medications: Medication[];
  hr_zones: HrZones;
  /** Watch HR alert ceiling for running steps. */
  alert_high: number;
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
  };
  totals: {
    sessions: number;
    total_min: number;
    run_min: number;
    walk_min: number;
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
}

export interface PlanData {
  days: PlanDay[];
  workouts: WorkoutDef[];
}

export interface PushResult {
  uploaded: number;
  replaced: number;
  reused: number;
  scheduled: number;
  unscheduled: number;
  already_scheduled: number;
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

/** Payload of 'data://changed': which writer changed the store. */
export interface DataChanged {
  source: 'sync' | 'garmin' | 'profile' | 'plan' | 'apple' | 'labs';
}

// ── AI coach (crates/ai, optional) ───────────────────────────────────────────

export interface AiSettings {
  /** An OpenRouter key is stored. */
  configured: boolean;
  model: string;
  share_conditions: boolean;
  consent: boolean;
}

export interface AiKeyInfo {
  label: string | null;
  /** USD; null = unlimited. */
  limit_remaining: number | null;
  is_free_tier: boolean | null;
}

export interface AiTestResult {
  key: AiKeyInfo;
  model: string;
  cost_usd: number | null;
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
  generated_at: string;
  cached: boolean;
}

export interface AiChatMessage {
  role: 'user' | 'assistant';
  content: string;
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
  doctorReport: (days: number) => call<DoctorReport>('doctor_report', { days }),
  recovery: (days: number) => call<Recovery>('recovery', { days }),

  planGet: () => call<PlanData>('plan_get'),
  planPushGarmin: () => call<PushResult>('plan_push_garmin'),

  importAppleExport: (path: string) => call<ImportCounts>('import_apple_export', { path }),
  importLabs: (path: string) => call<ImportCounts>('import_labs', { path }),
  labSummary: () => call<LabSummary | null>('lab_summary'),

  aiSettingsGet: () => call<AiSettings>('ai_settings_get'),
  aiSettingsSet: (s: Omit<AiSettings, 'configured'>) => call<AiSettings>('ai_settings_set', { ...s }),
  /** Validates the key with OpenRouter, then stores it on this Mac (owner-only file). */
  aiSetKey: (key: string) => call<AiKeyInfo>('ai_set_key', { key }),
  aiClearKey: () => call<Record<string, never>>('ai_clear_key'),
  aiTest: () => call<AiTestResult>('ai_test'),
  aiModels: (force = false) => call<AiModelList>('ai_models', { force }),
  /** Generates (or serves today's cached) review; `cachedOnly` never calls the model and may answer null. */
  aiWeeklyReview: (opts: { force?: boolean; cachedOnly?: boolean } = {}) =>
    call<AiWeeklyReview | null>('ai_weekly_review', { force: !!opts.force, cached_only: !!opts.cachedOnly }),
  aiAsk: (question: string, history: AiChatMessage[]) => call<AiAnswer>('ai_ask', { question, history }),
  aiProposePlanChange: (requestText: string) => call<AiProposalOutcome>('ai_propose_plan_change', { request_text: requestText }),
  /** Re-validated and saved by the backend; never pushes to Garmin. */
  aiApplyProposal: (proposal: AiProposal) => call<AiDayDiff[]>('ai_apply_proposal', { proposal }),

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

async function devFallback(cmd: string, args: Record<string, unknown>): Promise<unknown> {
  const s = mockState();
  switch (cmd) {
    case 'exercise_dashboard':
    case 'doctor_report':
    case 'plan_get':
    case 'recovery':
    case 'lab_summary':
      return needsApp(cmd);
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
    case 'ai_settings_get':
    case 'ai_settings_set':
    case 'ai_set_key':
    case 'ai_clear_key':
    case 'ai_test':
    case 'ai_models':
    case 'ai_weekly_review':
    case 'ai_ask':
    case 'ai_propose_plan_change':
    case 'ai_apply_proposal':
      return aiDevFallback(cmd, args);
    default:
      throw new ApiError('unknown', `No dev fallback for ${cmd}`);
  }
}

// Browser-dev AI coach: never calls OpenRouter; answers canned data so the UI states can be exercised.
const aiMock: { settings: AiSettings } = {
  settings: { configured: false, model: 'anthropic/claude-haiku-4.5', share_conditions: false, consent: false },
};

async function aiDevFallback(cmd: string, args: Record<string, unknown>): Promise<unknown> {
  const s = aiMock.settings;
  await delay(cmd === 'ai_settings_get' ? 50 : 500);
  switch (cmd) {
    case 'ai_settings_get':
      return { ...s };
    case 'ai_settings_set':
      Object.assign(s, { model: args.model, share_conditions: args.share_conditions, consent: args.consent });
      return { ...s };
    case 'ai_set_key':
      if (String(args.key).trim().length < 20) throw new ApiError('invalid', 'key too short');
      s.configured = true;
      return { label: 'sk-or-v1-dev…', limit_remaining: null, is_free_tier: false } satisfies AiKeyInfo;
    case 'ai_clear_key':
      s.configured = false;
      return {};
    case 'ai_test':
      if (!s.configured) throw new ApiError('ai_not_configured', 'no key');
      return { key: { label: 'sk-or-v1-dev…', limit_remaining: null, is_free_tier: false }, model: s.model, cost_usd: 0.000004 } satisfies AiTestResult;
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
  if (!s.configured) throw new ApiError('ai_not_configured', 'no key');
  if (!s.consent) throw new ApiError('ai_no_consent', 'no consent');
  switch (cmd) {
    case 'ai_weekly_review':
      if (args.cached_only) return null;
      return {
        text_markdown: '### Overview\n(dev mock) **3 runs** this week, average HR under the cap.\n\n### Next week\n- Stick to the plan\n- Get 7 h of sleep',
        highlights: ['(dev mock) HR stayed under the cap every run', 'Cadence improved slightly'],
        model: s.model,
        cost_usd: 0.0021,
        generated_at: new Date().toISOString(),
        cached: !args.force,
      } satisfies AiWeeklyReview;
    case 'ai_ask':
      return { answer_markdown: `(dev mock) Answer to: **${String(args.question)}**`, refused: false, emergency: false, model: s.model, cost_usd: 0.0009 } satisfies AiAnswer;
    case 'ai_propose_plan_change':
      return {
        proposal: { changes: [{ date: localIso(new Date()).slice(0, 10), from_kind: 'walk', to_kind: 'rest', workout_key: null, reason: '(dev mock) extra rest' }] },
        valid: true,
        violations: [],
        refusal: null,
        emergency: false,
        model: s.model,
        cost_usd: 0.0015,
      } satisfies AiProposalOutcome;
    case 'ai_apply_proposal': {
      const changes = (args.proposal as AiProposal).changes;
      return changes.map((c) => ({
        date: c.date,
        before: { kind: c.from_kind as PlanKind, title: '', workout_key: null },
        after: { kind: c.to_kind as PlanKind, title: '', workout_key: c.workout_key },
      })) satisfies AiDayDiff[];
    }
    default:
      throw new ApiError('unknown', `No dev fallback for ${cmd}`);
  }
}
