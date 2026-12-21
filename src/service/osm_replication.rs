use crate::db::main::osm_diff_run;
use crate::db::main::osm_diff_run::schema::OsmDiffRunInput;
use crate::db::main::osm_element;
use crate::db::main::osm_element::schema::OsmElementInput;
use crate::db::main::osm_element_history;
use crate::db::main::osm_element_history::schema::OsmElementHistoryInput;
use crate::db::main::osm_sync_tip;
use crate::db::main::osm_sync_tip::schema::OsmSyncTip;
use crate::db::main::MainPool;
use crate::service::http;
use crate::Result;
use deadpool_sqlite::Pool;
use flate2::read::GzDecoder;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use reqwest::Client;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use time::format_description::well_known::Rfc3339;
use time::Duration as TimeDuration;
use time::OffsetDateTime;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info};

/// How many diff files one `tick` may apply before yielding back to the loop.
const MAX_FILES_PER_TICK: usize = 500;
/// Elements are parsed and applied in batches so a multi-million-version daily
/// file never has to be materialised in memory as a whole.
const APPLY_BATCH_SIZE: usize = 10_000;

const BASE_URL: &str = "https://planet.openstreetmap.org/replication";
const POLL_INTERVAL: Duration = Duration::from_secs(30);
// Daily diffs can be hundreds of MB compressed.
const HTTP_TIMEOUT: Duration = Duration::from_secs(300);
const INITIAL_BACKOFF: Duration = Duration::from_secs(5);
const MAX_BACKOFF: Duration = Duration::from_secs(300);

/// Ways and relations get their coordinates from the OSM Editing API in small,
/// rate-limited batches. The volume is a few elements per day in steady state.
const COORD_BATCH_SIZE: usize = 25;
const COORD_REQUEST_INTERVAL: Duration = Duration::from_millis(500);
const COORD_IDLE_INTERVAL: Duration = Duration::from_secs(60);

/// Hardcoded tiering relative to the current wall clock:
/// - data older than 7 days is replayed from the daily feed
/// - data older than 24 hours is replayed from the hourly feed
/// - everything newer is replayed from the minutely feed
const DAY_CUTOFF_AGE: TimeDuration = TimeDuration::seconds(7 * 24 * 60 * 60);
const HOUR_CUTOFF_AGE: TimeDuration = TimeDuration::seconds(24 * 60 * 60);

/// Identifies this client to the OSMF planet service.
const USER_AGENT: &str = "btcmap-osm-replication/0.1 (https://btcmap.org)";

/// Tag keys that make an element part of the Bitcoin mirror.
/// `currency:XBT` accepts only `yes`; the legacy `payment:bitcoin` accepts
/// `yes` or `only` (a documented `payment:*` value).
const SCOPE_KEYS: &[&str] = &["currency:XBT", "payment:bitcoin"];

#[derive(Clone, Copy, Debug)]
struct FeedState {
    sequence: i64,
    timestamp: OffsetDateTime,
}

pub fn init(pool: &MainPool, shutdown: CancellationToken) {
    let pool = pool.clone();
    tokio::spawn(async move {
        info!(
            base_url = BASE_URL,
            poll_interval_secs = POLL_INTERVAL.as_secs(),
            http_timeout_secs = HTTP_TIMEOUT.as_secs(),
            day_cutoff_days = DAY_CUTOFF_AGE.whole_days(),
            hour_cutoff_hours = HOUR_CUTOFF_AGE.whole_hours(),
            user_agent = USER_AGENT,
            scope_keys = ?SCOPE_KEYS,
            "osm replication: ingester starting"
        );
        run(pool, shutdown).await;
        info!("osm replication: ingester stopped");
    });
}

/// Applies an OSM mirror snapshot on startup when `OSM_SNAPSHOT_PATH` is set
/// and the OSM tables are empty. A missing/corrupt snapshot aborts startup.
pub async fn seed_if_configured(pool: &MainPool) -> Result<()> {
    let Some(path) = std::env::var_os("OSM_SNAPSHOT_PATH").map(PathBuf::from) else {
        return Ok(());
    };
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    let path_display = path.display().to_string();
    info!(
        path = path_display.as_str(),
        "osm replication: checking snapshot seed"
    );

    let outcome = pool
        .get()
        .await?
        .interact(move |conn| seed_blocking(&path, conn))
        .await?;

    match outcome {
        Ok(SeedOutcome::Seeded { history, elements }) => {
            info!(
                path = path_display.as_str(),
                history, elements, "osm replication: seeded OSM mirror from snapshot"
            );
            Ok(())
        }
        Ok(SeedOutcome::Rebuilt { elements }) => {
            info!(
                path = path_display.as_str(),
                elements, "osm replication: rebuilt projection from existing snapshot history"
            );
            Ok(())
        }
        Ok(SeedOutcome::AlreadyPopulated) => {
            info!(
                path = path_display.as_str(),
                "osm replication: OSM tables already populated; snapshot ignored"
            );
            Ok(())
        }
        Err(err) => {
            error!(
                path = path_display.as_str(),
                %err,
                "osm replication: snapshot seed failed; aborting startup"
            );
            Err(err)
        }
    }
}

enum SeedOutcome {
    Seeded { history: i64, elements: usize },
    Rebuilt { elements: usize },
    AlreadyPopulated,
}

fn seed_blocking(path: &Path, conn: &mut Connection) -> Result<SeedOutcome> {
    let history: i64 = conn.query_row("SELECT COUNT(*) FROM osm_element_history", [], |row| {
        row.get(0)
    })?;
    let tips: i64 = conn.query_row("SELECT COUNT(*) FROM osm_sync_tip", [], |row| row.get(0))?;
    let elements: i64 = conn.query_row("SELECT COUNT(*) FROM osm_element", [], |row| row.get(0))?;

    // A completed import (history plus exactly one tip) may still need its
    // projection; this happens if the previous process stopped mid-rebuild.
    if history > 0 && tips == 1 {
        if elements > 0 {
            return Ok(SeedOutcome::AlreadyPopulated);
        }
        info!("osm replication: rebuilding projection from existing snapshot history");
        let elements = crate::db::main::osm_element::blocking_queries::rebuild_from_history(conn)?;
        info!(elements, "osm replication: projection rebuilt");
        return Ok(SeedOutcome::Rebuilt { elements });
    }

    // Empty or partially imported. Read the snapshot first so an unreadable
    // path does not wipe the partial data, then reset and import atomically
    // from the mirror's point of view.
    info!("osm replication: reading snapshot");
    let sql = read_snapshot_sql(path)?;
    info!(bytes = sql.len(), "osm replication: snapshot loaded");
    conn.execute_batch(
        "DELETE FROM osm_element;
         DELETE FROM osm_element_history;
         DELETE FROM osm_sync_tip;",
    )?;
    info!("osm replication: applying snapshot");
    let applied = conn.execute_batch(&sql);
    if applied.is_err() {
        let _ = conn.execute_batch("ROLLBACK;");
    }
    let _ = conn.pragma_update(None, "foreign_keys", "ON");
    applied.map_err(|err| format!("failed to apply snapshot {}: {err}", path.display()))?;
    info!("osm replication: snapshot applied");

    let history: i64 = conn.query_row("SELECT COUNT(*) FROM osm_element_history", [], |row| {
        row.get(0)
    })?;
    let tips: i64 = conn.query_row("SELECT COUNT(*) FROM osm_sync_tip", [], |row| row.get(0))?;
    if history == 0 || tips != 1 {
        return Err(format!(
            "snapshot {} did not populate history and sync tip (history={history}, tips={tips})",
            path.display()
        )
        .into());
    }

    info!("osm replication: rebuilding projection");
    let elements = crate::db::main::osm_element::blocking_queries::rebuild_from_history(conn)?;
    info!(elements, "osm replication: projection rebuilt");
    Ok(SeedOutcome::Seeded { history, elements })
}

fn read_snapshot_sql(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path)
        .map_err(|err| format!("failed to read snapshot {}: {err}", path.display()))?;

    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut decoder = GzDecoder::new(bytes.as_slice());
        let mut sql = String::new();
        decoder
            .read_to_string(&mut sql)
            .map_err(|err| format!("failed to decompress snapshot {}: {err}", path.display()))?;
        Ok(sql)
    } else {
        Ok(String::from_utf8(bytes)
            .map_err(|err| format!("snapshot {} is not valid UTF-8: {err}", path.display()))?)
    }
}

async fn run(pool: MainPool, shutdown: CancellationToken) {
    match osm_element::queries::backfill_coordinates_from_element(&pool).await {
        Ok(0) => {}
        Ok(updated) => info!(
            updated,
            "osm replication: backfilled way/relation coordinates from element table"
        ),
        Err(err) => error!(
            %err,
            "osm replication: failed to backfill way/relation coordinates from element table"
        ),
    }

    let client = match http::client_with_timeout_and_user_agent(HTTP_TIMEOUT, USER_AGENT) {
        Ok(client) => client,
        Err(err) => {
            error!(%err, "osm replication: failed to build HTTP client; ingester disabled");
            return;
        }
    };
    match osm_element::queries::rebuild_if_empty(&pool).await {
        Ok(Some(elements)) => info!(
            elements,
            "osm replication: rebuilt current elements from history"
        ),
        Ok(None) => {}
        Err(err) => {
            error!(
                %err,
                "osm replication: failed to rebuild current elements from history; ingester disabled"
            );
            return;
        }
    }

    let mut known = match KnownElements::load(&pool).await {
        Ok(known) => known,
        Err(err) => {
            error!(%err, "osm replication: failed to load the known element set; ingester disabled");
            return;
        }
    };
    info!(
        known_elements = known.len(),
        "osm replication: loaded known element set"
    );

    let coordinate_pool = pool.clone();
    let coordinate_shutdown = shutdown.clone();
    let coordinate_task = tokio::spawn(async move {
        resolve_coordinates_loop(coordinate_pool, coordinate_shutdown).await;
    });

    let mut backoff = INITIAL_BACKOFF;
    let mut was_behind = false;

    loop {
        if shutdown.is_cancelled() {
            break;
        }
        match tick(&pool, &client, &shutdown, &mut known).await {
            Ok(Tick::CaughtUp { target }) => {
                backoff = INITIAL_BACKOFF;
                if was_behind {
                    info!(
                        target_sequence = target,
                        "osm replication: caught up with the feed tip"
                    );
                    was_behind = false;
                } else {
                    debug!(
                        target_sequence = target,
                        poll_interval_secs = POLL_INTERVAL.as_secs(),
                        "osm replication: caught up; waiting for the next poll"
                    );
                }
                if sleep_or_shutdown(POLL_INTERVAL, &shutdown).await {
                    break;
                }
            }
            Ok(Tick::Progress { target, applied }) => {
                backoff = INITIAL_BACKOFF;
                was_behind = true;
                info!(
                    target_sequence = target,
                    applied, "osm replication: continuing with the next batch"
                );
                tokio::task::yield_now().await;
            }
            Err(err) => {
                error!(
                    %err,
                    backoff_secs = backoff.as_secs(),
                    "osm replication: tick failed; retrying"
                );
                if sleep_or_shutdown(backoff, &shutdown).await {
                    break;
                }
                backoff = (backoff * 2).min(MAX_BACKOFF);
            }
        }
    }

    let _ = coordinate_task.await;
}

async fn resolve_coordinates_loop(pool: MainPool, shutdown: CancellationToken) {
    let client = match crate::service::osm::api_client() {
        Ok(client) => client,
        Err(err) => {
            error!(
                %err,
                "osm replication: failed to build OSM API client; coordinate resolver disabled"
            );
            return;
        }
    };
    let mut failed = HashSet::new();
    let mut backoff = INITIAL_BACKOFF;

    loop {
        if shutdown.is_cancelled() {
            break;
        }
        match resolve_pending_coordinates(
            &pool,
            &client,
            crate::service::osm::OSM_API_BASE_URL,
            &shutdown,
            &mut failed,
        )
        .await
        {
            Ok(0) => {
                backoff = INITIAL_BACKOFF;
                if sleep_or_shutdown(COORD_IDLE_INTERVAL, &shutdown).await {
                    break;
                }
            }
            Ok(resolved) => {
                backoff = INITIAL_BACKOFF;
                info!(
                    resolved,
                    "osm replication: resolved way/relation coordinates"
                );
            }
            Err(err) => {
                error!(
                    %err,
                    backoff_secs = backoff.as_secs(),
                    "osm replication: coordinate resolution failed; retrying"
                );
                if sleep_or_shutdown(backoff, &shutdown).await {
                    break;
                }
                backoff = (backoff * 2).min(MAX_BACKOFF);
            }
        }
    }
}

async fn resolve_pending_coordinates(
    pool: &Pool,
    client: &Client,
    base_url: &str,
    shutdown: &CancellationToken,
    failed: &mut HashSet<(String, i64, i64)>,
) -> Result<usize> {
    let pending = osm_element::queries::select_pending_coordinates(pool).await?;
    let mut resolved = 0usize;
    let mut attempted = 0usize;

    for (r#type, osm_id, version) in pending {
        if shutdown.is_cancelled() {
            break;
        }
        let key = (r#type.clone(), osm_id, version);
        if failed.contains(&key) {
            continue;
        }
        if attempted >= COORD_BATCH_SIZE {
            break;
        }
        if attempted > 0 && sleep_or_shutdown(COORD_REQUEST_INTERVAL, shutdown).await {
            break;
        }
        attempted += 1;

        match crate::service::osm::get_element_center_with_client(client, base_url, &r#type, osm_id)
            .await
        {
            Ok(Some(center)) => {
                if osm_element::queries::set_coordinates(
                    &r#type, osm_id, version, center.lat, center.lon, pool,
                )
                .await?
                {
                    resolved += 1;
                    info!(
                        osm_type = r#type.as_str(),
                        osm_id,
                        version,
                        lat = center.lat,
                        lon = center.lon,
                        "osm replication: resolved way/relation coordinates"
                    );
                }
            }
            Ok(None) => {
                info!(
                    osm_type = r#type.as_str(),
                    osm_id, version, "osm replication: way/relation geometry not found; skipping"
                );
                failed.insert(key);
            }
            Err(err) => {
                error!(
                    %err,
                    osm_type = r#type.as_str(),
                    osm_id,
                    version,
                    "osm replication: failed to fetch way/relation geometry"
                );
                return Err(err);
            }
        }
    }

    Ok(resolved)
}

enum Tick {
    CaughtUp { target: i64 },
    Progress { target: i64, applied: usize },
}

async fn tick(
    pool: &Pool,
    client: &Client,
    shutdown: &CancellationToken,
    known: &mut KnownElements,
) -> Result<Tick> {
    let now = OffsetDateTime::now_utc();
    let mut cursor = load_or_init_cursor(pool).await?;
    let desired = desired_feed(cursor.state_time, now);
    if desired != cursor.feed.as_str() {
        cursor = handoff(pool, client, &cursor, desired).await?;
    }

    let state = fetch_state(client, &cursor.feed).await?;
    debug!(
        feed = cursor.feed.as_str(),
        target_sequence = state.sequence,
        state_time = ?state.timestamp,
        "osm replication: polled feed state"
    );

    let next = cursor.sequence + 1;
    if next > state.sequence {
        return Ok(Tick::CaughtUp {
            target: state.sequence,
        });
    }

    info!(
        feed = cursor.feed.as_str(),
        last_sequence = cursor.sequence,
        target_sequence = state.sequence,
        pending = state.sequence - cursor.sequence,
        "osm replication: catching up"
    );

    let batch_started = Instant::now();
    let mut applied = 0usize;
    let mut sequence = next;
    while sequence <= state.sequence {
        if shutdown.is_cancelled() {
            info!(
                feed = cursor.feed.as_str(),
                sequence,
                target_sequence = state.sequence,
                "osm replication: shutdown requested; stopping mid-batch"
            );
            break;
        }

        let applied_state_time = apply_sequence(
            pool,
            client,
            &cursor.feed,
            sequence,
            cursor.state_time,
            known,
        )
        .await?;
        cursor.sequence = sequence;
        cursor.state_time = applied_state_time;
        applied += 1;

        if applied.is_multiple_of(100) {
            let elapsed = batch_started.elapsed().as_secs_f64().max(0.001);
            let rate = applied as f64 / elapsed;
            let remaining = state.sequence - sequence;
            let eta_secs = (remaining as f64 / rate) as u64;
            info!(
                feed = cursor.feed.as_str(),
                applied,
                last_sequence = sequence,
                target_sequence = state.sequence,
                remaining,
                rate_per_sec = rate,
                eta_secs,
                known_elements = known.len(),
                "osm replication: progress"
            );
        }

        sequence += 1;
        if applied >= MAX_FILES_PER_TICK {
            info!(
                feed = cursor.feed.as_str(),
                applied,
                last_sequence = sequence - 1,
                target_sequence = state.sequence,
                remaining = state.sequence - sequence + 1,
                "osm replication: batch limit reached; will continue on the next tick"
            );
            return Ok(Tick::Progress {
                target: state.sequence,
                applied,
            });
        }

        if let Some(cutoff) = cutoff_for(&cursor.feed, OffsetDateTime::now_utc()) {
            if cursor.state_time >= cutoff {
                info!(
                    feed = cursor.feed.as_str(),
                    state_time = ?cursor.state_time,
                    cutoff = ?cutoff,
                    "osm replication: reached the next tier; switching feed on the next tick"
                );
                break;
            }
        }
    }

    if sequence > state.sequence {
        Ok(Tick::CaughtUp {
            target: state.sequence,
        })
    } else {
        Ok(Tick::Progress {
            target: state.sequence,
            applied,
        })
    }
}

async fn load_or_init_cursor(pool: &Pool) -> Result<OsmSyncTip> {
    if let Some(cursor) = osm_sync_tip::queries::select(pool).await? {
        return Ok(cursor);
    }
    let cursor = osm_sync_tip::queries::upsert("day", 0, OffsetDateTime::UNIX_EPOCH, pool).await?;
    info!("osm replication: no sync tip; starting from the beginning with the daily feed");
    Ok(cursor)
}

fn desired_feed(state_time: OffsetDateTime, now: OffsetDateTime) -> &'static str {
    if state_time < now - DAY_CUTOFF_AGE {
        "day"
    } else if state_time < now - HOUR_CUTOFF_AGE {
        "hour"
    } else {
        "minute"
    }
}

fn cutoff_for(feed: &str, now: OffsetDateTime) -> Option<OffsetDateTime> {
    match feed {
        "day" => Some(now - DAY_CUTOFF_AGE),
        "hour" => Some(now - HOUR_CUTOFF_AGE),
        _ => None,
    }
}

async fn handoff(
    pool: &Pool,
    client: &Client,
    cursor: &OsmSyncTip,
    desired: &str,
) -> Result<OsmSyncTip> {
    info!(
        from_feed = cursor.feed.as_str(),
        to_feed = desired,
        state_time = ?cursor.state_time,
        "osm replication: switching feed"
    );

    let tip = fetch_state(client, desired).await?;
    let first_sequence =
        resolve_first_sequence_at_or_after(client, desired, cursor.state_time, &tip).await?;

    let new_cursor = if first_sequence > tip.sequence {
        osm_sync_tip::queries::upsert(desired, tip.sequence, tip.timestamp, pool).await?
    } else {
        // Start a couple of files early. Replaying is safe (version guards) and
        // guarantees that no change falls between the two feeds.
        osm_sync_tip::queries::upsert(
            desired,
            first_sequence.saturating_sub(2),
            cursor.state_time,
            pool,
        )
        .await?
    };

    info!(
        feed = new_cursor.feed.as_str(),
        sequence = new_cursor.sequence,
        state_time = ?new_cursor.state_time,
        "osm replication: handoff complete"
    );
    Ok(new_cursor)
}

async fn resolve_first_sequence_at_or_after(
    client: &Client,
    feed: &str,
    target: OffsetDateTime,
    tip: &FeedState,
) -> Result<i64> {
    if target > tip.timestamp {
        return Ok(tip.sequence + 1);
    }

    let mut low = 1i64;
    let mut high = tip.sequence;
    while low < high {
        let mid = low + (high - low) / 2;
        match find_state_at_or_after(client, feed, mid, tip.sequence).await? {
            Some((_, state)) if state.timestamp < target => low = mid + 1,
            _ => high = mid,
        }
    }

    let mut sequence = low;
    while sequence <= tip.sequence {
        match find_state_at_or_after(client, feed, sequence, tip.sequence).await? {
            Some((actual, state)) => {
                if state.timestamp >= target {
                    return Ok(actual);
                }
                sequence = actual + 1;
            }
            None => break,
        }
    }
    Ok(tip.sequence + 1)
}

async fn find_state_at_or_after(
    client: &Client,
    feed: &str,
    sequence: i64,
    tip: i64,
) -> Result<Option<(i64, FeedState)>> {
    let end = (sequence + 10).min(tip);
    for candidate in sequence..=end {
        if let Some(state) = fetch_sequence_state(client, feed, candidate).await? {
            return Ok(Some((candidate, state)));
        }
    }
    Ok(None)
}

async fn fetch_state(client: &Client, feed: &str) -> Result<FeedState> {
    let url = format!("{BASE_URL}/{feed}/state.txt");
    let res = client.get(&url).send().await?;
    let status = res.status();
    let body = res.text().await?;
    if !status.is_success() {
        return Err(format!("GET {url} returned {status}: {}", body.trim()).into());
    }
    parse_state(&body)
}

async fn fetch_sequence_state(
    client: &Client,
    feed: &str,
    sequence: i64,
) -> Result<Option<FeedState>> {
    let path = sequence_path(sequence);
    let url = format!("{BASE_URL}/{feed}/{path}.state.txt");
    match get_optional(client, &url).await? {
        Some(bytes) => {
            let body = String::from_utf8(bytes)
                .map_err(|err| format!("GET {url} returned non-UTF-8 body: {err}"))?;
            Ok(Some(parse_state(&body)?))
        }
        None => Ok(None),
    }
}

fn parse_state(body: &str) -> Result<FeedState> {
    let mut sequence = None;
    let mut timestamp = None;
    for line in body.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            "sequenceNumber" => {
                sequence =
                    Some(value.trim().parse::<i64>().map_err(|err| {
                        format!("invalid sequenceNumber {:?}: {err}", value.trim())
                    })?)
            }
            "timestamp" => {
                let value = value.trim().replace("\\:", ":");
                timestamp = Some(OffsetDateTime::parse(&value, &Rfc3339)?);
            }
            _ => {}
        }
    }
    Ok(FeedState {
        sequence: sequence.ok_or("state.txt is missing sequenceNumber")?,
        timestamp: timestamp.ok_or("state.txt is missing timestamp")?,
    })
}

async fn fetch_diff_bytes(client: &Client, feed: &str, sequence: i64) -> Result<Option<Vec<u8>>> {
    let path = sequence_path(sequence);
    let diff_url = format!("{BASE_URL}/{feed}/{path}.osc.gz");
    get_optional(client, &diff_url).await
}

async fn get_optional(client: &Client, url: &str) -> Result<Option<Vec<u8>>> {
    let res = client.get(url).send().await?;
    match res.status() {
        reqwest::StatusCode::NOT_FOUND => Ok(None),
        status if status.is_success() => Ok(Some(res.bytes().await?.to_vec())),
        status => {
            let body = res.text().await.unwrap_or_default();
            Err(format!("GET {url} returned {status}: {}", body.trim()).into())
        }
    }
}

fn sequence_path(sequence: i64) -> String {
    format!(
        "{:03}/{:03}/{:03}",
        sequence / 1_000_000,
        (sequence / 1_000) % 1_000,
        sequence % 1_000
    )
}

async fn apply_sequence(
    pool: &Pool,
    client: &Client,
    feed: &str,
    sequence: i64,
    fallback_state_time: OffsetDateTime,
    known: &mut KnownElements,
) -> Result<OffsetDateTime> {
    let fetched_at = OffsetDateTime::now_utc();
    let started = Instant::now();

    let Some(bytes) = fetch_diff_bytes(client, feed, sequence).await? else {
        info!(
            feed,
            sequence, "osm replication: no diff file for sequence; advancing the sync tip"
        );
        let tip = osm_sync_tip::queries::upsert(feed, sequence, fallback_state_time, pool).await?;
        return Ok(tip.state_time);
    };
    let bytes_len = bytes.len();

    let (tx, mut rx) = mpsc::channel::<Vec<DiffElement>>(2);
    let parser = tokio::task::spawn_blocking(move || {
        let decoder = GzDecoder::new(bytes.as_slice());
        let reader = BufReader::new(decoder);
        parse_diff_stream(reader, APPLY_BATCH_SIZE, |batch| {
            tx.blocking_send(batch)
                .map_err(|_| "apply side closed".into())
        })
        .map_err(|err| err.to_string())
    });

    let mut stats = DiffStats::default();
    let mut state_time = fallback_state_time;
    let mut apply_error = None;
    while let Some(batch) = rx.recv().await {
        if let Some(batch_time) = batch.iter().map(|it| it.timestamp).max() {
            state_time = state_time.max(batch_time);
        }
        if let Err(err) = apply_elements_into(pool, sequence, batch, known, &mut stats).await {
            apply_error = Some(err.to_string());
            break;
        }
    }

    // Unblock the parser if we stopped consuming because applying failed.
    drop(rx);
    let parse_error = match parser.await {
        Ok(Ok(())) => None,
        Ok(Err(err)) => Some(err),
        Err(err) => Some(format!("diff parser task failed: {err}")),
    };

    if let Some(err) = apply_error.or(parse_error) {
        let _ = osm_diff_run::queries::upsert(
            OsmDiffRunInput {
                feed: feed.to_string(),
                sequence,
                state_time: Some(state_time),
                fetched_at,
                applied_at: OffsetDateTime::now_utc(),
                bytes: Some(bytes_len as i64),
                versions: stats.total as i64,
                created: stats.created as i64,
                modified: stats.modified as i64,
                deleted: stats.deleted as i64,
                duration_ms: Some(started.elapsed().as_millis() as i64),
                error: Some(err.clone()),
            },
            pool,
        )
        .await;
        return Err(err.into());
    }

    // Empty files are the overwhelming majority during a full bootstrap; the
    // sync tip already proves they were processed, so only persist a run row
    // when the mirror actually changed.
    if stats.applied > 0 {
        osm_diff_run::queries::upsert(
            OsmDiffRunInput {
                feed: feed.to_string(),
                sequence,
                state_time: Some(state_time),
                fetched_at,
                applied_at: OffsetDateTime::now_utc(),
                bytes: Some(bytes_len as i64),
                versions: stats.total as i64,
                created: stats.created as i64,
                modified: stats.modified as i64,
                deleted: stats.deleted as i64,
                duration_ms: Some(started.elapsed().as_millis() as i64),
                error: None,
            },
            pool,
        )
        .await?;
    }

    let tip = osm_sync_tip::queries::upsert(feed, sequence, state_time, pool).await?;

    info!(
        feed,
        sequence,
        state_time = ?state_time,
        bytes = bytes_len,
        versions = stats.total,
        created = stats.created,
        modified = stats.modified,
        deleted = stats.deleted,
        applied = stats.applied,
        in_scope = stats.in_scope,
        removed = stats.removed,
        skipped = stats.skipped,
        stale = stats.stale,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "osm replication: applied diff"
    );
    Ok(tip.state_time)
}

#[derive(Default)]
struct DiffStats {
    total: usize,
    created: usize,
    modified: usize,
    deleted: usize,
    applied: usize,
    in_scope: usize,
    removed: usize,
    skipped: usize,
    stale: usize,
}

#[cfg(test)]
async fn apply_elements(
    pool: &Pool,
    sequence: i64,
    elements: Vec<DiffElement>,
    known: &mut KnownElements,
) -> Result<DiffStats> {
    let mut stats = DiffStats::default();
    apply_elements_into(pool, sequence, elements, known, &mut stats).await?;
    Ok(stats)
}

async fn apply_elements_into(
    pool: &Pool,
    sequence: i64,
    elements: Vec<DiffElement>,
    known: &mut KnownElements,
    stats: &mut DiffStats,
) -> Result<()> {
    stats.total += elements.len();

    for (index, element) in elements.into_iter().enumerate() {
        // Keep the runtime able to service requests while a large batch is
        // being applied.
        if index.is_multiple_of(1000) {
            tokio::task::yield_now().await;
        }

        match element.action {
            Action::Create => stats.created += 1,
            Action::Modify => stats.modified += 1,
            Action::Delete => stats.deleted += 1,
        }

        let in_scope = is_bitcoin_element(&element.tags);

        // Unknown and out of scope: nothing to keep. Known but already out of
        // scope: ignore later unrelated edits until it is tagged again.
        if !in_scope && known.in_scope(element.r#type, element.osm_id) != Some(true) {
            stats.skipped += 1;
            continue;
        }

        let (lat, lon) = if element.r#type == OsmType::Node {
            (element.lat.unwrap_or(0.0), element.lon.unwrap_or(0.0))
        } else {
            (0.0, 0.0)
        };
        let removed_at = if in_scope {
            None
        } else {
            Some(element.timestamp)
        };
        let removal_reason = if in_scope {
            None
        } else if element.action == Action::Delete {
            Some("deleted".to_string())
        } else {
            Some("untagged".to_string())
        };
        let visible = element.action != Action::Delete;

        if osm_element::queries::upsert(
            OsmElementInput {
                r#type: element.r#type.as_str().to_string(),
                osm_id: element.osm_id,
                version: element.version,
                visible,
                in_scope,
                tags: element.tags.clone(),
                lat,
                lon,
                members: element.members.clone(),
                changeset_id: element.changeset_id,
                uid: element.uid,
                user: element.user.clone(),
                edited_at: element.timestamp,
                removed_at,
                removal_reason,
                last_sequence: sequence,
            },
            pool,
        )
        .await?
        .is_none()
        {
            stats.stale += 1;
            continue;
        }

        known.set(element.r#type, element.osm_id, in_scope);

        osm_element_history::queries::insert(
            OsmElementHistoryInput {
                osm_type: element.r#type.as_str().to_string(),
                osm_id: element.osm_id,
                version: element.version,
                sequence,
                visible,
                tags: element.tags,
                lat,
                lon,
                members: element.members,
                changeset_id: element.changeset_id,
                uid: element.uid,
                user: element.user,
                edited_at: element.timestamp,
            },
            pool,
        )
        .await?;

        stats.applied += 1;
        if in_scope {
            stats.in_scope += 1;
        } else {
            stats.removed += 1;
        }
    }

    Ok(())
}

/// In-memory view of `osm_element`, so the backfill does not issue a SELECT per
/// element version. Kept in sync by `apply_elements`; stale entries are harmless
/// because the DB upsert still guards on version.
#[derive(Default)]
struct KnownElements {
    in_scope: HashMap<(OsmType, i64), bool>,
}

impl KnownElements {
    async fn load(pool: &Pool) -> Result<Self> {
        let rows = osm_element::queries::select_all_states(pool).await?;
        let mut in_scope = HashMap::with_capacity(rows.len());
        for (r#type, osm_id, scoped) in rows {
            if let Some(r#type) = OsmType::parse(&r#type) {
                in_scope.insert((r#type, osm_id), scoped);
            }
        }
        Ok(Self { in_scope })
    }

    fn in_scope(&self, r#type: OsmType, osm_id: i64) -> Option<bool> {
        self.in_scope.get(&(r#type, osm_id)).copied()
    }

    fn set(&mut self, r#type: OsmType, osm_id: i64, scoped: bool) {
        self.in_scope.insert((r#type, osm_id), scoped);
    }

    fn len(&self) -> usize {
        self.in_scope.len()
    }
}

fn is_bitcoin_element(tags: &Map<String, Value>) -> bool {
    tags.get("currency:XBT").and_then(Value::as_str) == Some("yes")
        || matches!(
            tags.get("payment:bitcoin").and_then(Value::as_str),
            Some("yes") | Some("only")
        )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Create,
    Modify,
    Delete,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum OsmType {
    Node,
    Way,
    Relation,
}

impl OsmType {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "node" => Some(Self::Node),
            "way" => Some(Self::Way),
            "relation" => Some(Self::Relation),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Node => "node",
            Self::Way => "way",
            Self::Relation => "relation",
        }
    }
}

#[derive(Debug)]
struct DiffElement {
    action: Action,
    r#type: OsmType,
    osm_id: i64,
    version: i64,
    timestamp: OffsetDateTime,
    uid: Option<i64>,
    user: Option<String>,
    changeset_id: Option<i64>,
    lat: Option<f64>,
    lon: Option<f64>,
    tags: Map<String, Value>,
    members: Option<Value>,
}

struct PendingElement {
    action: Action,
    r#type: OsmType,
    osm_id: i64,
    version: i64,
    timestamp: OffsetDateTime,
    uid: Option<i64>,
    user: Option<String>,
    changeset_id: Option<i64>,
    lat: Option<f64>,
    lon: Option<f64>,
    tags: Map<String, Value>,
    nodes: Vec<i64>,
    relation_members: Vec<Value>,
}

impl PendingElement {
    fn finish(self) -> DiffElement {
        let members = if self.r#type == OsmType::Way {
            if self.nodes.is_empty() {
                None
            } else {
                Some(json!({ "nodes": self.nodes }))
            }
        } else if self.r#type == OsmType::Relation {
            if self.relation_members.is_empty() {
                None
            } else {
                Some(json!({ "members": self.relation_members }))
            }
        } else {
            None
        };

        DiffElement {
            action: self.action,
            r#type: self.r#type,
            osm_id: self.osm_id,
            version: self.version,
            timestamp: self.timestamp,
            uid: self.uid,
            user: self.user,
            changeset_id: self.changeset_id,
            lat: self.lat,
            lon: self.lon,
            tags: self.tags,
            members,
        }
    }
}

fn parse_diff_stream<R: BufRead>(
    reader: R,
    batch_size: usize,
    mut on_batch: impl FnMut(Vec<DiffElement>) -> Result<()>,
) -> Result<()> {
    let mut reader = Reader::from_reader(reader);
    let mut buf = Vec::new();
    let mut action: Option<Action> = None;
    let mut current: Option<PendingElement> = None;
    let mut batch = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(event)) => match event.local_name().as_ref() {
                "create" => action = Some(Action::Create),
                "modify" => action = Some(Action::Modify),
                "delete" => action = Some(Action::Delete),
                "node" | "way" | "relation" => {
                    current = Some(pending_from_start(&event, action)?);
                }
                "tag" => {
                    if let Some(element) = current.as_mut() {
                        element.add_tag(&event)?;
                    }
                }
                "nd" => {
                    if let Some(element) = current.as_mut() {
                        element.add_node_ref(&event)?;
                    }
                }
                "member" => {
                    if let Some(element) = current.as_mut() {
                        element.add_member(&event)?;
                    }
                }
                _ => {}
            },
            Ok(Event::Empty(event)) => match event.local_name().as_ref() {
                "node" | "way" | "relation" => {
                    batch.push(pending_from_start(&event, action)?.finish());
                }
                "tag" => {
                    if let Some(element) = current.as_mut() {
                        element.add_tag(&event)?;
                    }
                }
                "nd" => {
                    if let Some(element) = current.as_mut() {
                        element.add_node_ref(&event)?;
                    }
                }
                "member" => {
                    if let Some(element) = current.as_mut() {
                        element.add_member(&event)?;
                    }
                }
                _ => {}
            },
            Ok(Event::End(event)) => match event.local_name().as_ref() {
                "create" | "modify" | "delete" => action = None,
                "node" | "way" | "relation" => {
                    if let Some(element) = current.take() {
                        batch.push(element.finish());
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => return Err(format!("failed to parse OsmChange XML: {err}").into()),
        }

        if batch.len() >= batch_size {
            on_batch(std::mem::take(&mut batch))?;
            batch = Vec::with_capacity(batch_size.min(16_384));
        }
        buf.clear();
    }

    if !batch.is_empty() {
        on_batch(batch)?;
    }
    Ok(())
}

#[cfg(test)]
fn parse_diff(xml: &str) -> Result<Vec<DiffElement>> {
    let mut elements = Vec::new();
    parse_diff_stream(xml.as_bytes(), usize::MAX, |batch| {
        elements.extend(batch);
        Ok(())
    })?;
    Ok(elements)
}

impl PendingElement {
    fn add_tag(&mut self, event: &BytesStart<'_>) -> Result<()> {
        let key = required_attribute(event, "k")?;
        let value = required_attribute(event, "v")?;
        self.tags.insert(key, Value::String(value));
        Ok(())
    }

    fn add_node_ref(&mut self, event: &BytesStart<'_>) -> Result<()> {
        self.nodes.push(required_i64(event, "ref")?);
        Ok(())
    }

    fn add_member(&mut self, event: &BytesStart<'_>) -> Result<()> {
        self.relation_members.push(json!({
            "type": required_attribute(event, "type")?,
            "ref": required_i64(event, "ref")?,
            "role": attribute(event, "role")?.unwrap_or_default(),
        }));
        Ok(())
    }
}

fn pending_from_start(event: &BytesStart<'_>, action: Option<Action>) -> Result<PendingElement> {
    let action = action.ok_or("element outside of create/modify/delete")?;
    let name = event.local_name();
    let r#type = OsmType::parse(name.as_ref())
        .ok_or_else(|| format!("unknown element type <{}>", name.as_ref()))?;
    let timestamp = required_attribute(event, "timestamp")?;

    Ok(PendingElement {
        action,
        r#type,
        osm_id: required_i64(event, "id")?,
        version: required_i64(event, "version")?,
        timestamp: OffsetDateTime::parse(&timestamp, &Rfc3339)?,
        uid: optional_i64(event, "uid")?,
        user: attribute(event, "user")?,
        changeset_id: optional_i64(event, "changeset")?,
        lat: optional_f64(event, "lat")?,
        lon: optional_f64(event, "lon")?,
        tags: Map::new(),
        nodes: Vec::new(),
        relation_members: Vec::new(),
    })
}

fn attribute(event: &BytesStart<'_>, key: &str) -> Result<Option<String>> {
    for attribute in event.attributes() {
        let attribute = attribute.map_err(|err| format!("invalid XML attribute: {err}"))?;
        if attribute.key.as_ref() == key {
            let value = attribute
                .normalized_value(XmlVersion::Explicit1_0)
                .map_err(|err| format!("invalid XML attribute value: {err}"))?;
            return Ok(Some(value.into_owned()));
        }
    }
    Ok(None)
}

fn required_attribute(event: &BytesStart<'_>, key: &str) -> Result<String> {
    attribute(event, key)?.ok_or_else(|| {
        format!(
            "missing attribute {key} on <{}>",
            event.local_name().as_ref(),
        )
        .into()
    })
}

fn required_i64(event: &BytesStart<'_>, key: &str) -> Result<i64> {
    let raw = required_attribute(event, key)?;
    raw.parse::<i64>()
        .map_err(|err| format!("invalid attribute {key}={raw:?}: {err}").into())
}

fn optional_i64(event: &BytesStart<'_>, key: &str) -> Result<Option<i64>> {
    let Some(raw) = attribute(event, key)? else {
        return Ok(None);
    };
    Ok(Some(raw.parse::<i64>().map_err(|err| {
        format!("invalid attribute {key}={raw:?}: {err}")
    })?))
}

fn optional_f64(event: &BytesStart<'_>, key: &str) -> Result<Option<f64>> {
    let Some(raw) = attribute(event, key)? else {
        return Ok(None);
    };
    Ok(Some(raw.parse::<f64>().map_err(|err| {
        format!("invalid attribute {key}={raw:?}: {err}")
    })?))
}

async fn sleep_or_shutdown(duration: Duration, shutdown: &CancellationToken) -> bool {
    tokio::select! {
        _ = shutdown.cancelled() => true,
        _ = tokio::time::sleep(duration) => false,
    }
}

#[cfg(test)]
mod test {
    use super::{Action, DiffElement, FeedState, KnownElements, OsmType};
    use crate::db::main::test::pool;
    use crate::db::main::{osm_element, osm_element_history};
    use crate::Result;
    use serde_json::{json, Map};
    use time::macros::datetime;

    const STATE: &str = "#Wed Dec 02 04:42:01 UTC 2026
sequenceNumber=7397345
timestamp=2026-12-02T04\\:41\\:31Z
txnMaxQueried=1
txnReadyList=
txnMax=1
txnActiveList=
";

    const DIFF: &str = r#"<?xml version='1.0' encoding='UTF-8'?>
<osmChange version="0.6" generator="test">
  <create>
    <node id="1" version="1" timestamp="2026-01-01T00:00:00Z" uid="10" user="alice" changeset="100" lat="1.5" lon="2.5">
      <tag k="currency:XBT" v="yes"/>
      <tag k="name" v="Shop &amp; Cafe"/>
    </node>
    <way id="2" version="1" timestamp="2026-01-01T00:00:00Z" changeset="100">
      <nd ref="1"/>
      <nd ref="3"/>
      <tag k="currency:XBT" v="yes"/>
    </way>
  </create>
  <modify>
    <relation id="3" version="2" timestamp="2026-01-01T00:00:00Z" changeset="101">
      <member type="node" ref="1" role="stop"/>
      <tag k="payment:bitcoin" v="only"/>
    </relation>
  </modify>
  <delete>
    <node id="4" version="5" timestamp="2026-01-01T00:00:00Z" changeset="102" lat="0" lon="0"/>
  </delete>
</osmChange>
"#;

    #[test]
    fn parse_state_reads_sequence_and_timestamp() -> Result<()> {
        let state: FeedState = super::parse_state(STATE)?;
        assert_eq!(7397345, state.sequence);
        assert_eq!(datetime!(2026-12-02 04:41:31 UTC), state.timestamp);
        Ok(())
    }

    #[test]
    fn sequence_path_pads_each_group() {
        assert_eq!("000/000/001", super::sequence_path(1));
        assert_eq!("007/397/345", super::sequence_path(7397345));
    }

    #[test]
    fn feed_tiers_follow_age() {
        let now = datetime!(2026-12-02 12:00 UTC);
        assert_eq!(
            "day",
            super::desired_feed(now - time::Duration::days(30), now)
        );
        assert_eq!(
            "day",
            super::desired_feed(now - time::Duration::days(8), now)
        );
        assert_eq!(
            "hour",
            super::desired_feed(now - time::Duration::days(6), now)
        );
        assert_eq!(
            "hour",
            super::desired_feed(now - time::Duration::hours(25), now)
        );
        assert_eq!(
            "minute",
            super::desired_feed(now - time::Duration::hours(23), now)
        );
    }

    #[test]
    fn parse_diff_reads_all_actions() -> Result<()> {
        let elements = super::parse_diff(DIFF)?;
        assert_eq!(4, elements.len());
        assert_eq!(Action::Create, elements[0].action);
        assert_eq!(OsmType::Node, elements[0].r#type);
        assert_eq!(1, elements[0].osm_id);
        assert_eq!(Some(1.5), elements[0].lat);
        assert_eq!(Some(2.5), elements[0].lon);
        assert_eq!(Some("Shop & Cafe"), elements[0].tags["name"].as_str());
        assert!(elements[0].members.is_none());

        assert_eq!(Some(json!({"nodes": [1, 3]})), elements[1].members);

        assert_eq!(Action::Modify, elements[2].action);
        assert_eq!(OsmType::Relation, elements[2].r#type);
        assert_eq!(
            Some(json!({"members": [{"type": "node", "ref": 1, "role": "stop"}]})),
            elements[2].members
        );

        assert_eq!(Action::Delete, elements[3].action);
        assert!(elements[3].tags.is_empty());
        assert!(elements[3].members.is_none());
        Ok(())
    }

    #[test]
    fn parse_diff_stream_emits_batches() -> Result<()> {
        let mut batches = Vec::new();
        super::parse_diff_stream(DIFF.as_bytes(), 2, |batch| {
            batches.push(batch.len());
            Ok(())
        })?;
        assert_eq!(vec![2, 2], batches);
        Ok(())
    }

    #[test]
    fn scope_matches_currency_and_legacy_payment_tags() {
        let mut tags = Map::new();
        tags.insert("currency:XBT".into(), json!("yes"));
        assert!(super::is_bitcoin_element(&tags));

        tags.insert("currency:XBT".into(), json!("only"));
        assert!(!super::is_bitcoin_element(&tags));

        tags.insert("currency:XBT".into(), json!("no"));
        assert!(!super::is_bitcoin_element(&tags));

        let mut legacy = Map::new();
        legacy.insert("payment:bitcoin".into(), json!("yes"));
        assert!(super::is_bitcoin_element(&legacy));

        legacy.insert("payment:bitcoin".into(), json!("only"));
        assert!(super::is_bitcoin_element(&legacy));

        let mut unrelated = Map::new();
        unrelated.insert("amenity".into(), json!("cafe"));
        assert!(!super::is_bitcoin_element(&unrelated));
    }

    fn node(action: Action, osm_id: i64, version: i64, xbt: Option<&str>) -> DiffElement {
        let mut tags = Map::new();
        if let Some(value) = xbt {
            tags.insert("currency:XBT".into(), json!(value));
        }
        DiffElement {
            action,
            r#type: OsmType::Node,
            osm_id,
            version,
            timestamp: datetime!(2026-01-01 00:00 UTC),
            uid: Some(1),
            user: Some("alice".into()),
            changeset_id: Some(2),
            lat: Some(1.0),
            lon: Some(2.0),
            tags,
            members: None,
        }
    }

    #[actix_web::test]
    async fn apply_elements_tracks_scope_lifecycle() -> Result<()> {
        let pool = pool();
        let mut known = KnownElements::default();

        let stats = super::apply_elements(
            &pool,
            1,
            vec![node(Action::Create, 10, 1, Some("yes"))],
            &mut known,
        )
        .await?;
        assert_eq!(1, stats.applied);
        assert_eq!(1, stats.in_scope);
        let element = osm_element::queries::select_by_osm("node", 10, &pool)
            .await?
            .unwrap();
        assert!(element.in_scope);
        assert!(element.visible);
        assert!(element.removed_at.is_none());
        assert_eq!(
            1,
            osm_element_history::queries::select_by_osm(&element.r#type, element.osm_id, &pool)
                .await?
                .len()
        );

        let stats = super::apply_elements(
            &pool,
            2,
            vec![node(Action::Modify, 10, 2, None)],
            &mut known,
        )
        .await?;
        assert_eq!(1, stats.removed);
        let element = osm_element::queries::select_by_osm("node", 10, &pool)
            .await?
            .unwrap();
        assert!(!element.in_scope);
        assert!(element.visible);
        assert_eq!(Some("untagged"), element.removal_reason.as_deref());
        assert!(element.removed_at.is_some());

        let stats = super::apply_elements(
            &pool,
            3,
            vec![node(Action::Delete, 10, 3, None)],
            &mut known,
        )
        .await?;
        assert_eq!(0, stats.removed);
        assert_eq!(1, stats.skipped);
        let element = osm_element::queries::select_by_osm("node", 10, &pool)
            .await?
            .unwrap();
        assert!(!element.in_scope);
        assert_eq!(Some("untagged"), element.removal_reason.as_deref());
        Ok(())
    }

    #[actix_web::test]
    async fn apply_elements_deletes_known_elements() -> Result<()> {
        let pool = pool();
        let mut known = KnownElements::default();
        super::apply_elements(
            &pool,
            1,
            vec![node(Action::Create, 11, 1, Some("yes"))],
            &mut known,
        )
        .await?;

        let stats = super::apply_elements(
            &pool,
            2,
            vec![node(Action::Delete, 11, 2, None)],
            &mut known,
        )
        .await?;
        assert_eq!(1, stats.removed);
        let element = osm_element::queries::select_by_osm("node", 11, &pool)
            .await?
            .unwrap();
        assert!(!element.visible);
        assert!(!element.in_scope);
        assert_eq!(Some("deleted"), element.removal_reason.as_deref());
        Ok(())
    }

    #[actix_web::test]
    async fn apply_elements_ignores_unknown_unrelated_elements() -> Result<()> {
        let pool = pool();
        let mut known = KnownElements::default();
        let stats = super::apply_elements(
            &pool,
            1,
            vec![node(Action::Create, 12, 1, None)],
            &mut known,
        )
        .await?;
        assert_eq!(1, stats.skipped);
        assert_eq!(0, stats.applied);
        assert!(osm_element::queries::select_by_osm("node", 12, &pool)
            .await?
            .is_none());
        Ok(())
    }

    #[actix_web::test]
    async fn apply_elements_ignores_stale_versions() -> Result<()> {
        let pool = pool();
        let mut known = KnownElements::default();
        super::apply_elements(
            &pool,
            1,
            vec![node(Action::Create, 13, 2, Some("yes"))],
            &mut known,
        )
        .await?;
        let stats = super::apply_elements(
            &pool,
            2,
            vec![node(Action::Modify, 13, 1, Some("yes"))],
            &mut known,
        )
        .await?;
        assert_eq!(1, stats.stale);
        assert_eq!(0, stats.applied);
        Ok(())
    }

    #[test]
    fn seed_blocking_imports_and_rebuilds() -> Result<()> {
        use crate::db::main::test::conn;

        let mut conn = conn();
        let path = std::env::temp_dir().join(format!("btcmap-osm-seed-{}.sql", std::process::id()));
        std::fs::write(
            &path,
            r#"PRAGMA foreign_keys=OFF;
BEGIN;
INSERT INTO osm_element_history (osm_type, osm_id, version, sequence, visible, tags, lat, lon, members, changeset_id, uid, user, edited_at, recorded_at) VALUES ('node', 1, 1, 1, 1, '{"currency:XBT":"yes"}', 1.0, 2.0, NULL, 1, 2, 'alice', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
INSERT INTO osm_sync_tip (id, feed, sequence, state_time) VALUES (1, 'day', 1, '2026-01-01T00:00:00Z');
COMMIT;
"#,
        )?;

        fn assert_imported(conn: &rusqlite::Connection) -> Result<()> {
            let element =
                crate::db::main::osm_element::blocking_queries::select_by_osm("node", 1, conn)?
                    .unwrap();
            assert!(element.in_scope);
            assert_eq!(1, element.version);
            assert_eq!(
                1,
                crate::db::main::osm_element_history::blocking_queries::select_by_osm(
                    "node", 1, conn
                )?
                .len()
            );
            Ok(())
        }

        match super::seed_blocking(&path, &mut conn)? {
            super::SeedOutcome::Seeded { history, elements } => {
                assert_eq!(1, history);
                assert_eq!(1, elements);
            }
            _ => panic!("expected seed"),
        }
        assert_imported(&conn)?;

        // Completed import with the projection missing: rebuild only.
        conn.execute("DELETE FROM osm_element", [])?;
        match super::seed_blocking(&path, &mut conn)? {
            super::SeedOutcome::Rebuilt { elements } => assert_eq!(1, elements),
            _ => panic!("expected rebuild"),
        }
        assert_imported(&conn)?;

        // Partial import (tip missing): reset and re-import.
        conn.execute("DELETE FROM osm_sync_tip", [])?;
        match super::seed_blocking(&path, &mut conn)? {
            super::SeedOutcome::Seeded { history, elements } => {
                assert_eq!(1, history);
                assert_eq!(1, elements);
            }
            _ => panic!("expected re-seed after a partial import"),
        }
        assert_imported(&conn)?;

        // Fully populated: snapshot is ignored.
        match super::seed_blocking(&path, &mut conn)? {
            super::SeedOutcome::AlreadyPopulated => {}
            _ => panic!("expected snapshot to be ignored"),
        }

        std::fs::remove_file(&path)?;
        Ok(())
    }

    fn way_input(osm_id: i64) -> crate::db::main::osm_element::schema::OsmElementInput {
        let mut tags = Map::new();
        tags.insert("currency:XBT".into(), json!("yes"));
        crate::db::main::osm_element::schema::OsmElementInput {
            r#type: "way".into(),
            osm_id,
            version: 1,
            visible: true,
            in_scope: true,
            tags,
            lat: 0.0,
            lon: 0.0,
            members: Some(json!({"nodes": [1, 2]})),
            changeset_id: Some(100),
            uid: Some(1),
            user: Some("alice".into()),
            edited_at: datetime!(2026-01-01 00:00 UTC),
            removed_at: None,
            removal_reason: None,
            last_sequence: 1,
        }
    }

    #[actix_web::test]
    async fn resolve_pending_coordinates_fetches_and_updates_way() -> Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let pool = pool();
        osm_element::queries::upsert(way_input(123), &pool).await?;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let n = socket.read(&mut buf).await.unwrap();
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            let body = r#"{
                "version": "0.6",
                "elements": [
                    {"type": "node", "id": 1, "lat": 10.0, "lon": 20.0},
                    {"type": "node", "id": 2, "lat": 14.0, "lon": 24.0},
                    {"type": "way", "id": 123, "nodes": [1, 2]}
                ]
            }"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            request
        });

        let client = crate::service::osm::api_client()?;
        let shutdown = tokio_util::sync::CancellationToken::new();
        let mut failed = std::collections::HashSet::new();
        let base_url = format!("http://{addr}/api/0.6");
        let resolved =
            super::resolve_pending_coordinates(&pool, &client, &base_url, &shutdown, &mut failed)
                .await?;
        assert_eq!(1, resolved);

        let element = osm_element::queries::select_by_osm("way", 123, &pool)
            .await?
            .unwrap();
        assert_eq!((12.0, 22.0), (element.lat, element.lon));
        assert!(failed.is_empty());
        assert_eq!(
            Vec::<(&str, i64, i64)>::new(),
            osm_element::queries::select_pending_coordinates(&pool)
                .await?
                .iter()
                .map(|(t, id, v)| (t.as_str(), *id, *v))
                .collect::<Vec<_>>()
        );

        let request = server.await.unwrap();
        assert!(request.starts_with("GET /api/0.6/way/123/full.json"));
        assert!(request
            .to_ascii_lowercase()
            .contains("user-agent: btcmap-api/1.0"));
        Ok(())
    }

    #[actix_web::test]
    async fn resolve_pending_coordinates_skips_missing_geometry() -> Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let pool = pool();
        osm_element::queries::upsert(way_input(456), &pool).await?;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = socket.read(&mut buf).await.unwrap();
            socket
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
        });

        let client = crate::service::osm::api_client()?;
        let shutdown = tokio_util::sync::CancellationToken::new();
        let mut failed = std::collections::HashSet::new();
        let base_url = format!("http://{addr}/api/0.6");
        let resolved =
            super::resolve_pending_coordinates(&pool, &client, &base_url, &shutdown, &mut failed)
                .await?;
        assert_eq!(0, resolved);
        assert!(failed.contains(&("way".to_string(), 456, 1)));
        let element = osm_element::queries::select_by_osm("way", 456, &pool)
            .await?
            .unwrap();
        assert_eq!((0.0, 0.0), (element.lat, element.lon));
        Ok(())
    }
}
