use super::{
    blocking_queries,
    blocking_queries::ActivityHistoryRow,
    schema::{OsmElementHistory, OsmElementHistoryInput},
};
use crate::Result;
use deadpool_sqlite::Pool;
use time::OffsetDateTime;

pub async fn insert(
    input: OsmElementHistoryInput,
    pool: &Pool,
) -> Result<Option<OsmElementHistory>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::insert(&input, conn))
        .await?
}

pub async fn select_by_osm(
    osm_type: &str,
    osm_id: i64,
    pool: &Pool,
) -> Result<Vec<OsmElementHistory>> {
    let osm_type = osm_type.to_string();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_osm(&osm_type, osm_id, conn))
        .await?
}

pub async fn select_by_sequence(sequence: i64, pool: &Pool) -> Result<Vec<OsmElementHistory>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_sequence(sequence, conn))
        .await?
}

pub async fn select_latest(
    osm_type: &str,
    osm_id: i64,
    pool: &Pool,
) -> Result<Option<OsmElementHistory>> {
    let osm_type = osm_type.to_string();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_latest(&osm_type, osm_id, conn))
        .await?
}

pub async fn select_area_activity(
    area_id: i64,
    since: OffsetDateTime,
    limit: i64,
    pool: &Pool,
) -> Result<Vec<ActivityHistoryRow>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_area_activity(area_id, since, limit, conn))
        .await?
}

pub async fn select_place_history(
    place_id: i64,
    since: OffsetDateTime,
    limit: i64,
    pool: &Pool,
) -> Result<Vec<ActivityHistoryRow>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_place_history(place_id, since, limit, conn))
        .await?
}
