-- Brand Image Sets: a short brief, an editable list the owner approves, then a
-- queue that makes one image at a time through the shared, paced engine path.
-- Each made image is its own hand-off and asset, so finished work is never redone.
CREATE TABLE image_sets (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL,
    title       TEXT NOT NULL,
    brief_json  TEXT NOT NULL,
    -- draft (list being edited) | running | paused | done
    status      TEXT NOT NULL CHECK (status IN ('draft', 'running', 'paused', 'done')),
    note        TEXT,
    resume_at   INTEGER,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);

CREATE TABLE image_set_items (
    id          TEXT PRIMARY KEY,
    set_id      TEXT NOT NULL REFERENCES image_sets(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    -- photo | illustration | graphic | texture
    kind        TEXT NOT NULL,
    purpose     TEXT NOT NULL,
    subject     TEXT NOT NULL,
    -- square | landscape | portrait
    format      TEXT NOT NULL,
    quantity    INTEGER NOT NULL CHECK (quantity BETWEEN 1 AND 4),
    -- planned | queued | making | done | failed
    status      TEXT NOT NULL,
    attempts    INTEGER NOT NULL DEFAULT 0,
    note        TEXT,
    -- [{"handoff": id, "asset": id|null}] one per image made or being made
    made_json   TEXT NOT NULL DEFAULT '[]',
    updated_at  INTEGER NOT NULL
);
CREATE INDEX image_set_items_set ON image_set_items (set_id, position);
