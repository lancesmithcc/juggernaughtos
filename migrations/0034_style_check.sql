-- How each style reference applies: short notes (written from the image when it
-- becomes a reference, editable by the owner) that go with it into every prompt
-- and every style check.
ALTER TABLE style_refs ADD COLUMN notes TEXT NOT NULL DEFAULT '';
-- The style check of a newly made image against its references and the brand:
-- {"status": "checking|pass|fail|skipped", "score": 0-10, "summary": "...", "problems": [...]}.
ALTER TABLE assets ADD COLUMN style_check_json TEXT;
