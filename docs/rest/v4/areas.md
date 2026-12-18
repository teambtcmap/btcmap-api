# Areas REST API (v4)

This document describes the endpoints for interacting with areas in REST API v4.

## Available Endpoints

- [Create Area](#create-area)
- [Update Area](#update-area)
- [Get Saved Areas](#get-saved-areas)
- [Set Saved Areas](#set-saved-areas)
- [Add Saved Area](#add-saved-area)
- [Delete Saved Area](#delete-saved-area)
- [Get Area Image](#get-area-image)
- [Get Area Reports](#get-area-reports)
- [Get Events by Area](events.md#get-events-by-area)

### Get Saved Areas

Returns the authenticated user's saved areas.

```bash
curl https://api.btcmap.org/v4/areas/saved
```

**Requires authentication.** See [Users API](users.md) for details.

#### Examples

```json
[
  {
    "id": 123,
    "name": "Grand Paris",
    "type": "community",
    "url_alias": "grand-paris",
    "icon": "https://static.btcmap.org/images/communities/grand-paris.jpg",
    "website_url": "https://btcmap.org/community/grand-paris"
  }
]
```

### Set Saved Areas

Replaces the authenticated user's saved areas list.

```bash
curl -X PUT https://api.btcmap.org/v4/areas/saved \
  -H "Authorization: Bearer {token}" \
  -d '[123, 456, 789]'
```

**Requires authentication.** See [Users API](users.md) for details.

#### Request Body

| Type | Example | Description |
|------|---------|-------------|
| Array of Numbers | `[123, 456]` | Array of area IDs to save. |

#### Response

Returns the updated list of saved area IDs.

```json
[123, 456, 789]
```

### Add Saved Area

Adds a single area to the authenticated user's saved areas.

```bash
curl -X POST https://api.btcmap.org/v4/areas/saved \
  -H "Authorization: Bearer {token}" \
  -d 123
```

**Requires authentication.** See [Users API](users.md) for details.

#### Request Body

| Type | Example | Description |
|------|---------|-------------|
| Number | `123` | Area ID to add. |

#### Response

Returns the updated list of saved area IDs. If the area is already saved, the list is unchanged.

```json
[123, 456, 789]
```

### Delete Saved Area

Removes a single area from the authenticated user's saved areas.

```bash
curl -X DELETE https://api.btcmap.org/v4/areas/saved/123
```

**Requires authentication.** See [Users API](users.md) for details.

#### Path Parameters

| Parameter | Type | Example | Description |
|-----------|------|---------|-------------|
| `id` | Number | `123` | **Required**. Area ID to remove. |

#### Response

Returns the updated list of saved area IDs.

```json
[456, 789]
```

### Search

Search for areas containing a specific geographic coordinate. This is useful for finding which areas (countries, communities) a particular location belongs to.

```bash
curl https://api.btcmap.org/v4/areas
```

#### Parameters

| Parameter | Type | Example | Default | Description |
|-----------|------|---------|---------|-------------|
| `lat` | Number | `48.8566` | - | **Required**. Latitude (-90 to 90). |
| `lon` | Number | `2.3522` | - | **Required**. Longitude (-180 to 180). |

#### Examples

##### Search for areas containing Paris, France

```bash
curl 'https://api.btcmap.org/v4/areas?lat=48.8566&lon=2.3522'
```

```json
[
  {
    "id": 123,
    "name": "Grand Paris",
    "type": "community",
    "url_alias": "grand-paris",
    "icon": "https://static.btcmap.org/images/communities/grand-paris.jpg",
    "website_url": "https://btcmap.org/community/grand-paris"
  }
]
```

##### Search for areas containing Phuket, Thailand

```bash
curl 'https://api.btcmap.org/v4/areas?lat=7.9&lon=98.3'
```

```json
[
  {
    "id": 671,
    "name": "Phuket Bitcoin",
    "type": "community",
    "url_alias": "bitcoin-powerhouse",
    "icon": "https://static.btcmap.org/images/areas/671_square.jpg",
    "website_url": "https://btcmap.org/community/bitcoin-powerhouse",
    "upcoming_events": [
      {
        "id": 122,
        "lat": 7.899971135374869,
        "lon": 98.36758749588596,
        "name": "Central Bitcoin Meetup",
        "website": "https://www.meetup.com/phuket-bitcoin-meetup/",
        "status": "live",
        "starts_at": "2026-09-25T19:00:00Z",
        "ends_at": "2026-09-25T22:00:00Z"
      }
    ]
  }
]
```

#### Response Fields

| Name | Type | Example | Description |
|------|------|---------|-------------|
| `id` | Number | `123` | BTC Map Area ID. |
| `name` | String | `Paris` | Area name. |
| `type` | String | `cities` | Area type (country, community). |
| `url_alias` | String | `paris` | URL-friendly identifier for the area. |
| `icon` | String or null | `https://static.btcmap.org/images/areas/123.png` | Square icon URL for the area, if set. |
| `website_url` | String | `https://btcmap.org/country/th` | URL to the BTC Map page for this area. |
| `upcoming_events` | Array of Event | `[]` | Upcoming events whose location falls inside this area's geometry. Only populated when `lat` and `lon` are provided. See [Event](#event-object) below. |

#### Event Object

Each entry in `upcoming_events` matches the [Events API](events.md) response shape.
Only `live` events are included; `pending` and `rejected` submissions are never
published through the area endpoints.

| Name | Type | Example | Description |
|------|------|---------|-------------|
| `id` | Number | `122` | Event ID. |
| `lat` | Number | `7.9` | Event latitude. |
| `lon` | Number | `98.3` | Event longitude. |
| `name` | String | `Central Bitcoin Meetup` | Event name. |
| `website` | String | `https://example.com` | Event website. |
| `status` | String | `live` | Review state: `pending`, `live` or `rejected`. |
| `submitted_by` | Object, omitted when unknown | `{ "id": 42, "name": "satoshi" }` | `id` and `name` of the user who submitted the event. |
| `starts_at` | String (RFC 3339) | `2026-09-25T19:00:00Z` | Event start time. |
| `ends_at` | String (RFC 3339), omitted when absent | `2026-09-25T22:00:00Z` | Event end time, if set. |

The endpoint has two mutually exclusive modes, selected by the query parameters:

- **Search mode** (the default): pass any of `lat`, `lon` or `type` and get the
  `AreaSearchResult` shape documented above.
- **Sync mode**: pass any of `fields`, `updated_since`, `limit` or
  `include_deleted` to page through the area change log.

Mixing a search parameter with a sync parameter returns `400 invalid_input`:

```bash
curl 'https://api.btcmap.org/v4/areas?lat=48.8566&lon=2.3522&fields=id'
```

### Sync Areas

Incrementally fetch area changes for an offline cache. Raw `tags` are never
returned wholesale; each value is surfaced through a named field instead.
Geometry is available through `bbox` (compact) or the full `geo_json` polygon,
which is only sent when explicitly requested in `fields`.

```bash
curl 'https://api.btcmap.org/v4/areas?fields=id,name,type,url_alias,icon,bbox,updated_at
  &updated_since=2025-06-11T00:00:00Z
  &include_deleted=true'
```

#### Parameters

| Parameter | Type | Example | Default | Description |
|-----------|------|---------|---------|-------------|
| `fields` | String | `id,name,updated_at` | `id` | Comma-separated field projection. Only these fields are returned, plus `id`. See [Sync Fields](#sync-fields). |
| `updated_since` | String (RFC 3339) | `2025-06-11T00:00:00Z` | `1970-01-01T00:00:00Z` | Return areas whose `updated_at` is strictly after this instant. Omit it for a full snapshot. |
| `limit` | Number | `1000` | unlimited | Maximum number of areas to return. |
| `include_deleted` | Boolean | `true` | `false` | Include soft-deleted areas (tombstones). Implied when `deleted_at` is in `fields`. |
| `lang` | String | `ru` | base tag | Two-letter language code used to localize `name` and `description`. |

#### Sync Fields

Unknown field names are ignored. `id` is always returned.

| Field | Type | Description |
|-------|------|-------------|
| `id` | Number | BTC Map Area ID. |
| `name` | String | Area name, localized with `lang` when its `name:<lang>` tag exists. |
| `type` | String | Area type (country, community, etc.). |
| `url_alias` | String | URL-friendly identifier for the area. |
| `icon` | String | Square icon URL (`icon:square`), omitted when unset. |
| `icon_wide` | String | Wide icon URL (`icon:wide`), omitted when unset. |
| `website_url` | String | URL to the BTC Map page for this area. |
| `description` | String | Area description, localized with `lang`. |
| `localized_name` | Object | Every `name:<lang>` tag whose language suffix is exactly two characters, keyed by that code (e.g. `{"en": "Paris", "fr": "Paris"}`). Omitted when the area has none. Lets an offline client pick the name itself instead of a round trip per language. |
| `localized_description` | Object | Every `description:<lang>` tag whose language suffix is exactly two characters, keyed by that code. Omitted when the area has none. Mirrors `localized_name`. |
| `bbox` | Array of 4 numbers | `[west, south, east, north]`, omitted when the area has no bbox of its own. |
| `geo_json` | Object | Full GeoJSON geometry/feature/feature collection, exactly as stored. Omitted when the area has no geometry. Large; request it only when the client needs the polygon itself. |
| `created_at` | String (RFC 3339) | Creation timestamp. |
| `updated_at` | String (RFC 3339) | Last update timestamp; use as the next `updated_since` cursor. |
| `deleted_at` | String (RFC 3339) | Tombstone timestamp. Present only for deleted areas when tombstones are included. |
| `verified_at` | String (`YYYY-MM-DD`) | Last verification date, from the `verified:date` tag. Omitted when the area has never been verified. |

#### Examples

A sync request for the fields a map needs:

```bash
curl 'https://api.btcmap.org/v4/areas?fields=id,name,type,icon,bbox&updated_since=2025-06-11T00:00:00Z'
```

```json
[
  {
    "id": 123,
    "name": "Grand Paris",
    "type": "community",
    "icon": "https://static.btcmap.org/images/communities/grand-paris.jpg",
    "bbox": [2.22, 48.81, 2.47, 48.91]
  }
]
```

An empty `fields` returns only `id`, which is enough to detect new and changed
areas:

```bash
curl 'https://api.btcmap.org/v4/areas?updated_since=2025-06-11T00:00:00Z'
```

```json
[{ "id": 123 }]
```

### Create Area

Creates a new area.

```bash
curl -X POST https://api.btcmap.org/v4/areas \
  -H "Authorization: Bearer {token}" \
  -H "Content-Type: application/json" \
  -d '{
    "name": "Grand Paris",
    "type": "community",
    "url_alias": "grand-paris",
    "geo_json": {
      "type": "Feature",
      "properties": {},
      "geometry": {
        "type": "Polygon",
        "coordinates": [[[2.22, 48.81], [2.47, 48.81], [2.47, 48.91], [2.22, 48.91], [2.22, 48.81]]]
      }
    },
    "description": "Greater Paris metropolitan region.",
    "contact": { "telegram": "https://t.me/grandparis" }
  }'
```

**Requires authentication.** Only area managers, admins and roots may create
areas. A caller whose geofence is non-empty is rejected with `403 forbidden`,
since a new top-level area would fall outside every area they are allowed to
manage (mirrors the legacy RPC `add_area`).

Generic area `tags` are never accepted. The body is a fixed set of well-known
fields, and `contact` is filtered against an allowlist, so unknown or
server-managed keys are silently ignored.

#### btcmap-cli

The [btcmap-cli](https://github.com/teambtcmap/mapctl) `area add` command calls
this endpoint:

```bash
btcmap-cli area add \
  --alias grand-paris \
  --type community \
  --name "Grand Paris" \
  --geojson '{"type":"Feature","properties":{},"geometry":{"type":"Polygon","coordinates":[[[2.22,48.81],[2.47,48.81],[2.47,48.91],[2.22,48.91],[2.22,48.81]]]}}'
```

`--name` defaults to `--alias` when omitted. The CLI strips the trailing `/rpc`
from the configured server URL to reach the v4 REST API and authenticates with
the stored API key.

#### Request Body

| Field | Type | Example | Description |
|-------|------|---------|-------------|
| `name` | String | `Grand Paris` | **Required**. Area name. Must not be blank. |
| `type` | String | `community` | **Required**. Area type (e.g. `country`, `community`). Must not be blank. |
| `url_alias` | String | `grand-paris` | **Required**. URL-friendly identifier. Must not be blank, exceed 128 bytes, contain control characters, or already be taken. |
| `geo_json` | Object | GeoJSON | **Required**. A valid GeoJSON feature, geometry or feature collection. Drives the bounding box and the place-to-area mapping. |
| `description` | String | `Greater Paris...` | Optional. Blank values are ignored. |
| `verified_at` | String | `2026-01-06` | Optional. Last verification date as `YYYY-MM-DD`, stored as the `verified:date` tag. Blank values are ignored; any other format is rejected. |
| `contact` | Object | `{ "telegram": "..." }` | Optional. Well-known contact channels keyed by bare channel name. Values must be strings. Only allowlisted channels are written, as `contact:<name>`; anything else is dropped. |

#### Contact Channels

Only the following `contact` keys are persisted (stored as `contact:<name>`).
Values must be strings; a non-string value is rejected with `400 invalid_input`.
`null` and blank values are ignored.

`discord`, `email`, `eventbrite`, `facebook`, `geyser`, `github`, `instagram`,
`line`, `linkedin`, `luma`, `matrix`, `meetup`, `nostr`, `phone`, `reddit`,
`rss`, `satlantis`, `signal`, `simplex`, `telegram`, `twitter`, `website`,
`whatsapp`, `youtube`

#### Response

Returns the created [Area](#get-area) object.

```json
{
  "id": 123,
  "name": "Grand Paris",
  "type": "community",
  "url_alias": "grand-paris",
  "icon": null,
  "icon_wide": null,
  "website_url": "https://btcmap.org/community/grand-paris",
  "description": "Greater Paris metropolitan region.",
  "verified_at": null
}
```

The endpoint returns `400 invalid_input` for a blank `name`/`type`/`url_alias`,
malformed `geo_json`, a non-string `contact` value, a `verified_at` that is not
`YYYY-MM-DD`, an over-long or control-character `url_alias`, or an
already-taken `url_alias`.

`url_alias` values are stored verbatim apart from surrounding whitespace, so
case, spaces and accented characters are preserved (matching the aliases that
already exist). Uniqueness is checked against all areas, including soft-deleted
ones: a retired area keeps its alias reserved so historical links cannot
silently point at a different place. The same rule applies to the RPC `add_area`
method.

### Update Area

Partially updates an area. Only the fields you send are changed; `url_alias` is
immutable.

```bash
curl -X PATCH https://api.btcmap.org/v4/areas/grand-paris \
  -H "Authorization: Bearer {token}" \
  -H "Content-Type: application/json" \
  -d '{
    "name": "Grand Paris",
    "description": "Greater Paris metropolitan region.",
    "contact": { "telegram": "https://t.me/grandparis" }
  }'
```

**Requires authentication.** Only area managers, admins and roots may update
areas. Unlike [Create Area](#create-area), a caller may have a non-empty
geofence as long as the target area is inside it; otherwise the request is
rejected with `403 forbidden`.

A caller with a non-empty geofence may edit their own area's attributes but not
its geometry: changing `geo_json` would redraw the boundary and let them escape
the geofence that scopes them, so it is rejected with `403 forbidden` even for
an area inside their geofence. Geometry changes are reserved for callers with no
geofence.

#### btcmap-cli

The [btcmap-cli](https://github.com/teambtcmap/mapctl) `area update` command calls
this endpoint:

```bash
btcmap-cli area update grand-paris \
  --name "Grand Paris" \
  --description "Greater Paris metropolitan region." \
  --contact telegram=https://t.me/grandparis
```

Only the flags you pass are sent. Use `--clear-description` to remove the
description and `--clear-contact <channel>` to remove a contact channel;
`--contact` may be repeated to set several channels, and `--geojson` replaces the
geometry. Like the other area commands, the CLI strips the trailing `/rpc` from
the configured server URL to reach the v4 REST API and authenticates with the
stored API key.

`{id}` accepts a numeric id or a `url_alias`. The body accepts the same fields as
create except `url_alias`, and every field is optional:

| Field | Type | Description |
|-------|------|-------------|
| `name` | String | New area name. Must not be blank. |
| `type` | String | New area type. Must not be blank. |
| `geo_json` | Object | New geometry. Must be valid GeoJSON. Drives the bounding box and the place-to-area mapping. `null` is rejected, and callers with a non-empty geofence may not change it at all. |
| `description` | String\|null | New description. `null` clears it; blank values are ignored. |
| `verified_at` | String\|null | New verification date (`YYYY-MM-DD`). `null` clears it; blank values are ignored; any other format is rejected. |
| `contact` | Object | Contact channels to change, filtered against the same allowlist as create and stored as `contact:<name>`. A `null` value clears that channel; a blank value is ignored. |

Fields that are omitted are left unchanged, and unknown or server-managed keys
(`url_alias`, generic `tags`, icons, bbox columns) are silently ignored.
`url_alias` cannot be changed.

Returns the updated [Area](#get-area) object.

The endpoint returns `400 invalid_input` for a blank `name`/`type`, malformed or
`null` `geo_json`, a non-string `contact` value, or a `verified_at` that is not
`YYYY-MM-DD`, and `404 not_found` when no area matches `{id}`.

### Get Area

```
curl https://api.btcmap.org/v4/areas/{id}
```

Retrieves a specific area by its ID or alias (url slug).

#### Path Parameters

| Parameter | Type | Example | Default | Description |
|-----------|------|---------|---------|-------------|
| `id` | String | `123` or `grand-paris` | - | **Required**. Area ID (numeric) or alias (url slug). |

#### Query Parameters

| Parameter | Type | Example | Default | Description |
|-----------|------|---------|---------|-------------|
| `lang` | String | `ru` | - | Two-letter language code. Localized `name:<lang>`/`description:<lang>` tags are preferred, falling back to `name:en`/`description:en` and then the base `name`/`description` tag. |

#### Examples

##### Get Area by ID

```bash
curl 'https://api.btcmap.org/v4/areas/123'
```

```json
{
  "id": 123,
  "name": "Grand Paris",
  "type": "community",
  "url_alias": "grand-paris",
  "icon": "https://static.btcmap.org/images/communities/grand-paris.jpg",
  "website_url": "https://btcmap.org/community/grand-paris",
  "description": "Grand Paris area covering the greater Paris metropolitan region.",
  "verified_at": null,
  "maintainers": [
    {
      "id": 42,
      "name": "satoshi",
      "display_name": "Satoshi"
    }
  ]
}
```

##### Get Area by Alias

```bash
curl 'https://api.btcmap.org/v4/areas/grand-paris'
```

```json
{
  "id": 123,
  "name": "Grand Paris",
  "type": "community",
  "url_alias": "grand-paris",
  "icon": "https://static.btcmap.org/images/communities/grand-paris.jpg",
  "website_url": "https://btcmap.org/community/grand-paris",
  "description": "Grand Paris area covering the greater Paris metropolitan region.",
  "verified_at": null,
  "maintainers": [
    {
      "id": 42,
      "name": "satoshi",
      "display_name": "Satoshi"
    }
  ]
}
```

#### Response Fields

| Name | Type | Example | Description |
|------|------|---------|-------------|
| `id` | Number | `123` | BTC Map Area ID. |
| `name` | String | `Grand Paris` | Area name. |
| `type` | String | `community` | Area type (country, region, community, etc.). |
| `url_alias` | String | `grand-paris` | URL-friendly identifier for the area. |
| `icon` | String or null | `https://static.btcmap.org/images/communities/grand-paris.jpg` | Square icon URL for the area, if set. |
| `website_url` | String | `https://btcmap.org/community/grand-paris` | URL to the BTC Map page for this area. |
| `description` | String | `Grand Paris area...` | Area description, if available. |
| `verified_at` | String or null | `2026-01-06` | Last verification date (`YYYY-MM-DD`), if the area has been verified. |
| `maintainers` | Array of objects | `[{"id": 42, "name": "satoshi", "display_name": "Satoshi"}]` | Non-deleted users with an `admin`, `event_manager` or `area_manager` role whose geofence includes this area. `display_name` is `null` when unset. |

### Get Area Image

Supports on-the-fly raster resizing so clients can request exactly the
dimensions they need without downloading a multi-megabyte master asset.

```bash
curl -o area.png 'https://api.btcmap.org/v4/areas/grand-paris/image?type=square'
```

#### Path Parameters

| Parameter | Type | Example | Description |
|-----------|------|---------|-------------|
| `id` | String | `123` or `grand-paris` | **Required**. Area ID (numeric) or alias (url slug). |

#### Query Parameters

| Parameter | Type | Example | Default | Description |
|-----------|------|---------|---------|-------------|
| `type` | String | `square` | - | **Required**. Which icon variant to fetch (e.g. `square`, `wide`). |
| `w` | Integer | `256` | source width | Maximum output width in pixels. See [Resizing](#resizing) below. |
| `h` | Integer | `256` | source height | Maximum output height in pixels. See [Resizing](#resizing) below. |

`w` and `h` must each be greater than `0` when provided; a value of `0`
returns `400 invalid_input`.

#### Resizing

Both `w` and `h` are optional. They are interpreted as maximum bounds — the
endpoint never upscales a smaller image.

- Both omitted → original bytes returned unchanged.
- Only `w` provided → scales `w` to the requested value, `h` derived from the
  source aspect ratio. Returns the original if the source is already narrower.
- Only `h` provided → mirror of the above.
- Both provided → fits the source into the `w`×`h` box, preserving the aspect
  ratio (smaller of the two ratios wins). If the source already fits, it is
  returned unchanged.

When the source and target dimensions match, the original bytes are returned
verbatim — no re-encoding is performed.

Only raster formats that can be both decoded and re-encoded are resized
(PNG, JPEG, WebP). Other formats are returned as-is:

- **SVG** (vector) → always returned as-is regardless of `w`/`h`, since
  raster resizing would defeat the point of vector data.
- **BMP or unknown** → returned as-is; the server cannot re-encode them.

The response `Content-Type` is set from the stored bytes (e.g. `image/png`,
`image/jpeg`, `image/svg+xml`), so clients can pipe the body straight to
disk or an `<img>` tag.

#### Examples

##### Fetch an area icon at its native size

```bash
curl -o square.png 'https://api.btcmap.org/v4/areas/grand-paris/image?type=square'
```

##### Resize to a thumbnail

```bash
curl -o thumb.png 'https://api.btcmap.org/v4/areas/grand-paris/image?type=square&w=128&h=128'
```

This fits the source into a 128×128 box while preserving the aspect ratio.

##### Resize by width only

```bash
curl -o banner.png 'https://api.btcmap.org/v4/areas/grand-paris/image?type=wide&w=600'
```

The height is derived from the source aspect ratio; the image is never
stretched vertically.

##### Upsize requests return the original

```bash
curl -o big.png 'https://api.btcmap.org/v4/areas/grand-paris/image?type=square&w=4000&h=4000'
```

If the stored image is smaller than 4000×4000, the original bytes are
returned unchanged.

### Get Area Reports

Returns the daily aggregate report history for a single area, oldest first.

```bash
curl https://api.btcmap.org/v4/areas/grand-paris/reports
```

These are **area aggregate reports** (the same rows served by the global
`/v2/reports` and `/v3/reports` feeds), not [place reports](place-reports.md).
An area report is a daily snapshot of how many places the area contained and
how many were verified, so the time series cannot be re-derived from the
current place data.

#### Path Parameters

| Parameter | Type | Example | Description |
|-----------|------|---------|-------------|
| `id` | String | `123` or `grand-paris` | **Required**. Area ID (numeric) or alias (url slug). |

#### Query Parameters

| Parameter | Type | Example | Default | Description |
|-----------|------|---------|---------|-------------|
| `limit` | Integer | `365` | full history | Maximum number of rows to return. Must be greater than `0`; values above `10000` are capped at `10000`. |

#### Response

A JSON array of report rows in **chronological ascending order**
(`ORDER BY date ASC, id ASC`), so the rows are ready to plot and the latest
row is last. A known area with no report rows yet returns `200 []`; only an
unknown id or alias returns `404`.

```json
[
  {
    "id": 12345,
    "date": "2026-04-30",
    "tags": {
      "total_elements": 245,
      "total_elements_onchain": 198,
      "total_elements_lightning": 173,
      "total_elements_lightning_contactless": 42,
      "total_atms": 6,
      "total_merchants": 239,
      "total_exchanges": 6,
      "up_to_date_elements": 210,
      "up_to_date_percent": 85,
      "outdated_elements": 35,
      "legacy_elements": 12,
      "avg_verification_date": "2026-03-14T00:00:00.000000000Z"
    },
    "created_at": "2026-04-30T02:11:07.123Z",
    "updated_at": "2026-04-30T02:11:07.123Z"
  }
]
```

`area_id` is omitted from each row because the path already scopes the result
to one area.

#### Response Fields

| Name | Type | Example | Description |
|------|------|---------|-------------|
| `id` | Number | `12345` | Report row ID. |
| `date` | String (`YYYY-MM-DD`) | `2026-04-30` | The day the snapshot describes. |
| `tags` | Object | | Aggregate counts for that day. See [Report Tags](#report-tags) below. |
| `created_at` | String (RFC 3339) | `2026-04-30T02:11:07.123Z` | When the row was created. |
| `updated_at` | String (RFC 3339) | `2026-04-30T02:11:07.123Z` | When the row was last updated. |

#### Report Tags

Every numeric field defaults to `0` when the stored row predates the field, so
older rows are always safe to read. `total_merchants` and `total_exchanges`
fall back to `total_elements − total_atms` and `total_atms` respectively when
their keys are absent.

| Name | Type | Description |
|------|------|-------------|
| `total_elements` | Number | Total places in the area. |
| `total_elements_onchain` | Number | Places accepting on-chain payments. |
| `total_elements_lightning` | Number | Places accepting Lightning payments. |
| `total_elements_lightning_contactless` | Number | Places accepting contactless Lightning payments. |
| `total_atms` | Number | Bitcoin ATMs in the area. |
| `total_merchants` | Number | Merchants in the area. Falls back to `total_elements − total_atms`. |
| `total_exchanges` | Number | Exchanges in the area. Falls back to `total_atms`. |
| `up_to_date_elements` | Number | Places verified recently enough to count as up to date. |
| `up_to_date_percent` | Number | Percentage of places that are up to date, truncated to an integer. |
| `outdated_elements` | Number | Places that are not up to date. |
| `legacy_elements` | Number | Places using a legacy payment format. |
| `avg_verification_date` | String (RFC 3339) or omitted | Average verification date, if any place had one. |
