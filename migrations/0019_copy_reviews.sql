-- Copy Final Pass: suggest-only reviews of customer-facing copy. Each review is
-- bound to the exact draft it read (its hash) and the brand version (voice) it
-- used; an edit after that is a new draft and gets a new review. Each suggestion
-- is accepted or declined by the owner; nothing changes the copy until then.
CREATE TABLE copy_reviews (
    id               TEXT PRIMARY KEY,
    target_kind      TEXT NOT NULL CHECK (target_kind IN ('page','asset')),
    target           TEXT NOT NULL,      -- '<site id> <slug>' or an asset id
    draft_sha256     TEXT NOT NULL,
    brand_version    INTEGER NOT NULL,
    suggestions_json TEXT NOT NULL,      -- [{suggestion…, id, decision: open|accepted|declined}]
    status           TEXT NOT NULL CHECK (status IN ('open','decided','stale')),
    created_at       INTEGER NOT NULL,
    decided_by       TEXT,
    decided_at       INTEGER
);
CREATE INDEX copy_reviews_target ON copy_reviews(target_kind, target, created_at DESC);
