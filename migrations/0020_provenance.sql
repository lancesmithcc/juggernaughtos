-- Where each asset came from, recorded from the original bytes before they are
-- cleaned (re-encoded, which drops metadata and any content credentials):
-- how it was made, by which provider and model, the original's hash, whether it
-- carried content credentials (C2PA, recorded as present but not verified here)
-- and GPS/device data. Origin is never assumed: uploads stay "unknown" until the
-- owner says where they came from. Older assets have no record (NULL).
ALTER TABLE assets ADD COLUMN origin TEXT;        -- generated | upload | rendered | derived
ALTER TABLE assets ADD COLUMN origin_json TEXT;
ALTER TABLE assets ADD COLUMN rights TEXT;        -- own | licensed | ai | unknown (owner's decision)
