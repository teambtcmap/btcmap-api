use super::blocking_queries;
use super::blocking_queries::InsertArgs;
use super::schema::{PlaceImage, PlaceImageMeta};
use crate::Result;
use deadpool_sqlite::Pool;
use std::collections::HashMap;

pub async fn insert(args: InsertArgs, pool: &Pool) -> Result<PlaceImage> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::insert(&args, conn))
        .await?
}

pub async fn select_by_id(id: i64, pool: &Pool) -> Result<PlaceImage> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_id(id, conn))
        .await?
}

pub async fn select_meta_by_id(id: i64, pool: &Pool) -> Result<PlaceImageMeta> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_meta_by_id(id, conn))
        .await?
}

pub async fn select_by_place_id(place_id: i64, pool: &Pool) -> Result<Vec<PlaceImageMeta>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_place_id(place_id, conn))
        .await?
}

pub async fn select_by_place_id_and_type(
    place_id: i64,
    r#type: &str,
    pool: &Pool,
) -> Result<Vec<PlaceImageMeta>> {
    let r#type = r#type.to_owned();
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::select_by_place_id_and_type(place_id, &r#type, conn)
        })
        .await?
}

pub async fn select_by_created_by(created_by: i64, pool: &Pool) -> Result<Vec<PlaceImageMeta>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_created_by(created_by, conn))
        .await?
}

pub async fn select_recent(limit: i64, pool: &Pool) -> Result<Vec<PlaceImageMeta>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_recent(limit, conn))
        .await?
}

pub async fn set_positions(
    place_id: i64,
    r#type: &str,
    ordered_ids: Vec<i64>,
    pool: &Pool,
) -> Result<bool> {
    let r#type = r#type.to_owned();
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::set_positions(place_id, &r#type, &ordered_ids, conn)
        })
        .await?
}

pub async fn delete(id: i64, pool: &Pool) -> Result<usize> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::delete(id, conn))
        .await?
}

pub async fn select_cover_ids_by_type(r#type: &str, pool: &Pool) -> Result<HashMap<i64, i64>> {
    let r#type = r#type.to_owned();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_cover_ids_by_type(&r#type, conn))
        .await?
}
