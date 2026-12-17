-- Schema v6: an ECG recording is identified by (source, recorded_local), so a Garmin recording
-- and an Apple Watch recording taken in the same second can both be stored. `raw_classification`
-- keeps the device's own label when `classification` holds the app's normalised one (Garmin).

ALTER TABLE ecg_waveform RENAME TO ecg_waveform_old;
ALTER TABLE ecg RENAME TO ecg_old;

CREATE TABLE ecg (
    source             TEXT NOT NULL,
    recorded_local     TEXT NOT NULL,
    classification     TEXT NOT NULL,
    raw_classification TEXT,
    avg_hr             REAL,
    device             TEXT,
    PRIMARY KEY (source, recorded_local)
);
CREATE INDEX idx_ecg_recorded ON ecg (recorded_local);

CREATE TABLE ecg_waveform (
    source         TEXT NOT NULL,
    recorded_local TEXT NOT NULL,
    lead           TEXT NOT NULL,
    sample_rate_hz REAL NOT NULL,
    unit           TEXT NOT NULL,
    samples        BLOB NOT NULL,
    PRIMARY KEY (source, recorded_local),
    FOREIGN KEY (source, recorded_local) REFERENCES ecg (source, recorded_local) ON DELETE CASCADE
);

INSERT INTO ecg (source, recorded_local, classification, avg_hr, device)
    SELECT source, recorded_local, classification, avg_hr, device FROM ecg_old;
INSERT INTO ecg_waveform (source, recorded_local, lead, sample_rate_hz, unit, samples)
    SELECT e.source, w.recorded_local, w.lead, w.sample_rate_hz, w.unit, w.samples
    FROM ecg_waveform_old w JOIN ecg_old e ON e.recorded_local = w.recorded_local;

DROP TABLE ecg_waveform_old;
DROP TABLE ecg_old;
