PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE IF NOT EXISTS "osm_user"(
    id INTEGER PRIMARY KEY,
    osm_data TEXT NOT NULL,
    tags TEXT NOT NULL DEFAULT (json_object()),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT
) STRICT;
CREATE TABLE area(
    id INTEGER PRIMARY KEY NOT NULL,
    tags TEXT NOT NULL DEFAULT (json_object()),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT
, alias TEXT, bbox_west REAL NOT NULL DEFAULT -180, bbox_south REAL NOT NULL DEFAULT -90, bbox_east REAL NOT NULL DEFAULT 180, bbox_north REAL NOT NULL DEFAULT 90) STRICT;
CREATE TABLE report(
    id INTEGER PRIMARY KEY NOT NULL,
    area_id INTEGER NOT NULL REFERENCES area(id),
    date TEXT NOT NULL,
    tags TEXT NOT NULL DEFAULT (json_object()),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT
) STRICT;
CREATE TABLE element(
    id INTEGER PRIMARY KEY NOT NULL,
    overpass_data TEXT NOT NULL,
    tags TEXT NOT NULL DEFAULT (json_object()),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT
, lat REAL, lon REAL, osm_type TEXT, osm_id INTEGER, icon TEXT, category TEXT) STRICT;
CREATE TABLE IF NOT EXISTS "element_event"(
    id INTEGER PRIMARY KEY NOT NULL,
    user_id INTEGER NOT NULL REFERENCES "osm_user"(id),
    element_id INTEGER NOT NULL REFERENCES element(id),
    type TEXT NOT NULL,
    tags TEXT NOT NULL DEFAULT (json_object()),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT
) STRICT;
CREATE TABLE IF NOT EXISTS "element_comment"(
    id INTEGER PRIMARY KEY NOT NULL,
    element_id INTEGER NOT NULL REFERENCES element(id),
    comment TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT
, user_id INTEGER REFERENCES "user"(id), anonymous INTEGER NOT NULL DEFAULT 1, pending_payment INTEGER NOT NULL DEFAULT 1) STRICT;
CREATE TABLE area_element(
    id INTEGER PRIMARY KEY NOT NULL,
    area_id INTEGER NOT NULL REFERENCES area(id),
    element_id INTEGER NOT NULL REFERENCES element(id),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT
) STRICT;
CREATE TABLE ban(
    id INTEGER PRIMARY KEY NOT NULL,
    ip TEXT NOT NULL,
    reason TEXT NOT NULL,    
    start_at TEXT NOT NULL,
    end_at TEXT NOT NULL
) STRICT;
CREATE TABLE invoice(
    id INTEGER PRIMARY KEY NOT NULL,
    description TEXT NOT NULL, 
    amount_sats INTEGER NOT NULL,
    payment_hash TEXT NOT NULL,
    payment_request TEXT NOT NULL,
    status TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT
, uuid TEXT, source TEXT NOT NULL DEFAULT 'lnbits') STRICT;
CREATE TABLE conf(
    id INTEGER PRIMARY KEY NOT NULL,
    paywall_add_element_comment_price_sat INTEGER NOT NULL,
    boost_element_prices TEXT NOT NULL DEFAULT '[]'
, lnbits_invoice_key TEXT NOT NULL DEFAULT '', gitea_api_key TEXT NOT NULL DEFAULT '', matrix_bot_password TEXT NOT NULL DEFAULT '', lnd_invoices_macaroon TEXT NOT NULL DEFAULT '', lnd_readonly_macaroon TEXT NOT NULL DEFAULT '', cors_origins TEXT NOT NULL DEFAULT '', paywall_add_element_comment_admin_price_sat INTEGER NOT NULL DEFAULT 1) STRICT;
INSERT INTO conf VALUES(1,500,'[]','','','','','','',1);
CREATE TABLE wallet(
    id INTEGER PRIMARY KEY NOT NULL,
    name TEXT NOT NULL UNIQUE,
    xpub TEXT NOT NULL,
    cached_balance_sats INTEGER NOT NULL DEFAULT 0,
    cached_tx TEXT NOT NULL DEFAULT '[]',
    cached_at TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT
) STRICT;
CREATE TABLE electrum_server(
    id INTEGER PRIMARY KEY NOT NULL,
    name TEXT NOT NULL UNIQUE,
    url TEXT NOT NULL UNIQUE,
    priority INTEGER NOT NULL DEFAULT 0,
    spki_pin TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT
) STRICT;
CREATE TABLE element_issue(
    id INTEGER PRIMARY KEY NOT NULL,
    element_id INTEGER NOT NULL REFERENCES element(id),
    code TEXT NOT NULL,
    severity INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT
) STRICT;
CREATE TABLE IF NOT EXISTS "user"(
    id INTEGER PRIMARY KEY NOT NULL,
    name TEXT UNIQUE NOT NULL,
    password TEXT NOT NULL,
    roles TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT
, saved_places TEXT NOT NULL DEFAULT '', saved_areas TEXT NOT NULL DEFAULT '', npub TEXT, geofence TEXT NOT NULL DEFAULT '', display_name TEXT, osm_id INTEGER, osm_username TEXT) STRICT;
CREATE TABLE access_token(
    id INTEGER PRIMARY KEY NOT NULL,
    user_id INTEGER NOT NULL REFERENCES "user"(id),
    name TEXT,
    secret TEXT NOT NULL,
    roles TEXT NOT NULL DEFAULT '[]',
    import_origins TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT,
    last_used_at TEXT NOT NULL DEFAULT '1970-01-01T00:00:00.000Z'
) STRICT;
CREATE TABLE place_import_origin(
    id INTEGER PRIMARY KEY NOT NULL,
    name TEXT UNIQUE NOT NULL,
    gitea_sync_enabled INTEGER NOT NULL DEFAULT 0,
    gitea_label_id INTEGER
) STRICT;
INSERT INTO place_import_origin (name, gitea_sync_enabled, gitea_label_id) VALUES
    ('square', 1, 1307),
    ('coinos', 1, NULL),
    ('btcpayserver', 1, 1538),
    ('square-test', 1, 1551),
    ('bitcoin-jungle', 1, 1552);
CREATE TABLE event(
    id INTEGER PRIMARY KEY NOT NULL,
    lat REAL NOT NULL,
    lon REAL NOT NULL,
    name TEXT NOT NULL,
    website TEXT NOT NULL,
    ends_at TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT
, starts_at TEXT NOT NULL, area_id INTEGER REFERENCES area(id), status TEXT NOT NULL DEFAULT 'live', submitted_by INTEGER REFERENCES "user"(id), place_osm_id TEXT, description TEXT, type TEXT NOT NULL DEFAULT 'other') STRICT;
CREATE TABLE place_submission(
    id INTEGER PRIMARY KEY NOT NULL,
    origin TEXT NOT NULL,
    external_id TEXT NOT NULL,
    lat REAL NOT NULL,
    lon REAL NOT NULL,
    category TEXT NOT NULL,
    name TEXT NOT NULL,
    extra_fields TEXT NOT NULL DEFAULT (json_object()),
    ticket_url TEXT,
    revoked INTEGER NOT NULL DEFAULT 0,
    submitted_by INTEGER REFERENCES "user"(id),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    closed_at TEXT,
    deleted_at TEXT,
    revocation_processed INTEGER NOT NULL DEFAULT 0,
    osm_id TEXT,
    revocation_action TEXT
) STRICT;
CREATE TABLE place_report(
    id INTEGER PRIMARY KEY NOT NULL,
    place_id INTEGER NOT NULL REFERENCES element(id),
    origin_id INTEGER NOT NULL REFERENCES place_import_origin(id),
    type TEXT NOT NULL,
    extra_fields TEXT NOT NULL DEFAULT (json_object()),
    ticket_url TEXT,
    submitted_by INTEGER REFERENCES "user"(id),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    closed_at TEXT,
    deleted_at TEXT
) STRICT;
CREATE TABLE place_submission_comment(
    id INTEGER PRIMARY KEY NOT NULL,
    place_submission_id INTEGER NOT NULL REFERENCES place_submission(id),
    user_id INTEGER NOT NULL REFERENCES "user"(id),
    comment TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT
) STRICT;
CREATE TABLE note(
    id INTEGER PRIMARY KEY NOT NULL,
    user_id INTEGER NOT NULL REFERENCES "user"(id),
    lat REAL NOT NULL,
    lon REAL NOT NULL,
    text TEXT NOT NULL,
    icon TEXT NOT NULL DEFAULT 'notes',
    public INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    deleted_at TEXT
) STRICT;
CREATE TABLE osm_sync_tip(
    id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    feed TEXT NOT NULL CHECK (feed IN ('minute', 'hour', 'day')),
    sequence INTEGER NOT NULL,
    state_time TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ'))
) STRICT;
CREATE TABLE osm_element(
    id INTEGER PRIMARY KEY NOT NULL,
    type TEXT NOT NULL CHECK (type IN ('node', 'way', 'relation')),
    osm_id INTEGER NOT NULL,
    version INTEGER NOT NULL,
    visible INTEGER NOT NULL DEFAULT 1 CHECK (visible IN (0, 1)),
    in_scope INTEGER NOT NULL DEFAULT 1 CHECK (in_scope IN (0, 1)),
    tags TEXT NOT NULL DEFAULT (json_object()),
    lat REAL NOT NULL DEFAULT 0,
    lon REAL NOT NULL DEFAULT 0,
    members TEXT,
    changeset_id INTEGER,
    uid INTEGER,
    user TEXT,
    edited_at TEXT NOT NULL,
    first_seen_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    last_seen_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    removed_at TEXT,
    removal_reason TEXT CHECK (removal_reason IN ('untagged', 'deleted')),
    last_sequence INTEGER NOT NULL,
    UNIQUE(type, osm_id)
) STRICT;
CREATE TABLE osm_element_history(
    id INTEGER PRIMARY KEY NOT NULL,
    osm_type TEXT NOT NULL CHECK (osm_type IN ('node', 'way', 'relation')),
    osm_id INTEGER NOT NULL,
    version INTEGER NOT NULL,
    sequence INTEGER NOT NULL,
    visible INTEGER NOT NULL,
    tags TEXT NOT NULL DEFAULT (json_object()),
    lat REAL NOT NULL DEFAULT 0,
    lon REAL NOT NULL DEFAULT 0,
    members TEXT,
    changeset_id INTEGER,
    uid INTEGER,
    user TEXT,
    edited_at TEXT NOT NULL,
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ')),
    UNIQUE(osm_type, osm_id, version)
) STRICT;
CREATE TABLE osm_changeset(
    id INTEGER PRIMARY KEY NOT NULL,
    uid INTEGER,
    user TEXT,
    opened_at TEXT,
    closed_at TEXT,
    num_changes INTEGER,
    comment TEXT,
    tags TEXT NOT NULL DEFAULT (json_object()),
    bbox_west REAL,
    bbox_south REAL,
    bbox_east REAL,
    bbox_north REAL,
    synced_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ'))
) STRICT;
CREATE TABLE osm_diff_run(
    id INTEGER PRIMARY KEY NOT NULL,
    feed TEXT NOT NULL,
    sequence INTEGER NOT NULL,
    state_time TEXT,
    fetched_at TEXT NOT NULL,
    applied_at TEXT NOT NULL,
    bytes INTEGER,
    versions INTEGER NOT NULL DEFAULT 0,
    created INTEGER NOT NULL DEFAULT 0,
    modified INTEGER NOT NULL DEFAULT 0,
    deleted INTEGER NOT NULL DEFAULT 0,
    duration_ms INTEGER,
    error TEXT,
    UNIQUE(feed, sequence)
) STRICT;
CREATE TRIGGER report_updated_at UPDATE OF area_id, date, tags, created_at, deleted_at ON report
BEGIN
    UPDATE report SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER element_comment_updated_at UPDATE OF element_id, user_id, comment, anonymous, pending_payment, created_at, deleted_at ON element_comment
BEGIN
    UPDATE element_comment SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER area_element_updated_at UPDATE OF area_id, element_id, created_at, deleted_at ON area_element
BEGIN
    UPDATE area_element SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER invoice_updated_at UPDATE OF description, amount_sats, payment_hash, payment_request, status, uuid, source, created_at, deleted_at ON invoice
BEGIN
    UPDATE invoice SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER element_issue_updated_at UPDATE OF element_id, code, severity, created_at, deleted_at ON element_issue
BEGIN
    UPDATE element_issue SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER acess_token_updated_at UPDATE OF user_id, name, secret, roles, import_origins, created_at, deleted_at ON access_token
BEGIN
    UPDATE access_token SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER electrum_server_updated_at UPDATE OF name, url, priority, spki_pin, created_at, deleted_at ON electrum_server
BEGIN
    UPDATE electrum_server SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER wallet_updated_at UPDATE OF name, xpub, cached_balance_sats, cached_tx, cached_at, created_at, deleted_at ON wallet
BEGIN
    UPDATE wallet SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER element_event_updated_at UPDATE OF user_id, element_id, type, tags, created_at, deleted_at ON element_event
BEGIN
    UPDATE element_event SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER area_updated_at UPDATE OF alias, bbox_west, bbox_south, bbox_east, bbox_north, tags, created_at, deleted_at ON area
BEGIN
    UPDATE area SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER place_submission_updated_at UPDATE OF origin, external_id, lat, lon, category, name, extra_fields, ticket_url, revoked, revocation_action, revocation_processed, osm_id, submitted_by, created_at, closed_at, deleted_at ON place_submission
BEGIN
    UPDATE place_submission SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER place_report_updated_at UPDATE OF place_id, origin_id, type, extra_fields, ticket_url, submitted_by, created_at, closed_at, deleted_at ON place_report
BEGIN
    UPDATE place_report SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER place_submission_comment_updated_at UPDATE OF place_submission_id, user_id, comment, created_at, deleted_at ON place_submission_comment
BEGIN
    UPDATE place_submission_comment SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER element_updated_at UPDATE OF overpass_data, osm_type, osm_id, tags, icon, category, lat, lon, created_at, deleted_at ON element
BEGIN
    UPDATE element SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER osm_user_updated_at UPDATE OF osm_data, tags, created_at, deleted_at ON osm_user
BEGIN
    UPDATE osm_user SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER user_updated_at UPDATE OF name, display_name, password, roles, saved_places, saved_areas, npub, osm_id, osm_username, geofence, created_at, deleted_at ON user
BEGIN
    UPDATE user SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER event_updated_at UPDATE OF lat, lon, name, website, starts_at, ends_at, area_id, created_at, deleted_at, status, place_osm_id, description, type, submitted_by ON event
BEGIN
    UPDATE event SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE TRIGGER note_updated_at UPDATE OF user_id, lat, lon, text, public, icon, created_at, deleted_at ON note
BEGIN
    UPDATE note SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE id = old.id;
END;
CREATE INDEX idx_user_updated_at ON "osm_user"(updated_at);
CREATE INDEX area_updated_at ON area(updated_at);
CREATE INDEX report_updated_at ON report(updated_at);
CREATE INDEX report_area_id_date ON report(area_id, date);
CREATE INDEX element_updated_at ON element(updated_at);
CREATE UNIQUE INDEX element_overpass_data_type_and_id ON element(json_extract(overpass_data, '$.type'), json_extract(overpass_data, '$.id'));
CREATE UNIQUE INDEX element_osm_type_and_id ON element(osm_type, osm_id);
CREATE INDEX element_comment_updated_at ON element_comment(updated_at);
CREATE INDEX area_element_area_id ON area_element(area_id);
CREATE INDEX area_element_element_id ON area_element(element_id);
CREATE INDEX ban_ip ON ban(ip);
CREATE INDEX ban_start_at_end_at on ban (start_at, end_at);
CREATE INDEX invoice_status ON invoice(status);
CREATE INDEX element_issue_element_id ON element_issue(element_id);
CREATE UNIQUE INDEX element_issue_element_id_code ON element_issue(element_id, code);
CREATE INDEX element_issue_updated_at ON element_issue(updated_at);
CREATE INDEX element_issue_deleted_at ON element_issue(deleted_at);
CREATE INDEX admin_name ON "user"(name);
CREATE INDEX admin_updated_at ON "user"(updated_at);
CREATE UNIQUE INDEX user_name_nocase ON "user"(name COLLATE NOCASE);
CREATE UNIQUE INDEX user_osm_id ON "user"(osm_id) WHERE osm_id IS NOT NULL;
CREATE INDEX access_token_secret ON access_token(secret);
CREATE UNIQUE INDEX area_element_area_id_element_id ON area_element(area_id, element_id);
CREATE INDEX element_event_updated_at ON element_event(updated_at);
CREATE INDEX idx_area_bbox_west ON area(bbox_west);
CREATE INDEX idx_area_bbox_south ON area(bbox_south);
CREATE INDEX idx_area_bbox_east ON area(bbox_east);
CREATE INDEX idx_area_bbox_north ON area(bbox_north);
CREATE UNIQUE INDEX place_submission_origin_external_id ON place_submission(origin, external_id);
CREATE INDEX place_report_place_id ON place_report(place_id);
CREATE INDEX place_submission_comment_place_submission_id ON place_submission_comment(place_submission_id);
CREATE INDEX place_submission_comment_user_id ON place_submission_comment(user_id);
CREATE INDEX place_submission_comment_updated_at ON place_submission_comment(updated_at);
CREATE INDEX element_lat_lon ON element(lat, lon);
CREATE INDEX place_submission_lat_lon ON place_submission(lat, lon);
CREATE INDEX element_deleted_at ON element(deleted_at);
CREATE INDEX element_event_user_created_type ON element_event(user_id, created_at, type);
CREATE INDEX element_event_type_created_at ON element_event(type, created_at);
CREATE INDEX area_type ON area(json_extract(tags, '$.type'));
CREATE INDEX event_lat_lon ON event(lat, lon);
CREATE INDEX event_updated_at ON event(updated_at, id);
CREATE INDEX note_lat_lon ON note(lat, lon);
CREATE INDEX note_user_updated ON note(user_id, updated_at, id);
CREATE INDEX note_public ON note(public) WHERE deleted_at IS NULL;
CREATE INDEX osm_element_lat_lon ON osm_element(lat, lon);
CREATE INDEX osm_element_scope ON osm_element(in_scope, visible);
CREATE INDEX osm_element_xbt ON osm_element(json_extract(tags, '$.currency:XBT'));
CREATE INDEX osm_element_history_sequence ON osm_element_history(sequence);
CREATE INDEX osm_element_history_changeset ON osm_element_history(changeset_id);
CREATE INDEX osm_element_history_edited_at ON osm_element_history(edited_at);
COMMIT;
