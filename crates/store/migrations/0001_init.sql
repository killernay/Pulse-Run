-- Schema v1 for Pulse Run local storage.

CREATE TABLE metric_daily (
    source TEXT NOT NULL,
    metric TEXT NOT NULL,
    day    TEXT NOT NULL,           -- YYYY-MM-DD
    value  REAL NOT NULL,
    unit   TEXT NOT NULL,
    PRIMARY KEY (source, metric, day)
);
CREATE INDEX idx_metric_daily_metric_day ON metric_daily (metric, day);

CREATE TABLE activity (
    id                TEXT PRIMARY KEY, -- 'garmin:<id>' | 'apple:<id>'
    source            TEXT NOT NULL,
    name              TEXT NOT NULL,
    kind              TEXT NOT NULL CHECK (kind IN
                        ('running','walking','hiking','strength','cardio','cycling','other')),
    sport_raw         TEXT NOT NULL,
    start_local       TEXT NOT NULL,    -- ISO local timestamp
    start_utc         TEXT NOT NULL,    -- ISO UTC timestamp
    duration_s        REAL,
    distance_m        REAL,
    avg_hr            REAL,
    max_hr            REAL,
    avg_cadence       REAL,
    calories          REAL,
    training_load     REAL,
    aerobic_te        REAL,
    detail_fetched_at TEXT
);
CREATE INDEX idx_activity_start_local ON activity (start_local);
CREATE INDEX idx_activity_kind ON activity (kind);

CREATE TABLE activity_lap (
    activity_id  TEXT NOT NULL REFERENCES activity (id) ON DELETE CASCADE,
    idx          INTEGER NOT NULL,
    intensity    TEXT,
    seconds      REAL,
    meters       REAL,
    avg_hr       REAL,
    max_hr       REAL,
    cadence      REAL,
    stride_cm    REAL,
    gct_ms       REAL,
    vo_cm        REAL,
    vr_pct       REAL,
    balance_left REAL,
    power_w      REAL,
    PRIMARY KEY (activity_id, idx)
);

CREATE TABLE activity_hr_zone (
    activity_id TEXT NOT NULL REFERENCES activity (id) ON DELETE CASCADE,
    zone        INTEGER NOT NULL,
    low_bpm     REAL,
    seconds     REAL,
    PRIMARY KEY (activity_id, zone)
);

CREATE TABLE sleep_night (
    source    TEXT NOT NULL,
    night     TEXT NOT NULL,            -- YYYY-MM-DD of the evening the night starts
    start_utc TEXT NOT NULL,
    end_utc   TEXT NOT NULL,
    total_s   REAL NOT NULL,
    deep_s    REAL,
    light_s   REAL,
    rem_s     REAL,
    awake_s   REAL,
    score     REAL,
    avg_hr    REAL,
    avg_hrv   REAL,
    PRIMARY KEY (source, night)
);

CREATE TABLE sleep_stage (
    source    TEXT NOT NULL,
    night     TEXT NOT NULL,
    stage     TEXT NOT NULL,
    start_utc TEXT NOT NULL,
    end_utc   TEXT NOT NULL
);
CREATE INDEX idx_sleep_stage_night ON sleep_stage (source, night, start_utc);

CREATE TABLE ecg (
    recorded_local TEXT PRIMARY KEY,
    classification TEXT NOT NULL,
    avg_hr         REAL,
    source         TEXT NOT NULL,
    device         TEXT
);

CREATE TABLE lab_result (
    test_key     TEXT NOT NULL,
    collected_on TEXT NOT NULL,
    name         TEXT NOT NULL,
    value        REAL NOT NULL,
    unit         TEXT NOT NULL,
    ref_low      REAL,
    ref_high     REAL,
    source       TEXT NOT NULL,
    ord          INTEGER NOT NULL,
    PRIMARY KEY (test_key, collected_on)
);

CREATE TABLE lab_panel (
    collected_on TEXT PRIMARY KEY,
    source       TEXT NOT NULL,
    notes_json   TEXT NOT NULL
);

CREATE TABLE workout_template (
    key                TEXT PRIMARY KEY,
    name               TEXT NOT NULL,
    description        TEXT NOT NULL,
    steps_json         TEXT NOT NULL,
    garmin_workout_id  INTEGER,
    garmin_description TEXT
);

CREATE TABLE plan_day (
    day         TEXT PRIMARY KEY,
    kind        TEXT NOT NULL CHECK (kind IN ('rest','walk','strength','run','long','test')),
    title       TEXT NOT NULL,
    detail      TEXT NOT NULL,
    workout_key TEXT REFERENCES workout_template (key)
);

CREATE TABLE settings (
    key        TEXT PRIMARY KEY,
    value_json TEXT NOT NULL
);

CREATE TABLE sync_log (
    id          INTEGER PRIMARY KEY,
    at          TEXT NOT NULL,
    source      TEXT NOT NULL,
    ok          INTEGER NOT NULL,
    message     TEXT NOT NULL,
    counts_json TEXT NOT NULL
);
CREATE INDEX idx_sync_log_source_at ON sync_log (source, at);
