-- The desktop app's own window signs the owner in without a sign-in step (it
-- proves itself with the per-launch native cookie, see app/src/native.rs), so
-- sessions gain the method 'native'. SQLite can't alter a CHECK: rebuild.
CREATE TABLE sessions_new (
    token_hash    TEXT PRIMARY KEY,
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    method        TEXT NOT NULL CHECK (method IN ('magic_link','passkey','totp','recovery','native')),
    created_at    INTEGER NOT NULL,
    last_seen_at  INTEGER NOT NULL,
    expires_at    INTEGER NOT NULL,
    device_label  TEXT,
    ip_bidx       TEXT,
    revoked_at    INTEGER
);
INSERT INTO sessions_new (token_hash, user_id, method, created_at, last_seen_at, expires_at, device_label, ip_bidx, revoked_at)
    SELECT token_hash, user_id, method, created_at, last_seen_at, expires_at, device_label, ip_bidx, revoked_at FROM sessions;
DROP TABLE sessions;
ALTER TABLE sessions_new RENAME TO sessions;
CREATE INDEX sessions_user ON sessions(user_id);
