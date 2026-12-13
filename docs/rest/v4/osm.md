# OSM Sync

The API maintains a standalone mirror of Bitcoin-related OpenStreetMap
elements, fed by the official planet replication feeds. This endpoint exposes
the mirror's sync tip so other systems can monitor its health.

## Get Sync Tip

```
GET /v4/osm/sync-tip
```

Returns the current replication position and when it was last advanced.

### Response

```json
{
  "feed": "minute",
  "sequence": 7413021,
  "state_time": "2026-12-13T06:43:58Z",
  "updated_at": "2026-12-13T06:44:00.123Z"
}
```

| Field        | Type   | Description                                                        |
|--------------|--------|--------------------------------------------------------------------|
| `feed`       | string | Feed that produced the tip: `minute`, `hour` or `day`.             |
| `sequence`   | number | Sequence number of the last applied replication file.              |
| `state_time` | string | Upstream timestamp of the last applied file (RFC 3339).            |
| `updated_at` | string | When the tip was last written locally (RFC 3339).                  |

Returns `404` with the standard error body while the mirror has not applied
any replication file yet.

### Monitoring

`updated_at` is the primary health signal: the ingester writes it every time
it advances, so a value that keeps falling behind the current time indicates
the mirror is stalled. `state_time` shows how far the mirrored data is from
the upstream planet feed, and `feed` tells you which tier is currently active
(`minute` normally, `hour` while catching up over the last week, `day` during
a full bootstrap).

```bash
curl https://api.btcmap.org/v4/osm/sync-tip
```

See [OSM replication](../../osm-replication.md) for how the tiering and catch-up
work.
