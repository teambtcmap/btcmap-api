use super::{
    blocking_queries,
    schema::{OsmElement, OsmElementInput},
};
use crate::Result;
use deadpool_sqlite::Pool;

pub async fn select_active(pool: &Pool) -> Result<Vec<OsmElement>> {
    pool.get()
        .await?
        .interact(|conn| blocking_queries::select_active(conn))
        .await?
}

pub async fn select_active_by_area_id(area_id: i64, pool: &Pool) -> Result<Vec<OsmElement>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_active_by_area_id(area_id, conn))
        .await?
}

pub async fn select_by_id(id: i64, pool: &Pool) -> Result<OsmElement> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_id(id, conn))
        .await?
}

pub async fn select_by_osm(r#type: &str, osm_id: i64, pool: &Pool) -> Result<Option<OsmElement>> {
    let r#type = r#type.to_string();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_osm(&r#type, osm_id, conn))
        .await?
}

pub async fn select_all_states(pool: &Pool) -> Result<Vec<(String, i64, bool)>> {
    pool.get()
        .await?
        .interact(|conn| blocking_queries::select_all_states(conn))
        .await?
}

pub async fn rebuild_if_empty(pool: &Pool) -> Result<Option<usize>> {
    pool.get()
        .await?
        .interact(|conn| blocking_queries::rebuild_if_empty(conn))
        .await?
}

pub async fn backfill_coordinates_from_element(pool: &Pool) -> Result<usize> {
    pool.get()
        .await?
        .interact(|conn| blocking_queries::backfill_coordinates_from_element(conn))
        .await?
}

pub async fn select_pending_coordinates(pool: &Pool) -> Result<Vec<(String, i64, i64)>> {
    pool.get()
        .await?
        .interact(|conn| blocking_queries::select_pending_coordinates(conn))
        .await?
}

pub async fn set_coordinates(
    r#type: &str,
    osm_id: i64,
    version: i64,
    lat: f64,
    lon: f64,
    pool: &Pool,
) -> Result<bool> {
    let r#type = r#type.to_string();
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::set_coordinates(&r#type, osm_id, version, lat, lon, conn)
        })
        .await?
}

pub async fn upsert(input: OsmElementInput, pool: &Pool) -> Result<Option<OsmElement>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::upsert(&input, conn))
        .await?
}
