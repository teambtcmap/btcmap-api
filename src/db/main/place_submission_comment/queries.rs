use super::{blocking_queries, schema::PlaceSubmissionComment};
use crate::Result;
use deadpool_sqlite::Pool;
use time::OffsetDateTime;

pub async fn insert(
    place_submission_id: i64,
    user_id: i64,
    comment: impl Into<String>,
    pool: &Pool,
) -> Result<PlaceSubmissionComment> {
    let comment = comment.into();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::insert(place_submission_id, user_id, comment, conn))
        .await?
}

pub async fn select_by_id(id: i64, pool: &Pool) -> Result<PlaceSubmissionComment> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_id(id, conn))
        .await?
}

pub async fn select_by_place_submission_id(
    place_submission_id: i64,
    include_deleted: bool,
    pool: &Pool,
) -> Result<Vec<PlaceSubmissionComment>> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::select_by_place_submission_id(
                place_submission_id,
                include_deleted,
                conn,
            )
        })
        .await?
}

pub async fn update(
    id: i64,
    comment: impl Into<String>,
    pool: &Pool,
) -> Result<PlaceSubmissionComment> {
    let comment = comment.into();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::update(id, comment, conn))
        .await?
}

pub async fn set_deleted_at(
    id: i64,
    deleted_at: Option<OffsetDateTime>,
    pool: &Pool,
) -> Result<PlaceSubmissionComment> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_deleted_at(id, deleted_at, conn))
        .await?
}
