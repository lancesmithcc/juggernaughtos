-- Competitor research for a brand discovery: 'running' while the AI looks,
-- then the research JSON, or 'none' when nothing usable came back.
ALTER TABLE brand_discoveries ADD COLUMN research_json TEXT;

-- The owner's high/low ratings of what Juggernaught makes, each with an optional
-- note on what's good or what's not. They steer the next round (discovery) and
-- the agent's later work. `target` is 'asset:<id>' or 'direction:<discovery>:<direction>'.
CREATE TABLE ratings (
    user_id     TEXT NOT NULL,
    target      TEXT NOT NULL,
    -- What was rated: an asset kind (logo, social_post, …) or 'direction'.
    kind        TEXT NOT NULL,
    score       INTEGER NOT NULL CHECK (score IN (-1, 1)),
    note        TEXT NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, target)
);
CREATE INDEX ratings_recent ON ratings (user_id, updated_at);

-- One approval covers a logo's whole file set: formats made from an approved
-- logo before that rule are approved with it.
UPDATE assets SET status = 'final'
WHERE status = 'review' AND discarded_at IS NULL AND parent_id IN (
    SELECT p.id FROM assets p WHERE p.status = 'final' AND p.kind IN ('logo', 'logo_vector')
);
