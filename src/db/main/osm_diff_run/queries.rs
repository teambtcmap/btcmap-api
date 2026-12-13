use super::{
    blocking_queries,
    schema::{OsmDiffRun, OsmDiffRunInput},
};
use crate::Result;
use deadpool_sqlite::Pool;

pub async fn select_by_feed_and_sequence(
    feed: &str,
    sequence: i64,
    pool: &Pool,
) -> Result<Option<OsmDiffRun>> {
    let feed = feed.to_string();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_feed_and_sequence(&feed, sequence, conn))
        .await?
}

pub async fn upsert(input: OsmDiffRunInput, pool: &Pool) -> Result<OsmDiffRun> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::upsert(&input, conn))
        .await?
}
