-- Schema v4: AI coach history. Chat threads with their messages, and every generated weekly
-- review (the old single-row cache in `settings` moves here).

CREATE TABLE ai_thread (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    -- The first question, shortened.
    title      TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE ai_message (
    id         INTEGER PRIMARY KEY,
    thread_id  INTEGER NOT NULL REFERENCES ai_thread (id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('user','answer','proposal')),
    -- user: the text as a JSON string; answer: the coach answer; proposal: outcome + state.
    body_json  TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX ai_message_thread ON ai_message (thread_id, id);

CREATE TABLE ai_review (
    id               INTEGER PRIMARY KEY,
    day              TEXT NOT NULL,
    provider         TEXT NOT NULL,
    model            TEXT NOT NULL,
    share_conditions INTEGER NOT NULL,
    lang             TEXT NOT NULL,
    review_json      TEXT NOT NULL,
    created_at       TEXT NOT NULL
);
CREATE INDEX ai_review_day ON ai_review (day);

INSERT INTO ai_review (day, provider, model, share_conditions, lang, review_json, created_at)
    SELECT json_extract(value_json, '$.date'),
           COALESCE(json_extract(value_json, '$.provider'), 'openrouter'),
           json_extract(value_json, '$.model'),
           COALESCE(json_extract(value_json, '$.share_conditions'), 0),
           COALESCE(json_extract(value_json, '$.lang'), 'th'),
           json_extract(value_json, '$.review'),
           COALESCE(json_extract(value_json, '$.review.generated_at'),
                    strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
    FROM settings
    WHERE key = 'ai_weekly_review'
      -- CASE: json_type() fails on malformed JSON, and AND does not short-circuit.
      AND CASE WHEN json_valid(value_json)
               THEN json_type(value_json, '$.date') = 'text'
                    AND json_type(value_json, '$.model') = 'text'
                    AND json_type(value_json, '$.review') = 'object'
               ELSE 0 END;
DELETE FROM settings WHERE key = 'ai_weekly_review';
