-- Move the generated Android icon out of the free-form tags map into its own
-- nullable column. Drop the updated_at trigger around the backfill so moving
-- the tag doesn't bump updated_at and force sync clients to reload every
-- element. The v2/v3 element sync endpoints still synthesize the old
-- `icon:android` tag on read for backward compatibility.
DROP TRIGGER element_updated_at;

ALTER TABLE element ADD COLUMN icon TEXT;

UPDATE element
SET icon = json_extract(tags, '$."icon:android"')
WHERE json_type(tags, '$."icon:android"') IS NOT NULL;

UPDATE element
SET tags = json_remove(tags, '$."icon:android"')
WHERE json_type(tags, '$."icon:android"') IS NOT NULL;

CREATE TRIGGER element_updated_at
UPDATE OF overpass_data, osm_type, osm_id, tags, icon, lat, lon, created_at, deleted_at ON element
BEGIN
    UPDATE element SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
