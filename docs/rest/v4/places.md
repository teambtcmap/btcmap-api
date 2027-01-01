# Places REST API (v4)

This document describes the endpoints for interacting with places in REST API v4.

## Available Endpoints

- [Chronological Sync](#chronological-sync)
- [Search](#search)
- [Fetch Place](#fetch-place)
- [Fetch Place History](#fetch-place-history)
- [Fetch Place Comments](#fetch-place-comments)
- [Fetch Place Issues](#fetch-place-issues)
- [Fetch Place OpenGraph Image](#fetch-place-opengraph-image)
- [Place Images](place-images.md)
- [Get Saved Places](#get-saved-places)
- [Set Saved Places](#set-saved-places)
- [Add Saved Place](#add-saved-place)
- [Delete Saved Place](#delete-saved-place)

### Chronological Sync

Caching clients are advised to use this endpoint to sync all places and then request lightweight patches containing only the latest changes. By using the `updated_since` and `limit` parameters, a client can incrementally process the entire history until it reaches the tip, a process similar to Bitcoin's Initial Block Download (IBD) and progressive sync.

Bundling a recent snapshot with your app provides resilience against BTC Map server outages and offline functionality for users with poor or censored internet access.

```bash
curl https://api.btcmap.org/v4/places
```

#### Parameters

| Parameter | Type | Example | Default | Description |
|-----------|------|---------|---------|-------------|
| `fields` | String | `id,name,icon` | `id` | A comma-separated list of requested fields. |
| `updated_since` | ISO 8601 datetime | `2025-01-01T00:00:00Z` | `1970-01-01T00:00:00Z` | Filter places updated since this time. |
| `include_deleted` | Boolean | `true` | `false` | Whether to include deleted places. |
| `limit` | Integer | `5` | - | Limit the number of places returned. |

The `include_deleted` parameter is not needed for an initial cold sync but is essential afterward to evict places from your cache when they are deleted.

##### Field Selection

The `fields` parameter allows you to request specific fields to be included in the response, which can improve performance for large requests.

Available fields include:

| Name | Type | Example | Description |
|------|------|---------|-------------|
| `id` | Number | `3213` | BTC Map Place ID. Returned by default. |
| `lat` | Number | `53.2689435` | Place latitude. |
| `lon` | Number | `9.8538715` | Place longitude. |
| `icon` | String | `cafe` | [Material Icons](https://fonts.google.com/icons) identifier. |
| `name `| String | `Der Schafstall` | Place Name. Defaults to English, if available. |
| `address` | String | `5, Nowhere St.` | Place address, if known. |
| `opening_hours` | String | `Mo-Fr 08:00-12:00` | Check [OSM Wiki](https://wiki.openstreetmap.org/wiki/Key:opening_hours) for detailed format spec. |
| `comments` | Number | `2` | Number of comments. The comments themselves can be fetched via [Get Comments by Place ID](#get-comments) |
| `created_at` | ISO 8601 datetime | `2025-01-01T00:00:00Z `| Returns a date when BTC Map started tracking that place. |
| `updated_at` | ISO 8601 datetime | `2025-01-01T00:00:00Z` | Last change timestamp. Can be used for incremental sync. |
| `deleted_at` | ISO 8601 datetime | `2025-01-01T00:00:00Z `| BTC Map API can return deleted places on request, to help client apps purge their caches. |
| `verified_at` | ISO 8601 date | `2025-02-03` | Last verification date. Recently verified places are more reliable so you might express it somehow in your app. You can also filter out places which haven't been verified for quite some time. |
| `osm_id` | String | `node:1234` | OSM identifier, when available. |
| `osm_url` | URL | `https://www.openstreetmap.org/node/12098197068` | OSM URL, when available. |
| `phone` | String | `+60652249252` | Phone number associated with this POI. |
| `website` | URL | `https://www.openstreetmap.org` | Raw [OSM tags](https://wiki.openstreetmap.org/wiki/Key%3Awebsite) are not guaranteed to be URLs. We force-convert them and filter out invalid URLs to simplify client code. |
| `twitter` | URL | `https://x.com/barberosdelopez` | Raw [OSM tags](https://wiki.openstreetmap.org/wiki/Key:contact:twitter) are not guaranteed to be URLs. We force-convert them and filter out invalid URLs to simplify client code. |
| `facebook` | URL |` https://www.facebook.com/Gr33nPapaya` | Raw [OSM tags](https://wiki.openstreetmap.org/wiki/Key:contact:facebook) are not guaranteed to be URLs. We force-convert them and filter out invalid URLs to simplify client code. |
| `instagram` | URL | `https://www.instagram.com/vempromix23` | Raw [OSM tags](https://wiki.openstreetmap.org/wiki/Key:contact:instagram) are not guaranteed to be URLs. We force-convert them and filter out invalid URLs to simplify client code. |
| `line` | URL | `https://page.line.me/gcs8865c`| Raw [OSM tags](https://wiki.openstreetmap.org/wiki/Key:contact:line) are not guaranteed to be URLs. We force-convert them and filter out invalid URLs to simplify client code. |
| `telegram` | URL | `https://t.me/AmsterdamCS`| Raw [OSM tags](https://wiki.openstreetmap.org/wiki/Key:contact:telegram) are not guaranteed to be URLs. We force-convert them and filter out invalid URLs to simplify client code. |
| `email` | email | `foo@bar.com` | Email address that can be used to contact a place. |
| `boosted_until` | ISO 8601 datetime | `2025-01-01T00:00:00Z` | This property indicates that a place is currently boosted, which is a good quality signal and you can display such places differently. |
| `required_app_url` | URL | `https://www.qerko.com` | An additional app may be necessary at some locations to convert non-standard QR codes into the standard formats supported by most Bitcoin wallets. |
| `description` | String | `Bitcoin ATM located inside of coffee shop.` | See [OSM Wiki](https://wiki.openstreetmap.org/wiki/Key:description) for guidance and what to expect. |
| `image` | String | `https://cryptomonkey.net/images/points/BT300675_01.jpg` | See [OSM Wiki](https://wiki.openstreetmap.org/wiki/Key:image) for guidance and what to expect. |
| `payment_provider` | String | `square` | In a rare case when there are multiple payment providers, they will be separated by commas. |
| `osm:<tag_name>` | String | `osm:addr:city` | Additional [OSM tags](https://wiki.openstreetmap.org/wiki/Tags) can be included by using this  prefex. |

#### Examples:

##### Fetch All Places With Location and Name

```bash
curl 'https://api.btcmap.org/v4/places?fields=id,lat,lon,name'
```

```json
[
  {
    "id": 4829,
    "lat": 53.2689435,
    "lon": 9.8538715,
    "name": "Der Schafstall"
  },
  {
    "id": 5657,
    "lat": 47.049463,
    "lon": 8.3088867,
    "name": "das weisse schaf"
  },
  {
    "id": 12849,
    "lat": 16.597969,
    "lon": -22.9057133,
    "name": "Ocean Café Hotel"
  }
]
```

### Search

This method has two main use cases:

1. Client apps without cache, which need to fetch the places on demand for a small region (usually user map viewport). This endpoint is fairly optimized and you can call it every time user moves the map.
2. Client apps requiring server-side search. You can search places by area, name and also by payment provider.

#### Parameters

| Parameter          | Type   | Example          | Comments                                                         |
|--------------------|--------|------------------|------------------------------------------------------------------|
| `lat`              | Number | `1.23`           | You also need to set `radius_km` in order to use this parameter. |
| `lon`              | Number | `4.56`           | You also need to set `radius_km` in order to use this parameter. |
| `radius_km`        | Number | `15`             | Search radius, in kilometers.                                    |
| `name`             | String | `Bitcoin Coffee` | At least three letters are required.                             |
| `tag_name`         | String | `payment:coinos` | OSM tag.                                                         |
| `tag_value`        | String | `yes`            | OSM tag.                                                         |

#### Examples

##### Search Places by Payment Provider

Let's fetch all the places using [Coinos](https://coinos.io/), a popular Canadian Bitcoin-only payment provider.

```bash
curl 'https://api.btcmap.org/v4/places/search/?tag_name=payment:coinos&tag_value=yes'
```

```json
[
  {
    "id": 28779,
    "lat": 49.1055648,
    "lon": -121.9641064,
    "icon": "menu_book",
    "name": "The Owl and The Cat Bookery",
    "address": "45655 Tamihi Way Chilliwack V2R 2M3",
    "opening_hours": "Mo-Fr 11:00-17:30 Sa 11:00-17:00 Su 12:00-16:00",
    "created_at": "2025-09-17T08:22:03.855Z",
    "updated_at": "2025-09-18T13:12:31.723Z",
    "verified_at": "2025-09-18T00:00:00Z",
    "osm_id": "node:13149030952",
    "phone": "+1-604-846-6332",
    "website": "https://owlandcat.ca",
    "email": "owlcatbookery@gmail.com"
  }
]
```

##### Search Places by Payment Provider and Name

Search filters can be mixed, so let's filter by both provider and merchant name:

```bash
curl 'https://api.btcmap.org/v4/places/search/?tag_name=payment:coinos&tag_value=yes&name=lounge'
```

```json
[
  {
    "id": 19104,
    "lat": 49.281207,
    "lon": -123.0154316,
    "icon": "smoking_rooms",
    "name": "Bula Lounge",
    "address": "4027 Hastings Street",
    "created_at": "2024-04-29T20:50:59.787Z",
    "updated_at": "2025-09-18T05:36:32.377Z",
    "verified_at": "2025-02-05T00:00:00Z",
    "osm_id": "node:8818808941",
    "phone": "+1-604-340-4944",
    "website": "https://bulalounge.com/",
    "email": "info@bulalounge.ca"
  }
]
```

##### Search Places by Name

You need to provide at least 3 letters.

```bash
curl 'https://api.btcmap.org/v4/places/search/?name=thai'
```

```json
[
  {
    "id": 21555,
    "lat": 16.6429003,
    "lon": 103.9031675,
    "icon": "restaurant",
    "name": "ก๋วยเตี๋ยวยกล้อ Thai Noodle",
    "address": "46240",
    "created_at": "2024-11-08T04:32:56.063Z",
    "updated_at": "2025-09-18T05:36:34.793Z",
    "verified_at": "2024-10-31T00:00:00Z",
    "osm_id": "node:12322867077",
    "phone": "+66 643200065"
  }
]
```

##### Search Places by Area

Let's fetch all the places in Manchester, UK.

```bash
curl 'https://api.btcmap.org/v4/places/search/?lat=53.48&lon=-2.24&radius_km=20'
```

```json
[
  {
    "id": 16616,
    "lat": 53.4866355,
    "lon": -2.2416388,
    "icon": "lunch_dining",
    "name": "Hipster Burgers",
    "created_at": "2023-12-01T11:30:49.577Z",
    "updated_at": "2025-09-18T05:36:34.497Z",
    "verified_at": "2025-07-18T00:00:00Z",
    "osm_id": "node:5628820443",
    "facebook": "https://www.facebook.com/billy.hipster",
    "instagram": "https://www.instagram.com/hipsterburgersmcr"
  }
]
```

### Fetch Place

```
curl https://api.btcmap.org/v4/places/{id}
```

Retrieves a specific place by its ID. It supports both BTC Map numerical IDs and OSM IDs (`element_type:id`).

#### Path Parameters

| Parameter | Type | Example | Default | Description |
|-----------|------|---------|---------|-------------|
| `id` | String | `5` or `node:28` | - | **Required**. |
| `fields` | String | `id,name,icon` | `id` | A comma-separated list of requested fields. See [Field Selection](#field-selection) for a full list of available fields. |

#### Examples

##### Get Place Contact Details

```
curl 'https://api.btcmap.org/v4/places/5005?fields=id,name,phone,website'
```

```json
{
  "id": 5005,
  "name": "Casanova",
  "phone": "+41 562100084",
  "website": "https://www.casanovabaden.ch"
}
```

### Fetch Place History

```bash
curl https://api.btcmap.org/v4/places/{id}/history
```

Returns a newest-first merged history of events for a single place, in the same
union format as [`/v4/areas/{id}/activity`](activity.md#get-area-activity-history).
It supports both BTC Map numerical IDs and OSM IDs (`element_type:id`). Items
have `type` set to `osm` (human-readable OSM tag/visibility/move edit history,
with `summary` and `changes` following the same rules as the area endpoint),
`comment` (public comment with `comment_id`, `comment`, `anonymous`, and
optional author `user_id`), or `boost` (paid boost with `duration_days`). All
events share `place_id`, optional `place_name`, and `date`. Pending-payment and
deleted comments are omitted, as are OSM versions without a meaningful tag,
visibility, or coordinate change. `user_id` on `osm` events is the BTC Map user
linked to the edit's OSM account and is omitted when no BTC Map account is
linked.

This endpoint is **public** — no authentication header is required.

#### Path Parameters

| Parameter | Type | Example | Default | Description |
|-----------|------|---------|---------|-------------|
| `id` | String | `5` or `node:28` | - | **Required**. BTC Map numerical ID or OSM ID (`element_type:id`). |

#### Query Parameters

| Parameter | Type | Example | Default | Description |
|-----------|------|---------|---------|-------------|
| `days` | Integer | `7` | `30` | Lookback window in days. Must be `1 <= days <= 3650`. |
| `limit` | Integer | `50` | `100` | Maximum merged events to return. Must be `>= 1`; values above `1000` are clamped to `1000`. |

#### Examples

##### Get History for a Place

```bash
curl 'https://api.btcmap.org/v4/places/5005/history?days=7'
```

```json
[
  {
    "type": "osm",
    "place_id": 5005,
    "place_name": "Casanova",
    "osm_type": "node",
    "osm_id": 123456789,
    "version": 3,
    "changeset_id": 987654,
    "user_id": 42,
    "osm_user_id": 12345,
    "osm_user_name": "alice",
    "osm_url": "https://www.openstreetmap.org/node/123456789",
    "summary": "alice changed website from https://old.example to https://new.example for Casanova",
    "changes": [
      {
        "type": "tag_changed",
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
    "place_id": 5005,
    "place_name": "Casanova",
    "comment_id": 1044,
    "comment": "Great coffee",
    "anonymous": false,
    "user_id": 42,
    "date": "2026-04-19T09:30:00Z"
  },
  {
    "type": "boost",
    "place_id": 5005,
    "place_name": "Casanova",
    "duration_days": 30,
    "date": "2026-04-18T08:00:00Z"
  }
]
```

#### Error Cases

| HTTP status | `code` | Condition |
|-------------|--------|-----------|
| 400 | `invalid_input` | `days` outside `[1, 3650]` or `limit < 1`. |
| 400 | `invalid_input` | Place ID is longer than 128 characters. |
| 404 | `not_found` | The place ID does not resolve to a place. |

### Fetch Place Comments

Retrieves comments for a specific place by its ID. It supports both BTC Map numerical IDs and OSM IDs (`element_type:id`).

```
curl https://api.btcmap.org/v4/places/{id}/comments
```

#### Examples

##### Get Comments for a Local Bar

```bash
curl GET https://api.btcmap.org/v4/places/22923/comments
```

```json
[
  {
    "id": 1044,
    "text": "Best burgers in Phuket! Paid in sats",
    "anonymous": true,
    "created_at": "2025-01-06T15:14:03.8Z"
  },
  {
    "id": 1084,
    "text": "Visited and paid in sats",
    "anonymous": false,
    "user_id": 42,
    "created_at": "2025-01-12T11:03:50.83Z"
  },
  {
    "id": 1184,
    "text": "They have a nice neon Bitcoin sign",
    "anonymous": true,
    "created_at": "2025-02-21T05:07:06.379Z"
  }
]
```

### Fetch Place Issues

Retrieves issues for a specific place by its ID. It supports both BTC Map numerical IDs and OSM IDs (`element_type:id`). Active issues are returned by default; deleted issues are omitted unless `include_deleted=true` is passed.

```bash
curl https://api.btcmap.org/v4/places/{id}/issues
```

#### Path Parameters

| Parameter | Type | Example | Default | Description |
|-----------|------|---------|---------|-------------|
| `id` | String | `5` or `node:28` | - | **Required**. BTC Map numerical ID or OSM ID (`element_type:id`). |

#### Query Parameters

| Parameter | Type | Example | Default | Description |
|-----------|------|---------|---------|-------------|
| `include_deleted` | Boolean | `true` | `false` | Whether to include soft-deleted issues. |

#### Examples

##### Get Issues for a Place

```bash
curl 'https://api.btcmap.org/v4/places/5005/issues'
```

```json
[
  {
    "id": 123,
    "place_id": 5005,
    "code": "outdated",
    "severity": 3,
    "created_at": "2024-01-15T10:30:00Z",
    "updated_at": "2024-01-15T10:30:00Z"
  }
]
```

#### Error Cases

| HTTP status | `code` | Condition |
|-------------|--------|-----------|
| 404 | `not_found` | The place ID does not resolve to a place. |

### Fetch Place OpenGraph Image

Renders a 600×315 JPEG OpenGraph image centred on the place. It supports both BTC Map numerical IDs and OSM IDs (`element_type:id`).

```bash
curl https://api.btcmap.org/v4/places/{id}/og -o card.jpg
```

#### Examples

##### Get an OpenGraph Image for a Place

```bash
curl https://api.btcmap.org/v4/places/22923/og -o card.jpg
```

Images are cached, so repeated requests are cheap and keep returning the same image. Maps are rendered from [OpenFreeMap](https://openfreemap.org) vector tiles.

### Fetch Place Areas

Retrieves Areas for a specific place by its ID. It supports both BTC Map numerical IDs and OSM IDs (`element_type:id`).

```
curl https://api.btcmap.org/v4/places/{id}/areas
```

#### Path Parameters

| Parameter | Type | Example | Default | Description |
|-----------|------|---------|---------|-------------|
| `id` | String | `5` or `node:28` | - | **Required**. |
| `type` | String | `community` or `country` | All | Use either `country` or `community`. Absence of parameter will return all areas of all types. |

#### Examples

##### Get Community Areas for a Place ID 120

```bash
curl GET https://api.btcmap.org/v4/places/120/areas?type=community
```

```json
[
  {
  "id": 120,
  "alias": "bitcoin-manchester",
  "tags":
  {
    "type": "community",
    "name": "Bitcoin Manchester",
    "icon:square": "https://static.btcmap.org/images/areas/120.png",
    "continent": "europe",
    "contact:twitter": "https://twitter.com/bitcoin_mcr",
    "contact:email": "hello@bitcoinmanchester.org.uk",
    "contact:telegram": "https://t.me/bitcoinmcr",
    "contact:meetup": "https://www.meetup.com/bitcoin-manchester/",
    "verified:date": "2026-01-06",
    "population": 2812568,
    "population:date": "2021-01-01",
    "url_alias": "bitcoin-manchester",
    "area_km2": 1644.48,
    "contact:nostr": "npub1w2d0xngltuu86yn0jfak23sty9xwnu6kwudswpdrhtxydwnhjslq60jesu",
    "contact:website": "http://www.bitcoinmanchester.org.uk/"
  },
  "created_at": "2023-01-10T13:35:53Z",
  "updated_at": "2026-02-10T12:25:23.64Z"
  }
]
```

### Get Saved Places

Returns the authenticated user's saved places.

```bash
curl https://api.btcmap.org/v4/places/saved
```

**Requires authentication.** See [Users API](users.md) for details.

#### Examples

```json
[
  {
    "id": 4829,
    "lat": 53.2689435,
    "lon": 9.8538715,
    "name": "Der Schafstall"
  }
]
```

### Set Saved Places

Replaces the authenticated user's saved places list.

```bash
curl -X PUT https://api.btcmap.org/v4/places/saved \
  -H "Authorization: Bearer {token}" \
  -d '[123, 456, 789]'
```

**Requires authentication.** See [Users API](users.md) for details.

#### Request Body

| Type | Example | Description |
|------|---------|-------------|
| Array of Numbers | `[123, 456]` | Array of place IDs to save. |

#### Response

Returns the updated list of saved place IDs.

```json
[123, 456, 789]
```

### Add Saved Place

Adds a single place to the authenticated user's saved places.

```bash
curl -X POST https://api.btcmap.org/v4/places/saved \
  -H "Authorization: Bearer {token}" \
  -d 123
```

**Requires authentication.** See [Users API](users.md) for details.

#### Request Body

| Type | Example | Description |
|------|---------|-------------|
| Number | `123` | Place ID to add. |

#### Response

Returns the updated list of saved place IDs. If the place is already saved, the list is unchanged.

```json
[123, 456, 789]
```

### Delete Saved Place

Removes a single place from the authenticated user's saved places.

```bash
curl -X DELETE https://api.btcmap.org/v4/places/saved/123
```

**Requires authentication.** See [Users API](users.md) for details.

#### Path Parameters

| Parameter | Type | Example | Description |
|-----------|------|---------|-------------|
| `id` | Number | `123` | **Required**. Place ID to remove. |

#### Response

Returns the updated list of saved place IDs.

```json
[456, 789]
```
