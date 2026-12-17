-- Profile pictures. Each user has at most one avatar, so user_id is the
-- primary key; uploading a new picture replaces the stored row in place.
CREATE TABLE user (
    user_id INTEGER PRIMARY KEY NOT NULL,
    image_data BLOB NOT NULL,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    size_bytes INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ'))
) STRICT;
