-- Brand discovery, part two: the questions this owner was asked (seed + the ones
-- the AI wrote for their business) and the strategy brief written from the answers.
-- A row now starts in status 'interview' when the tailored questions are written,
-- and becomes 'open' when the five directions are made.
ALTER TABLE brand_discoveries ADD COLUMN steps_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE brand_discoveries ADD COLUMN questions_source TEXT NOT NULL DEFAULT 'standard';
