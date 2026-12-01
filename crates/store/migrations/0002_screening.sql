-- Schema v2: pre-exercise Screening submissions and doctor's Clearances. Both keep history.

CREATE TABLE screening (
    id                      INTEGER PRIMARY KEY AUTOINCREMENT,
    day                     TEXT NOT NULL,              -- YYYY-MM-DD the answers were submitted
    answers_json            TEXT NOT NULL,
    outcome                 TEXT NOT NULL CHECK (outcome IN
                              ('none','before_vigorous','before_any','stop_and_see')),
    profile_conditions_json TEXT NOT NULL DEFAULT '[]', -- profile conditions when submitted
    new_symptom             INTEGER NOT NULL DEFAULT 0, -- submitted through "report a new symptom"
    recorded_at             TEXT NOT NULL               -- ISO UTC timestamp
);

CREATE TABLE clearance (
    id                 INTEGER PRIMARY KEY AUTOINCREMENT,
    day                TEXT NOT NULL,                   -- YYYY-MM-DD of the doctor's OK
    -- Latest screening when the clearance was recorded; later screenings are "since the clearance".
    after_screening_id INTEGER REFERENCES screening (id),
    recorded_at        TEXT NOT NULL                    -- ISO UTC timestamp
);
