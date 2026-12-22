# Activity REST API (v4)

This document describes the endpoint for fetching a merged feed of
place-related activity in REST API v4.

## Available Endpoints

- [Get Activity Feed](#get-activity-feed)
- [Get Area Activity History](#get-area-activity-history)

### Get Activity Feed

```bash
curl --request GET https://api.btcmap.org/v4/activity
```

Returns a merged, time-sorted feed of recent place activity — creates,
updates, deletes, comments, and paid boosts — sorted newest-first. The
response is a flat array; each item carries a `type` discriminating the
kind of activity. Results can be scoped to one or more areas, one or
more places, or the combination of both.

This endpoint is **public** — no authentication header is required.

#### Parameters

| Parameter | Type | Example | Default | Description |
|-----------|------|---------|---------|-------------|
| `days` | Integer | `7` | `1` | Lookback window in days. Must be `1 <= days <= 3650`. |
| `area` | String (ID or alias) | `germany` | - | Scope to a single area. Accepts the numeric area ID or the `url_alias`. Ignored when `areas` is provided. |
| `areas` | Comma-separated list of IDs / aliases | `germany,berlin` | - | Scope to multiple areas. Takes precedence over `area`. |
| `places` | Comma-separated list of integer place IDs | `38625,23143` | - | Scope to explicit places. Accepts at most 500 comma-separated values. |

When both `areas` and `places` are provided, the element set is the
**union** of elements belonging to any of the areas plus the explicit
place IDs. Duplicates are removed server-side, so saving a country
*and* a specific place inside that country will not produce duplicate
activity items.

#### Response Shape

```jsonc
[
  {
    "type": "place_added",          // place_added | place_updated | place_deleted | place_commented | place_boosted
    "place_id": 38625,
    "place_name": "Example Cafe",   // optional
    "osm_user_id": 12345,           // optional; present for place_added / place_updated / place_deleted
    "osm_user_name": "alice",       // optional; matches osm_user_id
    "osm_user_tip": "lightning:…",  // optional; parsed from the OSM user's description
    "comment": "great spot",        // optional; present for place_commented
    "duration_days": 30,            // optional; present for place_boosted
    "image": "https://api.btcmap.org/og/element/38625",
    "date": "2026-04-20T12:00:00Z"
  }
]
```

#### Examples

##### Global activity, last 24 hours

```bash
curl --request GET https://api.btcmap.org/v4/activity | jq
```

##### All activity in Germany over the last week

```bash
curl --request GET "https://api.btcmap.org/v4/activity?area=germany&days=7" | jq
```

##### Activity for a user's saved places and saved areas

```bash
curl --request GET \
  "https://api.btcmap.org/v4/activity?areas=1,2&places=38625,23143&days=30" | jq
```

#### Error Cases

| HTTP status | `code` | Condition |
|-------------|--------|-----------|
| 400 | `invalid_input` | `days` outside `[1, 3650]`. |
| 400 | `invalid_input` | `places` contains a non-integer value. |
| 400 | `invalid_input` | `places` contains more than 500 comma-separated values. |
| 404 | `not_found` | An ID or alias in `area` / `areas` does not resolve to an area. |

### Get Area Activity History

```bash
curl --request GET https://api.btcmap.org/v4/areas/germany/activity
```

Returns a newest-first merged history of events for the active places in an
area. Every item has a `type` discriminator and shares `place_id`, optional
`place_name`, and `date`:

- `osm` — human-readable OpenStreetMap edit history. Each place is mapped to
  its `osm_element` archive identity, and every archived `osm_element_history`
  version in the requested window is diffed against the previous version to
  describe exact tag changes such as `Added website = https://example.com` or
  `Changed opening_hours from old to new`. `summary` is shortened to
  `<OSM user> added <place name>` for the first archived in-scope version
  (whether OSM version 1 or a later version that first added Bitcoin tags), and
  to `<OSM user> verified <place name>` when only the verification dates
  (`check_date` and/or `check_date:currency:XBT`) change, and to
  `<OSM user> moved <place name>` for a coordinate-only move. Regular updates
  mention the tag and old/new values for a single tag change, action verbs plus
  tag names for two tag changes (`updated check_date and deleted
  check_date:currency:XBT`), and just the tag count when more than two tags
  changed (`<OSM user> updated 4 tags for <place name>`). The `changes` array
  always keeps the exact old/new values. Versions without a meaningful tag,
  visibility, or coordinate change are omitted. `user_id` is the BTC Map user
  linked to the edit's OSM account and is omitted when no BTC Map account is
  linked.
- `comment` — a public comment posted on a place. Includes `comment_id`,
  `comment`, `anonymous`, and optional `user_id` (the comment author's BTC Map
  user ID; omitted for anonymous comments or legacy rows without an author).
  Pending-payment and deleted comments are omitted.
- `boost` — a paid boost for a place. Includes `duration_days`.

The `limit` parameter caps the total number of merged events returned.

This endpoint is **public** — no authentication header is required.

#### Parameters

| Parameter | Type | Example | Default | Description |
|-----------|------|---------|---------|-------------|
| `days` | Integer | `7` | `30` | Lookback window in days. Must be `1 <= days <= 3650`. |
| `limit` | Integer | `50` | `100` | Maximum merged events to return. Must be `>= 1`; values above `1000` are clamped to `1000`. |

#### Response Shape

```jsonc
[
  {
    "type": "osm",
    "place_id": 38625,
    "place_name": "Example Cafe", // optional
    "osm_type": "node",
    "osm_id": 123456789,
    "version": 3,
    "changeset_id": 987654,            // optional
    "user_id": 42,                     // optional; BTC Map user linked to the OSM account
    "osm_user_id": 12345,              // optional
    "osm_user_name": "alice",          // optional
    "osm_url": "https://www.openstreetmap.org/node/123456789",
    "summary": "alice changed website from https://old.example to https://new.example for Example Cafe",
    "changes": [
      {
        "type": "tag_changed",         // tag_added | tag_removed | tag_changed | deleted | restored | moved
        "key": "website",
        "old_value": "https://old.example",
        "new_value": "https://new.example",
        "description": "Changed website from https://old.example to https://new.example"
      }
    ],
    "date": "2026-04-20T12:00:00Z"
  },
  {
    "type": "comment",
    "place_id": 38625,
    "place_name": "Example Cafe", // optional
    "comment_id": 1044,
    "comment": "Great coffee",
    "anonymous": false,
    "user_id": 42,                // optional; omitted when anonymous
    "date": "2026-04-19T09:30:00Z"
  },
  {
    "type": "boost",
    "place_id": 38625,
    "place_name": "Example Cafe", // optional
    "duration_days": 30,
    "date": "2026-04-18T08:00:00Z"
  }
]
```

#### Error Cases

| HTTP status | `code` | Condition |
|-------------|--------|-----------|
| 400 | `invalid_input` | `days` outside `[1, 3650]` or `limit < 1`. |
| 400 | `invalid_input` | Area ID is longer than 128 characters. |
| 404 | `not_found` | The area ID or alias does not resolve to an area. |
