use super::{
    blocking_queries,
    schema::{OsmChangeset, OsmChangesetInput},
};
use crate::Result;
use deadpool_sqlite::Pool;

pub async fn select_by_id(id: i64, pool: &Pool) -> Result<Option<OsmChangeset>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_id(id, conn))
        .await?
}

pub async fn upsert(input: OsmChangesetInput, pool: &Pool) -> Result<OsmChangeset> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::upsert(&input, conn))
        .await?
}
