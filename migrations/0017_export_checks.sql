-- Final export: every deliverable that leaves (a download, an icon ZIP, the
-- images in a website release) is checked as the bytes that actually go out,
-- and the result is kept, bound to those bytes, where they went and the rules
-- that applied. A later edit is new bytes and needs a new check.
CREATE TABLE export_checks (
    id            TEXT PRIMARY KEY,
    asset_id      TEXT,                -- NULL for a whole site release
    destination   TEXT NOT NULL,       -- download | icon_zip | site:<site id>
    sha256        TEXT NOT NULL,       -- of the bytes that left
    policy        INTEGER NOT NULL,    -- export policy revision
    passed        INTEGER NOT NULL,
    findings_json TEXT NOT NULL DEFAULT '[]',
    user_id       TEXT,
    created_at    INTEGER NOT NULL
);
CREATE INDEX export_checks_asset ON export_checks(asset_id, created_at DESC);
