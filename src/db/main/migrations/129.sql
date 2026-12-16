-- Record the author of a comment when the request is authorized while still
-- letting them publish anonymously. Existing comments keep user_id NULL and
-- default to anonymous.
--
-- Pending payment is tracked separately from moderation deletion. New rows
-- default to pending so an unpaid comment is never exposed if a caller forgets
-- to set the flag explicitly. All previously deleted comments are assumed to
-- be pending payment; live comments are marked published.
ALTER TABLE element_comment ADD COLUMN user_id INTEGER REFERENCES "user"(id);
ALTER TABLE element_comment ADD COLUMN anonymous INTEGER NOT NULL DEFAULT 1;
ALTER TABLE element_comment ADD COLUMN pending_payment INTEGER NOT NULL DEFAULT 1;
UPDATE element_comment SET pending_payment = 0 WHERE deleted_at IS NULL;

DROP TRIGGER element_comment_updated_at;
CREATE TRIGGER element_comment_updated_at UPDATE OF element_id, user_id, comment, anonymous, pending_payment, created_at, deleted_at ON element_comment
BEGIN
    UPDATE element_comment SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
