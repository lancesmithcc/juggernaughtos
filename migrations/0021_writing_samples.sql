-- The owner's own writing (emails, posts, pages), kept as evidence for their
-- brand voice. Sealed at rest (label and text, AAD bound to the row id), shown
-- only to the owner, never sent to an AI model, never in audit events. Only
-- sentences the owner picks become voice examples, and only once they approve
-- that voice change.
CREATE TABLE writing_samples (
    id          TEXT PRIMARY KEY,
    label_enc   BLOB NOT NULL,
    body_enc    BLOB NOT NULL,
    words       INTEGER NOT NULL,
    grade       REAL,
    created_by  TEXT,
    created_at  INTEGER NOT NULL
);
