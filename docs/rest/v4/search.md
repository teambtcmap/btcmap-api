# Search

```
curl 'https://api.btcmap.org/v4/search/?q=prague'
```

Searches areas, places and events in one call. Places match against **every OSM tag
value**, so a query for a city name finds the places whose address is in that city, and
localized `name:*` tags are searched for free. Areas match on their name and URL alias.
Events match on their name only.

Every whitespace-separated word must match, though different words may match different tags:
`q=prague cafe` finds a place with `addr:city=Prague` and `cuisine=cafe`.

## Parameters

| Parameter     | Type   | Default | Description                                                             |
|---------------|--------|---------|-------------------------------------------------------------------------|
| `q`           | String | -       | **Required.** At least 3 characters. At most 8 words are considered.     |
| `lat`         | Number | -       | Optional. Breaks relevance ties by proximity. Must be paired with `lon`. |
| `lon`         | Number | -       | Optional. Must be paired with `lat`.                                     |
| `limit`       | Number | `20`    | Capped at 100.                                                           |
| `offset`      | Number | `0`     | Capped at 10000.                                                         |
| `type_filter` | String | -       | `area`, `place` or `event`. Omit to search all three.              |

## Ordering

Results are ranked by an exact name match, then a name prefix match, then a name substring
match, then a match on any other tag. At equal rank, areas precede places, then events, and —
when `lat` and `lon` are supplied — nearer places and events precede farther ones.

Supplying `lat` and `lon` matters more than it looks. A query like `prague` matches many
places that no place is actually *named*, so they all share the lowest rank. Without a
location to break the tie, the `limit` selects among them by name length.

Events are filtered the same way [`GET /v4/events`](events.md) filters them: soft-deleted
events are excluded, and only events that are upcoming or have no start date are returned.

## Examples

### Find a city and the places in it

```bash
curl 'https://api.btcmap.org/v4/search/?q=prague&lat=50.08&lon=14.43&limit=2'
```

```json
{
  "results": [
    {
      "type": "area",
      "id": 123,
      "name": "Prague",
      "alias": "prague",
      "bbox": [14.22, 49.94, 14.71, 50.18],
      "icon": "https://static.btcmap.org/images/areas/123.svg"
    },
    {
      "type": "place",
      "id": 28779,
      "name": "Bitcoin Coffee",
      "lat": 50.0810,
      "lon": 14.4270,
      "icon": "local_cafe",
      "address": "5 Wenceslas Square Prague 110 00",
      "created_at": "2025-09-17T08:22:03.855Z",
      "updated_at": "2025-09-18T13:12:31.723Z",
      "verified_at": "2025-09-18T00:00:00Z",
      "osm_id": "node:13149030952"
    }
  ],
  "total_count": 512,
  "has_more": true,
  "query": "prague",
  "pagination": { "offset": 0, "limit": 2, "total": 512 }
}
```

### Restrict to places

```bash
curl 'https://api.btcmap.org/v4/search/?q=prague&type_filter=place'
```

## Result types

Every result carries a `type` discriminator.

`type: "area"` — `id`, `name`, `alias` (omitted when unset), `bbox` as
`[west, south, east, north]` (omitted when the area has no bounding box of its own), and
`icon` (the `icon:square` tag, omitted when the area has no icon).

`type: "place"` — the same object returned by [`/v4/places/search`](places.md#search): `id`,
`lat`, `lon`, `icon`, `name`, plus the optional `address`, `opening_hours`, `comments`,
`verified_at`, `osm_id`, `phone`, `website`, `localized_name` and friends.

`type: "event"` — the same object returned by [`/v4/events`](events.md#get-list): `id`,
`lat`, `lon`, `name`, `website`, `event_type` (the event's free-form category,
renamed from `type` because search already uses `type` as its result-kind
discriminator), `status`, optional `submitted_by` object (`{ id, name }`),
`starts_at` and optional `ends_at`. Search only surfaces `live` events, so
`pending` and `rejected` submissions never appear in results.

## Notes

Matching is a case-insensitive substring test over ASCII. Diacritics are not folded, so
`q=cafe` does not match `Café`.

Because every tag value is searchable, a query for a value that most places carry — `q=yes`
matches every `payment:*=yes` tag — returns a very large `total_count`. Use `limit` and
`offset`.
