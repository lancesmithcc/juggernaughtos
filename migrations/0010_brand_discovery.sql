-- Brand discovery: the "this or that" interview, the five logo directions per
-- round, and the AI-drawn marks requested for them.
CREATE TABLE brand_discoveries (
    id              TEXT PRIMARY KEY,
    user_id         TEXT NOT NULL,
    answers_json    TEXT NOT NULL,
    round           INTEGER NOT NULL DEFAULT 0,
    directions_json TEXT NOT NULL,      -- current round's five directions
    history_json    TEXT NOT NULL DEFAULT '[]',  -- earlier rounds + the feedback that moved them
    previews_json   TEXT NOT NULL DEFAULT '{}',  -- direction id -> rendered previews (data URLs)
    status          TEXT NOT NULL DEFAULT 'open', -- open | accepted
    chosen          TEXT,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);
CREATE INDEX brand_discoveries_user ON brand_discoveries(user_id, updated_at);

CREATE TABLE discovery_marks (
    discovery_id TEXT NOT NULL,
    direction_id TEXT NOT NULL,
    handoff_id   TEXT NOT NULL,
    created_at   INTEGER NOT NULL,
    PRIMARY KEY (discovery_id, direction_id)
);
