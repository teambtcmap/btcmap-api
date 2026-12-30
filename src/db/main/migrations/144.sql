-- Record the Gitea action the revocation sync decided on for a revoked
-- submission: `close` when the ticket was still open when the submission was
-- revoked, `reopen` when it had already been closed. Stored the first time the
-- sync sees the submission, so a retry re-applies the same action instead of
-- inferring it again from a ticket state its earlier attempt may have changed
-- itself. Completion is tracked in `revocation_processed` (migration 141).
ALTER TABLE place_submission ADD COLUMN revocation_action TEXT;

DROP TRIGGER place_submission_updated_at;
CREATE TRIGGER place_submission_updated_at UPDATE OF origin, external_id, lat, lon, category, name, extra_fields, ticket_url, revoked, revocation_action, revocation_processed, osm_id, submitted_by, created_at, closed_at, deleted_at ON place_submission
BEGIN
    UPDATE place_submission SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
