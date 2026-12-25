CREATE TABLE place_submission_comment(
    id INTEGER PRIMARY KEY NOT NULL,
    place_submission_id INTEGER NOT NULL REFERENCES place_submission(id),
    user_id INTEGER NOT NULL REFERENCES "user"(id),
    comment TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT
) STRICT;

CREATE TRIGGER place_submission_comment_updated_at UPDATE OF place_submission_id, user_id, comment, created_at, deleted_at ON place_submission_comment
BEGIN
    UPDATE place_submission_comment SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;

CREATE INDEX place_submission_comment_place_submission_id ON place_submission_comment(place_submission_id);
CREATE INDEX place_submission_comment_user_id ON place_submission_comment(user_id);
CREATE INDEX place_submission_comment_updated_at ON place_submission_comment(updated_at);
