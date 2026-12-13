-- Standalone OpenStreetMap replication store.
--
-- This is a self-contained mirror of the Bitcoin-related subset of OSM, fed by
-- the planet replication feeds (minute/hour/day/changesets). It deliberately
-- does not reference any of the existing main-db tables.
--
-- `osm_element` is the current state and the known-set used to detect
-- untagging/deletion. `osm_element_history` is the immutable per-version log,
-- keyed by the stable OSM identity rather than `osm_element.id` so a
-- history-only seed can rebuild the projection.
--
-- Ways and relations are stored with lat/lon = 0 for now; `members` keeps the
-- node refs / relation members so a later geometry-filling pass can resolve
-- them. `in_scope` / `removed_at` / `removal_reason` preserve rows that stopped
-- being Bitcoin elements, which is what makes tag removal detectable.
--
-- `osm_sync_tip` holds the single cursor shared by all feeds. `state_time` is
-- the logical position (the timestamp of the last applied data); `feed` and
-- `sequence` identify the exact replication file that produced it.

CREATE TABLE osm_element(
    id             INTEGER PRIMARY KEY NOT NULL,
    type           TEXT NOT NULL CHECK (type IN ('node', 'way', 'relation')),
    osm_id         INTEGER NOT NULL,
    version        INTEGER NOT NULL,
    visible        INTEGER NOT NULL DEFAULT 1 CHECK (visible IN (0, 1)),
    in_scope       INTEGER NOT NULL DEFAULT 1 CHECK (in_scope IN (0, 1)),
    tags           TEXT NOT NULL DEFAULT (json_object()),
    lat            REAL NOT NULL DEFAULT 0,
    lon            REAL NOT NULL DEFAULT 0,
    members        TEXT, -- JSON: way node refs or relation members
    changeset_id   INTEGER,
    uid            INTEGER,
    user           TEXT,
    edited_at      TEXT NOT NULL, -- OSM timestamp of the current version
    first_seen_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    last_seen_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    removed_at     TEXT,
    removal_reason TEXT CHECK (removal_reason IN ('untagged', 'deleted')),
    last_sequence  INTEGER NOT NULL,
    UNIQUE(type, osm_id)
) STRICT;

CREATE INDEX osm_element_lat_lon ON osm_element(lat, lon);
CREATE INDEX osm_element_scope ON osm_element(in_scope, visible);
CREATE INDEX osm_element_xbt ON osm_element(json_extract(tags, '$.currency:XBT'));

CREATE TABLE osm_element_history(
    id           INTEGER PRIMARY KEY NOT NULL,
    osm_type     TEXT NOT NULL CHECK (osm_type IN ('node', 'way', 'relation')),
    osm_id       INTEGER NOT NULL,
    version      INTEGER NOT NULL,
    sequence     INTEGER NOT NULL, -- diff that introduced this version
    visible      INTEGER NOT NULL,
    tags         TEXT NOT NULL DEFAULT (json_object()),
    lat          REAL NOT NULL DEFAULT 0,
    lon          REAL NOT NULL DEFAULT 0,
    members      TEXT,
    changeset_id INTEGER,
    uid          INTEGER,
    user         TEXT,
    edited_at    TEXT NOT NULL,
    recorded_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    UNIQUE(osm_type, osm_id, version)
) STRICT;

CREATE INDEX osm_element_history_sequence ON osm_element_history(sequence);
CREATE INDEX osm_element_history_changeset ON osm_element_history(changeset_id);
CREATE INDEX osm_element_history_edited_at ON osm_element_history(edited_at);

CREATE TABLE osm_sync_tip(
    id         INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    feed       TEXT NOT NULL CHECK (feed IN ('minute', 'hour', 'day')),
    sequence   INTEGER NOT NULL,
    state_time TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ'))
) STRICT;

CREATE TABLE osm_changeset(
    id          INTEGER PRIMARY KEY NOT NULL,
    uid         INTEGER,
    user        TEXT,
    opened_at   TEXT,
    closed_at   TEXT,
    num_changes INTEGER,
    comment     TEXT,
    tags        TEXT NOT NULL DEFAULT (json_object()),
    bbox_west   REAL,
    bbox_south  REAL,
    bbox_east   REAL,
    bbox_north  REAL,
    synced_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ'))
) STRICT;

CREATE TABLE osm_diff_run(
    id          INTEGER PRIMARY KEY NOT NULL,
    feed        TEXT NOT NULL,
    sequence    INTEGER NOT NULL,
    state_time  TEXT,
    fetched_at  TEXT NOT NULL,
    applied_at  TEXT NOT NULL,
    bytes       INTEGER,
    versions    INTEGER NOT NULL DEFAULT 0,
    created     INTEGER NOT NULL DEFAULT 0,
    modified    INTEGER NOT NULL DEFAULT 0,
    deleted     INTEGER NOT NULL DEFAULT 0,
    duration_ms INTEGER,
    error       TEXT,
    UNIQUE(feed, sequence)
) STRICT;
