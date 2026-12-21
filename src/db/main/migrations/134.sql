-- Add normalized OSM identity columns to places so readers no longer need to
-- extract type/id from the overpass_data JSON blob. Backfill existing rows from
-- overpass_data; element writes keep both representations in sync until the
-- Overpass pipeline is retired.
ALTER TABLE element ADD COLUMN osm_type TEXT;
ALTER TABLE element ADD COLUMN osm_id INTEGER;

UPDATE element
SET osm_type = json_extract(overpass_data, '$.type'),
    osm_id = json_extract(overpass_data, '$.id');

CREATE UNIQUE INDEX element_osm_type_and_id ON element(osm_type, osm_id);
