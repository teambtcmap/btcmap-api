-- Move the generated category out of the free-form tags map into its own
-- nullable column. Drop the updated_at trigger around the backfill so moving
-- the tag doesn't bump updated_at and force sync clients to reload every
-- element. The v2/v3 element sync endpoints still synthesize the old `category`
-- tag on read for backward compatibility.
DROP TRIGGER element_updated_at;

ALTER TABLE element ADD COLUMN category TEXT;

UPDATE element
SET category = json_extract(tags, '$."category"')
WHERE json_type(tags, '$."category"') IS NOT NULL;

UPDATE element
SET tags = json_remove(tags, '$."category"')
WHERE json_type(tags, '$."category"') IS NOT NULL;

CREATE TRIGGER element_updated_at
UPDATE OF overpass_data, osm_type, osm_id, tags, icon, category, lat, lon, created_at, deleted_at ON element
BEGIN
    UPDATE element SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
