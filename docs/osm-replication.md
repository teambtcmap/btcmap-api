# OSM Replication Sync

The API maintains a standalone mirror of the OpenStreetMap elements that are
relevant to BTC Map. It is fed directly by the official OSM replication diffs
(`planet.openstreetmap.org/replication`) and runs as a background task inside
the API server.

This document describes the data model, the feed tiering, the ingestion
pipeline, and the operational details.

## Scope

An element is in scope when:

- `currency:XBT` is `yes`, or
- `payment:bitcoin` is `yes` or `only`.

`payment:bitcoin` is the legacy tag; `currency:XBT` is the current one. Both
are kept so that historical merchants are not lost during the transition.
`no` and any other value are out of scope.

## Data model

The mirror uses five `osm_*` tables in `main.db`. They are self-contained: no
other table is required to rebuild or export them.

| Table | Role |
|---|---|
| `osm_element` | Current-state projection: the latest version of every element ever in scope, plus removal state. Mutable. |
| `osm_element_history` | Immutable, append-only log of every version of every element ever in scope. The source of truth. |
| `osm_sync_tip` | One row. The coherent sync cursor shared by all feeds. |
| `osm_diff_run` | Audit log of diffs that stored changes or failed. |
| `osm_changeset` | Changeset metadata, such as comments. |

### `osm_element`

One row per `(type, osm_id)`. Fields:

- `type`, `osm_id` — stable OSM identity.
- `version`, `visible`, `tags`, `lat`, `lon`, `members`, `changeset_id`, `uid`,
  `user`, `edited_at` — copied from the latest version. Node `lat`/`lon` come
  from the replication diff. Ways and relations get a bbox center from the OSM
  Editing API (`/api/0.6/{type}/{id}/full.json`) in a rate-limited background
  pass; existing rows are backfilled from the legacy `element` table on
  startup, and unresolved rows keep `lat = lon = 0`.
- `in_scope` — whether the latest version matches the scope predicate.
- `removed_at`, `removal_reason` — when/why it stopped being in scope
  (`untagged` or `deleted`). Cleared when it comes back.
- `first_seen_at`, `last_seen_at` — first/last time the mirror saw it.
- `last_sequence` — replication sequence that introduced the latest version.

`in_scope` is a materialized predicate. It is what makes the current state
cheap to query:

```sql
SELECT * FROM osm_element WHERE in_scope = 1 AND visible = 1;
```

and it is what lets the ingester distinguish an element that never had a
Bitcoin tag from one that just lost it. If the scope predicate changes,
`in_scope` must be recomputed on existing rows.

### `osm_element_history`

One row per `(osm_type, osm_id, version)`, unique. Fields: `osm_type`, `osm_id`,
`version`, `sequence`, `visible`, `tags`, `lat`, `lon`, `members`,
`changeset_id`, `uid`, `user`, `edited_at`, `recorded_at`.

History is append-only. Inserts use
`ON CONFLICT(osm_type, osm_id, version) DO NOTHING`, so replaying overlapping
diffs never duplicates rows.

The per-feed `sequence` is stored for audit only. It is period-dependent and
must not be compared across feeds; use `edited_at` for temporal queries.

### `osm_sync_tip`

A single row (`CHECK (id = 1)`):

| Field | Purpose |
|---|---|
| `feed` | Feed of the last applied file (`day`, `hour`, `minute`). |
| `sequence` | File number within that feed. |
| `state_time` | Logical cursor: max element timestamp of the last applied file (or the previous value for empty/404 files). |
| `updated_at` | Wall-clock time of the last cursor write; observability only. |

`state_time` is the coherent, feed-independent cursor. `feed` and `sequence`
are the exact physical resume point; they can be re-derived from `state_time`
via the handoff resolver, but keeping them makes restarts trivial.

## Feed tiering

The ingester follows a single cursor and chooses the coarsest feed that is
appropriate for the cursor's age:

| Cursor age | Feed |
|---|---|
| older than 7 days | `day` |
| 24 hours – 7 days | `hour` |
| newer than 24 hours | `minute` |

On a fresh database the cursor is initialized to `(day, 0, UNIX_EPOCH)`, so the
replay starts at day sequence 1 (2012-09-13).

### Switching feeds

Two events trigger a switch:

1. At the start of a tick, the desired feed is computed from
   `(state_time, now)`. If it differs from `tip.feed`, a handoff runs.
2. After each applied file, the current feed's cutoff is checked
   (`now - 7d` for day, `now - 24h` for hour). If the cursor has crossed it, the
   batch stops and the next tick performs the handoff.

The switch happens at a file boundary, never mid-file, so it can overshoot the
cutoff by one file's granularity.

### Handoff

Sequences are per-feed, so the new feed is resolved by **timestamp**:

1. Fetch the target feed's root `state.txt` (its current tip).
2. Binary-search the target feed's per-sequence `.state.txt` files for the
   first sequence whose state timestamp is `>= tip.state_time`. Missing
   sequences are probed forward a few steps.
3. Start two files early to guarantee overlap. Replaying is safe because
   `(osm_type, osm_id, version)` is unique and the element upsert is
   version-guarded.

Because the tier is re-evaluated continuously, the sync self-heals after
downtime: a cursor older than 24 hours switches back to hourly, and one older
than a week switches back to daily, before returning to minutely.

## Ingestion pipeline

### Startup

1. Run DB migrations.
2. If `osm_element` is empty while `osm_element_history` is not, rebuild the
   projection from history (`rebuild_if_empty`). This is the history-seed path.
3. Load the in-memory known set from `(type, osm_id, in_scope)` in
   `osm_element`.

### Per tick

1. Load `osm_sync_tip`; compute the desired feed and hand off if necessary.
2. Fetch the selected feed's `state.txt` and compare its sequence to the tip.
3. For each missing sequence:
   - download `AAA/BBB/CCC.osc.gz` (404 means no changes; advance the tip),
   - stream the gzip/XML on a blocking thread,
   - emit elements in batches of 10,000 through a bounded channel,
   - apply each batch, yielding every 1,000 elements,
   - write history, audit row, and the sync tip.

### Apply rules

| Diff contains | Element known? | Action |
|---|---|---|
| in scope | no | insert element + history |
| in scope | yes | update element + history |
| out of scope | yes and currently in scope | mark removed (`untagged` or `deleted`) + history |
| out of scope | yes but already out of scope | ignore |
| out of scope | no | discard |
| delete | yes and currently in scope | `visible=0`, `in_scope=0`, `removal_reason='deleted'` + history |

The known set is what makes removals and deletes detectable without storing
all of OSM. Deletes carry no tags in OsmChange, so the only way to know whether
a deleted object was a Bitcoin place is to remember that it was.

### Memory and resilience

- Decompression and XML parsing run on a blocking thread; the async side only
  applies batches.
- Memory is bounded by the compressed file plus one or two 10k-element
  batches, rather than the whole decompressed file.
- One sequential HTTP connection is used, with a descriptive `User-Agent`.
- Downloads have a 300 s timeout; failures retry with exponential backoff
  (5 s → 300 s).
- A tick applies at most 500 files before yielding to the loop.

## Seeding a new instance

The minimal seed is:

- `osm_element_history` (immutable, append-only),
- `osm_sync_tip` (one row: feed, sequence, state_time).

`osm_element` is deliberately not bundled: it is a mutable projection and can
be rebuilt from history. On startup, `rebuild_if_empty` reconstructs it from
the latest version per `(osm_type, osm_id)`.

Set `OSM_SNAPSHOT_PATH` to a `.sql` or `.sql.gz` dump of those two tables. On
startup, if `osm_element_history`, `osm_sync_tip`, and `osm_element` are empty,
or if the import is only partially complete (for example, history without a
sync tip), the three OSM tables are reset and the snapshot is applied before
the ingester starts. If history and the sync tip are complete but
`osm_element` is empty, the projection is rebuilt without re-importing. If the
tables are fully populated, the snapshot is ignored.

If the file is unreadable, the dump is corrupt, or the schema does not match,
startup is aborted with an error. The ingester never starts from scratch while
`OSM_SNAPSHOT_PATH` is set; an interrupted import is retried on the next start.

Pending migrations run before seeding, so an older database is upgraded to the
current schema first; the dump then fills the freshly created `osm_*` tables.
After seeding, the ingester resumes from the tip and catches up through the
tiered feeds. Because history is immutable, the seed never "expires"; a newer
seed only reduces catch-up time.

## Operations

### Monitoring

```sql
-- progress
SELECT feed, sequence, state_time, updated_at FROM osm_sync_tip;

-- recent applied diffs (only those that stored changes or failed)
SELECT feed, sequence, versions, state_time, duration_ms, applied_at, error
FROM osm_diff_run ORDER BY applied_at DESC LIMIT 5;

-- current mirror size
SELECT COUNT(*) AS elements,
       SUM(in_scope) AS in_scope,
       SUM(CASE WHEN in_scope = 0 THEN 1 ELSE 0 END) AS removed
FROM osm_element;

SELECT COUNT(*) AS history_versions FROM osm_element_history;
```

The per-diff log line is the main progress signal. It shows the feed,
sequence, state time, byte size, version counts, how many were stored
(`applied`), and how many were skipped/stale.

### Rewinding

Move the cursor backward only within the same feed, and keep
`(feed, sequence, state_time)` consistent. Backward replays are safe: the
version guard prevents the projection from going backward, history inserts are
idempotent, and audit rows are upserted.

Moving the sequence **forward** skips diffs permanently and is not safe.

### Changing the scope predicate

Adding or removing a scope tag is not just a replay:

1. Update `SCOPE_KEYS` and the predicate in `rebuild_from_history`.
2. Recompute `in_scope` on existing `osm_element` rows (and clear or set
   `removed_at`/`removal_reason`).
3. Restart so the in-memory known set is reloaded.
4. Rewind only if you need to discover elements that were never stored. Note
   that history for already-known elements is not backfilled for versions older
   than their current version, because stale upserts skip the history insert.
   A full reset/replay or a dedicated backfill mode is required for complete
   history.

## Usage policy

The ingester uses the OSM planet bulk-data service, not the editing API:

- one sequential connection,
- a descriptive `User-Agent`
  (`btcmap-osm-replication/0.1 (https://btcmap.org)`),
- exponential backoff on errors,
- no requests beyond the published `state.txt` tip.

OSM data is ODbL-licensed; attribution is required wherever the data is
exposed.

## Limitations

- Ways and relations resolve `lat`/`lon` lazily through the OSM Editing API;
  unresolved rows keep `lat`/`lon = 0`, and `members` is still retained. Node
  geometry is complete.
- Historical geometry for ways/relations is not reconstructible from this
  mirror alone; only the current projection is resolved.
- The feed starts on 2012-09-13 (daily). Tags that predate that and were never
  edited afterwards are not discoverable.
- Changeset metadata is not ingested yet; versions carry `changeset_id` for a
  future join.
- `in_scope` is a materialized predicate, so changing scope requires a
  recompute.
