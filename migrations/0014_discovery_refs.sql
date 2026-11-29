-- Design references the owner shares after the discovery interview: images they
-- like or want to emulate, with a note each. Files live under data/discovery-refs/
-- (re-encoded PNG, no metadata); colours are the image's main colours.
CREATE TABLE discovery_refs (
    id            TEXT PRIMARY KEY,
    discovery_id  TEXT NOT NULL,
    user_id       TEXT NOT NULL,
    file          TEXT NOT NULL,
    note          TEXT NOT NULL DEFAULT '',
    colours_json  TEXT NOT NULL DEFAULT '[]',
    created_at    INTEGER NOT NULL
);
CREATE INDEX discovery_refs_discovery ON discovery_refs(discovery_id, created_at);
