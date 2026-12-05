# Pulse Run — Visual Identity (MASTER)

Source of truth for the dashboard's look. Style: **Swiss minimalism for performance data** —
neutral surfaces, one brand color, color only when it carries meaning.
(UI Pro Max recommended "Minimalism & Swiss Style" for dashboards; its red palette and Bebas Neue
were not adopted: Bebas has no Thai glyphs and the brand stays orange.)

## Rules
1. **One brand color.** Signal Orange marks the primary action, the active tab, and *the athlete's current data*.
   Nothing else is orange.
2. **Color = meaning.** Status colors only for state (within cap / near / over, good / fair / poor).
   Never decorative, never per-category rainbow.
3. **Max two data hues per chart**: effort (orange) and recovery (blue). Everything else is neutral gray;
   distinguish further series by line style (solid / dashed / dotted) and direct labels, not new hues.
4. **Flat surfaces.** No glassmorphism, no gradients on buttons or text, no glows, no animated background.
   1px borders, minimal shadow.
5. **Motion is subtle and purposeful**: entrance stagger, count-up of key numbers, gauge/ring draw,
   three.js form visualisation. Everything respects `prefers-reduced-motion`.
6. Components use CSS variables / `THEMES` tokens only — **no raw hex in components**.

## Color tokens
| Token | Dark | Light | Use |
|---|---|---|---|
| `--bg` | `#0E0F11` | `#F6F6F4` | page |
| `--surface` | `#16181C` | `#FFFFFF` | cards |
| `--surface-2` | `#1D2025` | `#F0F0EE` | table header, hover, inputs |
| `--border` | `#2A2E35` | `#E4E4E1` | 1px lines |
| `--text` | `#F2F3F5` | `#111317` | primary text |
| `--text-muted` | `#9AA1AC` | `#5B6270` | secondary text |
| `--text-subtle` | `#6B7280` | `#8A909A` | captions, axis ticks |
| `--brand` | `#FF5A1F` | `#E8480F` | primary action, active, current-run series |
| `--on-brand` | `#111317` | `#FFFFFF` | text on brand fill |
| `--data-recovery` | `#5B8DEF` | `#2F6BD8` | sleep, HRV, RHR, recovery series |
| `--data-neutral` | `#8B929C` | `#9AA0A8` | comparison / previous / secondary series |
| `--good` | `#2BB673` | `#14935A` | within cap, done, good zone |
| `--warn` | `#E0A100` | `#B57F00` | near cap, fair zone |
| `--bad` | `#E5484D` | `#D1343A` | over cap, missed, poor zone, AF |

Sequential ramps (derived, not new hues):
- **Effort ramp** (HR zones Z1→Z5): `--data-neutral` → brand at 40% → 70% → 100% → `--bad`.
- **Recovery ramp** (sleep: awake → light → REM → deep): `--data-neutral` → recovery at 45% → 75% → 100%.
- **Form quality** (Garmin running-dynamics bands): purple/blue → `--good`, green → `--data-neutral`
  ("average"), orange → `--warn`, red → `--bad`. Keep Garmin's percentile text label.

ECG paper (`--ecg-paper`, `--ecg-grid-minor`, `--ecg-grid-major`, `--ecg-trace`): the one place a red/pink grid is
used, because it is standard ECG paper (1 mm and 5 mm squares at 25 mm/s, 10 mm/mV). Derived from `--bad`
and `--surface`, so it follows the theme; the trace is `--text`. Classification chips reuse `--good` (Sinus),
`--bad` (AF) and `--warn` (anything else).

Source distinction (Garmin vs Apple): same hue, **solid vs dashed** line + legend label.

## Typography
- Numbers, KPI values, small caps labels: **Barlow Condensed** 600/700, tabular numerals.
- Body and all Thai text: **IBM Plex Sans Thai** 400/500/600.
- Scale: 12 caption · 14 body · 16 emphasis · 20 card title · 28 section number · 40 hero number. Line height 1.5 body.

## Language
- UI is Thai or English (Settings → Display, or onboarding step 1); switching is instant. Saved as
  the backend setting `ui_language` (`th`/`en`), which also drives the tray, notifications and AI
  replies. First launch follows the system locale (Thai → `th`, anything else → `en`).
- Every UI string lives in `app/src/locales/{th,en}.json` (sections: common, nav, today, recovery, ecg,
  plan, doctor, settings, onboarding, form, ai, errors); keys are type-checked. `locales.test.ts`
  fails on mismatched keys, empty values or Thai literals in `.ts/.tsx` outside comments.
- Format dates, numbers, pace and durations with `app/src/i18n/format.ts` (Thai: `th-TH`, Buddhist
  era, e.g. `26 พ.ย. 69`; English: `en-GB`, `26 Nov 2026`). Units: `/กม.` vs `/km`, `ชม.` vs `h`.
- Domain terms stay in English in both languages: Cadence, GCT, VO, VR, HR, Zone 2, readiness.
  User data (plan titles, notes, lab names) is shown as stored.

## Shape & spacing
- Radius: 8 (controls) · 12 (cards) · 999 (chips).
- Spacing: 8px grid (8/12/16/24/32).
- Shadow: none on cards in dark; `0 1px 2px rgba(0,0,0,.06)` in light.
- Focus: 2px `--brand` outline, 2px offset. Targets ≥ 40px.
