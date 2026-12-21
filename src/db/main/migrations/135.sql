-- Include the normalized OSM identity columns in the updated_at trigger so
-- direct changes to osm_type/osm_id are observable through delta sync too.
DROP TRIGGER element_updated_at;

CREATE TRIGGER element_updated_at
UPDATE OF overpass_data, osm_type, osm_id, tags, lat, lon, created_at, deleted_at ON element
BEGIN
    UPDATE element SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
