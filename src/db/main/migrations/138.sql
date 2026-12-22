-- Include columns added after these triggers were first written so updates to
-- them bump `updated_at` for delta/sync consumers.
DROP TRIGGER invoice_updated_at;
CREATE TRIGGER invoice_updated_at UPDATE OF description, amount_sats, payment_hash, payment_request, status, uuid, source, created_at, deleted_at ON invoice
BEGIN
    UPDATE invoice SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;

DROP TRIGGER place_submission_updated_at;
CREATE TRIGGER place_submission_updated_at UPDATE OF origin, external_id, lat, lon, category, name, extra_fields, ticket_url, revoked, submitted_by, created_at, closed_at, deleted_at ON place_submission
BEGIN
    UPDATE place_submission SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
