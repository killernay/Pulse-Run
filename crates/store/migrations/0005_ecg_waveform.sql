-- Schema v5: the voltage samples of an ECG recording (Apple Watch, Lead I). One row per `ecg` row,
-- removed with it. `samples` is a little-endian f32 array in `unit`; recordings imported before
-- this version have no row until the Apple Health export is imported again.

CREATE TABLE ecg_waveform (
    recorded_local TEXT PRIMARY KEY REFERENCES ecg (recorded_local) ON DELETE CASCADE,
    lead           TEXT NOT NULL,
    sample_rate_hz REAL NOT NULL,
    unit           TEXT NOT NULL,
    samples        BLOB NOT NULL
);
