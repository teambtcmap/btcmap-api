-- Optional display name shown in public user lookups. Null means fall back to
-- the account username.
DROP TRIGGER user_updated_at;
ALTER TABLE user ADD COLUMN display_name TEXT;
CREATE TRIGGER user_updated_at UPDATE OF name, display_name, password, roles, saved_places, saved_areas, npub, geofence, created_at, deleted_at ON user
BEGIN
    UPDATE user SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
