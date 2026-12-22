-- Include `submitted_by` in the event_updated_at trigger so reassigning an
-- event owner bumps `updated_at` for delta sync clients.
DROP TRIGGER event_updated_at;
CREATE TRIGGER event_updated_at UPDATE OF lat, lon, name, website, starts_at, ends_at, area_id, created_at, deleted_at, status, place_osm_id, description, type, submitted_by ON event
BEGIN
    UPDATE event SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
