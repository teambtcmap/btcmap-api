-- Link a BTC Map account to an OpenStreetMap account. `osm_id` is the numeric
-- OSM user id (the stable identity); `osm_username` caches the OSM display
-- name shown at link/login time.
ALTER TABLE user ADD COLUMN osm_id INTEGER;
ALTER TABLE user ADD COLUMN osm_username TEXT;

CREATE UNIQUE INDEX user_osm_id ON "user"(osm_id) WHERE osm_id IS NOT NULL;

DROP TRIGGER user_updated_at;
CREATE TRIGGER user_updated_at UPDATE OF name, display_name, password, roles, saved_places, saved_areas, npub, osm_id, osm_username, geofence, created_at, deleted_at ON user
BEGIN
    UPDATE user SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
