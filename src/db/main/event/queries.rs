use crate::{
    db::main::event::{
        blocking_queries,
        schema::{Event, Status},
    },
    Result,
};
use deadpool_sqlite::Pool;
use time::OffsetDateTime;

pub use super::blocking_queries::RankedEvent;

#[allow(clippy::too_many_arguments)]
pub async fn insert(
    area_id: Option<i64>,
    lat: f64,
    lon: f64,
    name: String,
    website: String,
    starts_at: OffsetDateTime,
    ends_at: Option<OffsetDateTime>,
    pool: &Pool,
) -> Result<Event> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::insert(area_id, lat, lon, &name, &website, starts_at, ends_at, conn)
        })
        .await?
}

#[allow(clippy::too_many_arguments)]
pub async fn insert_with_status(
    area_id: Option<i64>,
    lat: f64,
    lon: f64,
    name: String,
    website: String,
    starts_at: OffsetDateTime,
    ends_at: Option<OffsetDateTime>,
    status: Status,
    submitted_by: Option<i64>,
    place_osm_id: Option<String>,
    description: Option<String>,
    r#type: String,
    pool: &Pool,
) -> Result<Event> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::insert_with_status(
                area_id,
                lat,
                lon,
                &name,
                &website,
                starts_at,
                ends_at,
                status,
                submitted_by,
                place_osm_id.as_deref(),
                description.as_deref(),
                &r#type,
                conn,
            )
        })
        .await?
}

pub async fn select_all(pool: &Pool) -> Result<Vec<Event>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_all(conn))
        .await?
}

pub async fn select_by_id(id: i64, pool: &Pool) -> Result<Event> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_id(id, conn))
        .await?
}

pub async fn select_by_submitted_by(user_id: i64, pool: &Pool) -> Result<Vec<Event>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_submitted_by(user_id, conn))
        .await?
}

pub async fn select_updated_since(
    updated_since: OffsetDateTime,
    include_deleted: bool,
    statuses: Vec<Status>,
    limit: Option<i64>,
    pool: &Pool,
) -> Result<Vec<Event>> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::select_updated_since(
                &updated_since,
                include_deleted,
                &statuses,
                limit,
                conn,
            )
        })
        .await?
}

pub async fn select_by_bbox(
    west: f64,
    south: f64,
    east: f64,
    north: f64,
    pool: &Pool,
) -> Result<Vec<Event>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_bbox(west, south, east, north, conn))
        .await?
}

pub async fn select_upcoming_by_bbox(
    west: f64,
    south: f64,
    east: f64,
    north: f64,
    pool: &Pool,
) -> Result<Vec<Event>> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::select_upcoming_by_bbox(west, south, east, north, conn)
        })
        .await?
}

pub async fn select_by_search(
    query: String,
    location: Option<(f64, f64)>,
    row_limit: i64,
    pool: &Pool,
) -> Result<Vec<RankedEvent>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_search(&query, location, row_limit, conn))
        .await?
}

pub async fn count_by_search(query: String, pool: &Pool) -> Result<i64> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::count_by_search(&query, conn))
        .await?
}

#[allow(clippy::too_many_arguments)]
pub async fn update(
    id: i64,
    area_id: Option<Option<i64>>,
    lat: Option<f64>,
    lon: Option<f64>,
    name: Option<String>,
    website: Option<String>,
    starts_at: Option<OffsetDateTime>,
    ends_at: Option<Option<OffsetDateTime>>,
    place_osm_id: Option<Option<String>>,
    description: Option<Option<String>>,
    r#type: Option<String>,
    submitted_by: Option<Option<i64>>,
    pool: &Pool,
) -> Result<Event> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::update(
                id,
                area_id,
                lat,
                lon,
                name.as_deref(),
                website.as_deref(),
                starts_at,
                ends_at,
                place_osm_id.as_ref().map(|it| it.as_deref()),
                description.as_ref().map(|it| it.as_deref()),
                r#type.as_deref(),
                submitted_by,
                conn,
            )
        })
        .await?
}

pub async fn set_deleted_at(
    id: i64,
    deleted_at: Option<OffsetDateTime>,
    pool: &Pool,
) -> Result<Event> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_deleted_at(id, deleted_at, conn))
        .await?
}

pub async fn select_count_since(since: OffsetDateTime, pool: &Pool) -> Result<i64> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_count_since(since, conn))
        .await?
}

pub async fn select_count_pending(now: OffsetDateTime, pool: &Pool) -> Result<i64> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_count_pending(now, conn))
        .await?
}

pub async fn set_status(id: i64, status: Status, pool: &Pool) -> Result<Event> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_status(id, status, conn))
        .await?
}
