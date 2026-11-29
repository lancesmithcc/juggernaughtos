-- Logo formats now live on the card of the logo they were made from. The old
-- discovery accept hid that source (a traced lockup), which left the brand
-- logo's files as loose cards: bring back the source of the logo in use.
UPDATE assets SET discarded_at = NULL
WHERE discarded_at IS NOT NULL AND kind IN ('logo', 'logo_vector') AND id IN (
    SELECT a.parent_id FROM assets a
    WHERE a.id = (SELECT json_extract(standards_json, '$.logo.primary_asset') FROM brands WHERE is_active = 1)
);

-- A hidden logo's files are hidden with it.
UPDATE assets SET discarded_at = (SELECT p.discarded_at FROM assets p WHERE p.id = assets.parent_id)
WHERE discarded_at IS NULL AND parent_id IN (
    SELECT id FROM assets WHERE discarded_at IS NOT NULL AND kind IN ('logo', 'logo_vector')
);
