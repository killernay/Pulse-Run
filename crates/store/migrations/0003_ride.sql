-- Schema v3: the Ride Sport. Plan days get the ride kinds; workout templates record their Sport.

-- SQLite cannot change a CHECK constraint in place: rebuild plan_day (nothing references it).
CREATE TABLE plan_day_new (
    day         TEXT PRIMARY KEY,
    kind        TEXT NOT NULL CHECK (kind IN ('rest','walk','strength','run','long','test',
                                              'ride','long_ride','ride_test')),
    title       TEXT NOT NULL,
    detail      TEXT NOT NULL,
    workout_key TEXT REFERENCES workout_template (key)
);
INSERT INTO plan_day_new (day, kind, title, detail, workout_key)
    SELECT day, kind, title, detail, workout_key FROM plan_day;
DROP TABLE plan_day;
ALTER TABLE plan_day_new RENAME TO plan_day;

ALTER TABLE workout_template
    ADD COLUMN sport TEXT NOT NULL DEFAULT 'run' CHECK (sport IN ('run','ride'));
