-- Brand voice changes wait for the owner. A proposal (from the voice editor or
-- from chat) is stored here, inactive; writing keeps using the approved voice
-- until the owner approves the proposal, which saves it as a new brand version
-- (so it can be undone like any brand change). One open proposal at a time.
CREATE TABLE voice_revisions (
    id            TEXT PRIMARY KEY,
    base_version  INTEGER NOT NULL,     -- brand version the proposal was made against
    voice_json    TEXT NOT NULL,
    changes_json  TEXT NOT NULL DEFAULT '[]',
    warnings_json TEXT NOT NULL DEFAULT '[]',
    source        TEXT NOT NULL CHECK (source IN ('owner','chat')),
    status        TEXT NOT NULL CHECK (status IN ('draft','approved','discarded','stale')),
    created_by    TEXT,
    created_at    INTEGER NOT NULL,
    decided_by    TEXT,
    decided_at    INTEGER,
    brand_version INTEGER               -- the version it became, once approved
);
CREATE INDEX voice_revisions_open ON voice_revisions(status, created_at DESC);
