CREATE TABLE backup_offsite_attempts (
    id                INTEGER PRIMARY KEY,
    attempted_at      INTEGER NOT NULL,
    bundle_id         TEXT NOT NULL,
    bundle_created_at INTEGER NOT NULL,
    bundle_age_secs   INTEGER NOT NULL CHECK (bundle_age_secs >= 0),
    ok                INTEGER CHECK (ok IN (0, 1)),
    error             TEXT,
    CHECK ((ok IS NOT 0 AND error IS NULL) OR (ok IS 0 AND error IS NOT NULL))
);
