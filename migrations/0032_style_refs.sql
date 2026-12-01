-- Style references: approved images every new image is drawn to match, so a
-- brand's pictures look like one family. 'main' is the overall look; each
-- category (stock photos, illustrations, characters, graphics, textures) has
-- its own on top of it. The first approved image of a category becomes its
-- reference ('first'); the owner can swap or clear any of them ('owner').
CREATE TABLE style_refs (
    role      TEXT PRIMARY KEY CHECK (role IN ('main','photo','illustration','character','graphic','texture')),
    asset_id  TEXT NOT NULL REFERENCES assets(id),
    how       TEXT NOT NULL CHECK (how IN ('first','owner')),
    set_at    INTEGER NOT NULL
);
-- What an image was made as (an illustration or character is filed as kind 'image').
ALTER TABLE assets ADD COLUMN style_role TEXT;
ALTER TABLE image_handoffs ADD COLUMN style_role TEXT;
-- The reference images a request was drawn with (JSON list of asset ids), fixed
-- when it's made so every engine (and the owner, by hand) uses the same ones.
ALTER TABLE image_handoffs ADD COLUMN refs_json TEXT;
