use super::schema::{self, UserAvatar};
use crate::Result;
use rusqlite::{params, Connection};
use schema::Columns::*;
use schema::TABLE_NAME as TABLE;

/// Insert a new avatar, or replace the user's existing one.
pub fn upsert(
    user_id: i64,
    image_data: Vec<u8>,
    width: i64,
    height: i64,
    size_bytes: i64,
    conn: &Connection,
) -> Result<UserAvatar> {
    let sql = format!(
        r#"
            INSERT INTO {TABLE} ({UserId}, {ImageData}, {Width}, {Height}, {SizeBytes})
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT({UserId}) DO UPDATE SET
                {ImageData} = excluded.{ImageData},
                {Width} = excluded.{Width},
                {Height} = excluded.{Height},
                {SizeBytes} = excluded.{SizeBytes},
                {CreatedAt} = strftime('%Y-%m-%dT%H:%M:%fZ')
            RETURNING {projection}
        "#,
        projection = UserAvatar::projection(),
    );
    conn.query_row(
        &sql,
        params![user_id, image_data, width, height, size_bytes],
        UserAvatar::mapper(),
    )
    .map_err(Into::into)
}

pub fn select_by_user_id(user_id: i64, conn: &Connection) -> Result<Option<UserAvatar>> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        &format!(
            r#"
                SELECT {projection}
                FROM {TABLE}
                WHERE {UserId} = ?1
            "#,
            projection = UserAvatar::projection(),
        ),
        params![user_id],
        UserAvatar::mapper(),
    )
    .optional()
    .map_err(Into::into)
}

pub fn delete_by_user_id(user_id: i64, conn: &Connection) -> Result<usize> {
    conn.execute(
        &format!(
            r#"
                DELETE FROM {TABLE}
                WHERE {UserId} = ?1
            "#
        ),
        params![user_id],
    )
    .map_err(Into::into)
}

#[cfg(test)]
mod test {
    use super::super::super::test::conn;
    use crate::Result;

    #[test]
    fn upsert_inserts_and_selects() -> Result<()> {
        let conn = conn();
        let user_id = 7;
        let image_data = vec![1, 2, 3, 4, 5];
        let size_bytes = image_data.len() as i64;

        let inserted = super::upsert(user_id, image_data.clone(), 512, 256, size_bytes, &conn)?;
        let selected = super::select_by_user_id(user_id, &conn)?.unwrap();

        assert_eq!(selected.user_id, user_id);
        assert_eq!(selected.image_data, image_data);
        assert_eq!(selected.width, 512);
        assert_eq!(selected.height, 256);
        assert_eq!(selected.size_bytes, size_bytes);
        assert_eq!(selected.created_at, inserted.created_at);

        Ok(())
    }

    #[test]
    fn upsert_replaces_existing_avatar() -> Result<()> {
        let conn = conn();
        let user_id = 7;

        super::upsert(user_id, vec![1, 2, 3], 100, 100, 3, &conn)?;
        super::upsert(user_id, vec![4, 5], 50, 40, 2, &conn)?;
        let selected = super::select_by_user_id(user_id, &conn)?.unwrap();

        assert_eq!(selected.image_data, vec![4, 5]);
        assert_eq!(selected.width, 50);
        assert_eq!(selected.height, 40);
        assert_eq!(selected.size_bytes, 2);

        Ok(())
    }

    #[test]
    fn select_by_user_id_returns_none_when_missing() -> Result<()> {
        let conn = conn();
        assert!(super::select_by_user_id(9999, &conn)?.is_none());
        Ok(())
    }

    #[test]
    fn delete_by_user_id_removes_avatar() -> Result<()> {
        let conn = conn();
        let user_id = 7;
        super::upsert(user_id, vec![1, 2, 3], 100, 100, 3, &conn)?;

        assert_eq!(super::delete_by_user_id(user_id, &conn)?, 1);
        assert!(super::select_by_user_id(user_id, &conn)?.is_none());
        assert_eq!(super::delete_by_user_id(user_id, &conn)?, 0);

        Ok(())
    }
}
