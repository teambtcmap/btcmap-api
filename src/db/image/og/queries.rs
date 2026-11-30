use super::blocking_queries;
use super::schema::OgImage;
use crate::Result;
use deadpool_sqlite::Pool;

pub async fn upsert(
    id: String,
    image_data: Vec<u8>,
    width: i64,
    height: i64,
    format: String,
    size: i64,
    pool: &Pool,
) -> Result<OgImage> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::upsert(&id, image_data, width, height, &format, size, conn)
        })
        .await?
}

pub async fn select_by_id(id: &str, pool: &Pool) -> Result<Option<OgImage>> {
    let id = id.to_owned();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_id(&id, conn))
        .await?
}

#[allow(dead_code)]
pub async fn delete(id: &str, pool: &Pool) -> Result<usize> {
    let id = id.to_owned();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::delete(&id, conn))
        .await?
}
