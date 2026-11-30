DROP INDEX IF EXISTS og_created_at;
DROP INDEX IF EXISTS osm_element_og_created_at;
DROP TABLE IF EXISTS og;
DROP TABLE IF EXISTS osm_element_og;

CREATE TABLE og (
    id TEXT PRIMARY KEY NOT NULL,
    image_data BLOB NOT NULL,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    format TEXT NOT NULL,
    size INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ'))
) STRICT;
