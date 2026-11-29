-- Icon sets: GPT Image draws a sprite sheet (kind 'icon_sheet'); the plan says which
-- icon sits in which cell so the sheet can be cut into a named set when it arrives.
ALTER TABLE image_handoffs ADD COLUMN plan_json TEXT;
