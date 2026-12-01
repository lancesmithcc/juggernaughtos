-- Image categories are the owner's own: any number, each with a base look (which
-- brand brief it starts from), optional style notes, and its own style
-- reference. The five built-in kinds become the starting categories.
CREATE TABLE image_categories (
    id          TEXT PRIMARY KEY,   -- short slug, also the style reference role
    name        TEXT NOT NULL,
    base        TEXT NOT NULL CHECK (base IN ('photo','illustration','character','graphic','texture')),
    notes       TEXT NOT NULL DEFAULT '',
    position    INTEGER NOT NULL,
    created_at  INTEGER NOT NULL
);
INSERT INTO image_categories (id, name, base, notes, position, created_at) VALUES
    ('photo', 'Stock photos', 'photo', '', 1, 0),
    ('illustration', 'Illustrations', 'illustration', '', 2, 0),
    ('character', 'Characters', 'character', '', 3, 0),
    ('graphic', 'Graphics', 'graphic', '', 4, 0),
    ('texture', 'Textures', 'texture', '', 5, 0);

-- References now point at 'main' or any category, so the fixed role list goes
-- (the app checks the role against image_categories).
CREATE TABLE style_refs_new (
    role      TEXT PRIMARY KEY,
    asset_id  TEXT NOT NULL REFERENCES assets(id),
    how       TEXT NOT NULL CHECK (how IN ('first','owner')),
    set_at    INTEGER NOT NULL
);
INSERT INTO style_refs_new (role, asset_id, how, set_at) SELECT role, asset_id, how, set_at FROM style_refs;
DROP TABLE style_refs;
ALTER TABLE style_refs_new RENAME TO style_refs;
