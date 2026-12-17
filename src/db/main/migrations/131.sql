-- Generic event category label (e.g. "meetup", "conference", "other"). Stored
-- as a free-form string; existing events default to "other". The trigger is
-- rebuilt so editing the type bumps `updated_at` for delta sync clients.
ALTER TABLE event ADD COLUMN type TEXT NOT NULL DEFAULT 'other';

DROP TRIGGER event_updated_at;
CREATE TRIGGER event_updated_at UPDATE OF lat, lon, name, website, starts_at, ends_at, area_id, created_at, deleted_at, status, place_osm_id, description, type ON event
BEGIN
    UPDATE event SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
