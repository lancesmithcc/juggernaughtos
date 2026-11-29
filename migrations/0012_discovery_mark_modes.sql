-- AI marks come in two kinds: 'icon' (a pictogram; the name is typeset in the
-- brand font) and 'full' (the complete logo, lettering included, drawn by GPT
-- Image). Each direction can have one of each; the discovery remembers which kind
-- the owner is looking at.
ALTER TABLE brand_discoveries ADD COLUMN mark_mode TEXT NOT NULL DEFAULT 'icon';

CREATE TABLE discovery_marks_v2 (
    discovery_id TEXT NOT NULL,
    direction_id TEXT NOT NULL,
    mode         TEXT NOT NULL DEFAULT 'icon',
    handoff_id   TEXT NOT NULL,
    created_at   INTEGER NOT NULL,
    PRIMARY KEY (discovery_id, direction_id, mode)
);
INSERT INTO discovery_marks_v2 (discovery_id, direction_id, mode, handoff_id, created_at)
    SELECT discovery_id, direction_id, 'icon', handoff_id, created_at FROM discovery_marks;
DROP TABLE discovery_marks;
ALTER TABLE discovery_marks_v2 RENAME TO discovery_marks;
