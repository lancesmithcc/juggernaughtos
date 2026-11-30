-- First-run setup happens once, enforced by the database: one row, written in the
-- same transaction as the brand, settings, owner and recovery codes. A second
-- (or concurrent) setup fails on this row and changes nothing.
CREATE TABLE workspace_init (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    owner_id    TEXT NOT NULL,
    created_at  INTEGER NOT NULL
);
-- Workspaces set up before this table existed.
INSERT INTO workspace_init (id, owner_id, created_at)
SELECT 1, id, created_at FROM users WHERE role = 'owner' ORDER BY created_at LIMIT 1;
