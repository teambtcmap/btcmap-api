use super::{blocking_queries, schema::ElementComment};
use crate::Result;
use deadpool_sqlite::Pool;
use time::OffsetDateTime;

pub async fn insert(
    element_id: i64,
    comment: impl Into<String>,
    user_id: Option<i64>,
    anonymous: bool,
    pool: &Pool,
) -> Result<ElementComment> {
    let comment = comment.into();
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::insert(element_id, comment, user_id, anonymous, conn)
        })
        .await?
}

pub async fn insert_pending(
    element_id: i64,
    comment: impl Into<String>,
    user_id: Option<i64>,
    anonymous: bool,
    pool: &Pool,
) -> Result<ElementComment> {
    let comment = comment.into();
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::insert_pending(element_id, comment, user_id, anonymous, conn)
        })
        .await?
}

pub async fn select_updated_since(
    updated_since: OffsetDateTime,
    include_deleted: bool,
    limit: Option<i64>,
    pool: &Pool,
) -> Result<Vec<ElementComment>> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::select_updated_since(&updated_since, include_deleted, limit, conn)
        })
        .await?
}

pub async fn search(
    include_deleted: bool,
    area_ids: Option<Vec<i64>>,
    limit: i64,
    offset: i64,
    pool: &Pool,
) -> Result<Vec<ElementComment>> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::search(include_deleted, area_ids.as_deref(), limit, offset, conn)
        })
        .await?
}

pub async fn select_by_user_id(
    user_id: i64,
    updated_since: OffsetDateTime,
    include_deleted: bool,
    limit: Option<i64>,
    pool: &Pool,
) -> Result<Vec<ElementComment>> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::select_by_user_id(
                user_id,
                &updated_since,
                include_deleted,
                limit,
                conn,
            )
        })
        .await?
}

pub async fn select_latest(limit: i64, pool: &Pool) -> Result<Vec<ElementComment>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_latest(limit, conn))
        .await?
}

pub async fn select_created_between(
    period_start: OffsetDateTime,
    period_end: OffsetDateTime,
    pool: &Pool,
) -> Result<Vec<ElementComment>> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::select_created_between(&period_start, &period_end, conn)
        })
        .await?
}

pub async fn select_created_between_for_area(
    area_id: i64,
    period_start: OffsetDateTime,
    period_end: OffsetDateTime,
    limit: i64,
    pool: &Pool,
) -> Result<Vec<ElementComment>> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::select_created_between_for_area(
                area_id,
                &period_start,
                &period_end,
                limit,
                conn,
            )
        })
        .await?
}

pub async fn select_created_between_for_element(
    element_id: i64,
    period_start: OffsetDateTime,
    period_end: OffsetDateTime,
    limit: i64,
    pool: &Pool,
) -> Result<Vec<ElementComment>> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::select_created_between_for_element(
                element_id,
                &period_start,
                &period_end,
                limit,
                conn,
            )
        })
        .await?
}

pub async fn select_by_element_id(
    element_id: i64,
    include_deleted: bool,
    limit: i64,
    pool: &Pool,
) -> Result<Vec<ElementComment>> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::select_by_element_id(element_id, include_deleted, limit, conn)
        })
        .await?
}

pub async fn select_by_id(id: i64, pool: &Pool) -> Result<ElementComment> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_id(id, conn))
        .await?
}

pub async fn set_anonymous(id: i64, anonymous: bool, pool: &Pool) -> Result<ElementComment> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_anonymous(id, anonymous, conn))
        .await?
}

pub async fn set_deleted_at(
    id: i64,
    deleted_at: Option<OffsetDateTime>,
    pool: &Pool,
) -> Result<ElementComment> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_deleted_at(id, deleted_at, conn))
        .await?
}

pub async fn publish(id: i64, pool: &Pool) -> Result<ElementComment> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::publish(id, conn))
        .await?
}
