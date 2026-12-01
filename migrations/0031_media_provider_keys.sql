-- Media keys (OpenRouter for images and video, ElevenLabs for voice) live in
-- `providers` under their own ids, but the original CHECK only allowed chat
-- provider kinds, so saving either key failed and video never had a key.
-- SQLite can't alter a CHECK, so the table is rebuilt (nothing references it).
CREATE TABLE providers_new (
    id           TEXT PRIMARY KEY,
    kind         TEXT NOT NULL CHECK (kind IN ('claude_code_cli','codex_cli','openrouter','anthropic_api','openai_api','openrouter_media','elevenlabs')),
    label        TEXT NOT NULL,
    config_json  TEXT NOT NULL,     -- model, base url, flags (no secrets)
    secret_enc   BLOB,              -- API key if any
    priority     INTEGER NOT NULL DEFAULT 100,
    enabled      INTEGER NOT NULL DEFAULT 1,
    created_at   INTEGER NOT NULL
);
INSERT INTO providers_new (id, kind, label, config_json, secret_enc, priority, enabled, created_at)
    SELECT id, kind, label, config_json, secret_enc, priority, enabled, created_at FROM providers;
DROP TABLE providers;
ALTER TABLE providers_new RENAME TO providers;
