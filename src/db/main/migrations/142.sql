-- Optional linked OpenStreetMap element, stored as `<type>:<id>` (e.g. node:333).
ALTER TABLE place_submission ADD COLUMN osm_id TEXT;

DROP TRIGGER place_submission_updated_at;
CREATE TRIGGER place_submission_updated_at UPDATE OF origin, external_id, lat, lon, category, name, extra_fields, ticket_url, revoked, revocation_processed, osm_id, submitted_by, created_at, closed_at, deleted_at ON place_submission
BEGIN
    UPDATE place_submission SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
