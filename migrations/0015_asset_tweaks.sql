-- Tweaks: every asset remembers how it was made (the tool and its settings), so
-- the owner can ask for changes in plain words and the agent remakes it. A new
-- version points at the asset it tweaks; on approval the owner decides whether it
-- replaces the original (the original is hidden, not deleted) or is kept as a copy.
ALTER TABLE assets ADD COLUMN recipe_json TEXT;
ALTER TABLE assets ADD COLUMN tweak_of TEXT;
ALTER TABLE image_handoffs ADD COLUMN tweak_of TEXT;
