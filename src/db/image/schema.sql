PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE og (
    id TEXT PRIMARY KEY NOT NULL,
    image_data BLOB NOT NULL,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    format TEXT NOT NULL,
    size INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ'))
) STRICT;
CREATE TABLE area (
    id INTEGER PRIMARY KEY NOT NULL,
    area_id INTEGER NOT NULL,
    type TEXT NOT NULL,
    image_data BLOB NOT NULL,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    size_bytes INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ'))
) STRICT;
CREATE TABLE place (
    id INTEGER PRIMARY KEY NOT NULL,
    place_id INTEGER NOT NULL,
    type TEXT NOT NULL,
    image_data BLOB NOT NULL,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    size_bytes INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ'))
, created_by INTEGER, position INTEGER) STRICT;
CREATE TABLE user (
    user_id INTEGER PRIMARY KEY NOT NULL,
    image_data BLOB NOT NULL,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    size_bytes INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ'))
) STRICT;
CREATE INDEX area_area_id ON area(area_id);
CREATE INDEX place_place_id ON place(place_id);
CREATE INDEX place_created_by ON place(created_by);
CREATE INDEX place_created_at ON place(created_at);
COMMIT;
