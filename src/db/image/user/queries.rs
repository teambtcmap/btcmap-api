use super::blocking_queries;
use super::schema::UserAvatar;
use crate::Result;
use deadpool_sqlite::Pool;

pub async fn upsert(
    user_id: i64,
    image_data: Vec<u8>,
    width: i64,
    height: i64,
    size_bytes: i64,
    pool: &Pool,
) -> Result<UserAvatar> {
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::upsert(user_id, image_data, width, height, size_bytes, conn)
        })
        .await?
}

pub async fn select_by_user_id(user_id: i64, pool: &Pool) -> Result<Option<UserAvatar>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_user_id(user_id, conn))
        .await?
}

pub async fn delete_by_user_id(user_id: i64, pool: &Pool) -> Result<usize> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::delete_by_user_id(user_id, conn))
        .await?
}
