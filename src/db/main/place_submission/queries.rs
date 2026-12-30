use crate::{
    db::main::place_submission::{
        blocking_queries,
        blocking_queries::{InsertArgs, UpdateArgs},
        schema::{OriginSubmissionCounts, PlaceSubmission, RevocationAction},
    },
    Result,
};
use deadpool_sqlite::Pool;
use geojson::JsonObject;
use time::OffsetDateTime;

pub async fn insert(args: InsertArgs, pool: &Pool) -> Result<PlaceSubmission> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::insert(&args, conn))
        .await?
}

pub async fn update(id: i64, args: UpdateArgs, pool: &Pool) -> Result<PlaceSubmission> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::update(id, &args, conn))
        .await?
}

pub async fn select_open_and_not_revoked(pool: &Pool) -> Result<Vec<PlaceSubmission>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_open_and_not_revoked(conn))
        .await?
}

pub async fn select_revoked_with_ticket_url(pool: &Pool) -> Result<Vec<PlaceSubmission>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_revoked_with_ticket_url(conn))
        .await?
}

pub async fn set_revocation_action(
    id: i64,
    action: RevocationAction,
    pool: &Pool,
) -> Result<PlaceSubmission> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_revocation_action(id, action, conn))
        .await?
}

pub async fn set_revocation_processed(
    id: i64,
    processed: bool,
    pool: &Pool,
) -> Result<PlaceSubmission> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_revocation_processed(id, processed, conn))
        .await?
}

pub async fn select_all(
    origin: Option<String>,
    created_since: Option<OffsetDateTime>,
    revoked: Option<bool>,
    pool: &Pool,
) -> Result<Vec<PlaceSubmission>> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::select_all(origin.as_deref(), created_since, revoked, conn)
        })
        .await?
}

pub async fn select_by_submitted_by(
    submitted_by: i64,
    pool: &Pool,
) -> Result<Vec<PlaceSubmission>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_submitted_by(submitted_by, conn))
        .await?
}

#[cfg(test)]
pub async fn set_created_at(
    id: i64,
    created_at: OffsetDateTime,
    pool: &Pool,
) -> Result<PlaceSubmission> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_created_at(id, created_at, conn))
        .await?
}

#[cfg(test)]
pub async fn set_deleted_at(
    id: i64,
    deleted_at: Option<OffsetDateTime>,
    pool: &Pool,
) -> Result<PlaceSubmission> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_deleted_at(id, deleted_at, conn))
        .await?
}

pub async fn select_origin_counts_since(
    since: OffsetDateTime,
    pool: &Pool,
) -> Result<Vec<OriginSubmissionCounts>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_origin_counts_since(since, conn))
        .await?
}

pub async fn select_by_id(id: i64, pool: &Pool) -> Result<PlaceSubmission> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_id(id, conn))
        .await?
}

pub async fn select_by_origin_and_external_id(
    origin: String,
    external_id: String,
    pool: &Pool,
) -> Result<Option<PlaceSubmission>> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::select_by_origin_and_external_id(&origin, &external_id, conn)
        })
        .await?
}

pub async fn set_fields(
    id: i64,
    lat: f64,
    lon: f64,
    category: String,
    name: String,
    extra_fields: &JsonObject,
    pool: &Pool,
) -> Result<PlaceSubmission> {
    let extra_fields = extra_fields.clone();
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::set_fields(id, lat, lon, &category, &name, extra_fields, conn)
        })
        .await?
}

pub async fn set_revoked(id: i64, revoked: bool, pool: &Pool) -> Result<PlaceSubmission> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_revoked(id, revoked, conn))
        .await?
}

pub async fn set_ticket_url(id: i64, ticket_url: String, pool: &Pool) -> Result<PlaceSubmission> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_ticket_url(id, ticket_url, conn))
        .await?
}

pub async fn set_closed_at(
    id: i64,
    closed_at: Option<OffsetDateTime>,
    pool: &Pool,
) -> Result<PlaceSubmission> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_closed_at(id, closed_at, conn))
        .await?
}
