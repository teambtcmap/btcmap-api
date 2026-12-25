-- Track whether an editor has finished processing a submission revocation.
ALTER TABLE place_submission ADD COLUMN revocation_processed INTEGER NOT NULL DEFAULT 0;

DROP TRIGGER place_submission_updated_at;
CREATE TRIGGER place_submission_updated_at UPDATE OF origin, external_id, lat, lon, category, name, extra_fields, ticket_url, revoked, revocation_processed, submitted_by, created_at, closed_at, deleted_at ON place_submission
BEGIN
    UPDATE place_submission SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
