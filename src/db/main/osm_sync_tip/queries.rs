use super::{blocking_queries, schema::OsmSyncTip};
use crate::Result;
use deadpool_sqlite::Pool;
use time::OffsetDateTime;

pub async fn select(pool: &Pool) -> Result<Option<OsmSyncTip>> {
    pool.get()
        .await?
        .interact(|conn| blocking_queries::select(conn))
        .await?
}

pub async fn upsert(
    feed: &str,
    sequence: i64,
    state_time: OffsetDateTime,
    pool: &Pool,
) -> Result<OsmSyncTip> {
    let feed = feed.to_string();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::upsert(&feed, sequence, state_time, conn))
        .await?
}
