use super::schema::{self, OgImage};
use crate::Result;
use rusqlite::{params, Connection};
use schema::Columns::*;
use schema::TABLE_NAME as TABLE;

pub fn upsert(
    id: &str,
    image_data: Vec<u8>,
    width: i64,
    height: i64,
    format: &str,
    size: i64,
    conn: &Connection,
) -> Result<OgImage> {
    let sql = format!(
        r#"
            INSERT INTO {TABLE} ({Id}, {ImageData}, {Width}, {Height}, {Format}, {Size})
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT({Id}) DO UPDATE SET
                {ImageData} = excluded.{ImageData},
                {Width} = excluded.{Width},
                {Height} = excluded.{Height},
                {Format} = excluded.{Format},
                {Size} = excluded.{Size}
            RETURNING {projection}
        "#,
        projection = OgImage::projection(),
    );
    conn.query_row(
        &sql,
        params![id, image_data, width, height, format, size],
        OgImage::mapper(),
    )
    .map_err(Into::into)
}

pub fn select_by_id(id: &str, conn: &Connection) -> Result<Option<OgImage>> {
    match conn
        .prepare(&format!(
            r#"
                SELECT {projection}
                FROM {TABLE}
                WHERE {Id} = ?1
            "#,
            projection = OgImage::projection(),
        ))?
        .query_row(params![id], OgImage::mapper())
    {
        Ok(og_image) => Ok(Some(og_image)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn delete(id: &str, conn: &Connection) -> Result<usize> {
    conn.execute(
        &format!(
            r#"
                DELETE FROM {TABLE}
                WHERE {Id} = ?1
            "#
        ),
        params![id],
    )
    .map_err(Into::into)
}

#[cfg(test)]
mod test {
    use super::super::super::test::conn;
    use crate::Result;

    #[test]
    fn upsert_inserts() -> Result<()> {
        let conn = conn();
        let id = "place:1";
        let image_data = vec![1, 2, 3, 4, 5];

        let inserted = super::upsert(id, image_data.clone(), 600, 315, "jpeg", 5, &conn)?;
        let selected = super::select_by_id(id, &conn)?;

        assert!(selected.is_some());
        let selected = selected.unwrap();
        assert_eq!(selected.id, id);
        assert_eq!(selected.image_data, image_data);
        assert_eq!(selected.width, 600);
        assert_eq!(selected.height, 315);
        assert_eq!(selected.format, "jpeg");
        assert_eq!(selected.size, 5);
        assert!(selected.created_at > time::OffsetDateTime::UNIX_EPOCH);
        assert_eq!(selected.created_at, inserted.created_at);

        Ok(())
    }

    #[test]
    fn upsert_replaces_existing_row() -> Result<()> {
        let conn = conn();
        let id = "place:1";

        super::upsert(id, vec![1, 2, 3], 600, 315, "jpeg", 3, &conn)?;
        let updated = super::upsert(id, vec![4, 5], 300, 200, "png", 2, &conn)?;
        let selected = super::select_by_id(id, &conn)?.unwrap();

        assert_eq!(selected.image_data, vec![4, 5]);
        assert_eq!(selected.width, 300);
        assert_eq!(selected.height, 200);
        assert_eq!(selected.format, "png");
        assert_eq!(selected.size, 2);
        // Re-rendering keeps the original creation timestamp.
        assert_eq!(selected.created_at, updated.created_at);

        Ok(())
    }

    #[test]
    fn select_by_id_not_exists() -> Result<()> {
        let conn = conn();
        let res = super::select_by_id("place:9999", &conn)?;

        assert!(res.is_none());

        Ok(())
    }

    #[test]
    fn delete() -> Result<()> {
        let conn = conn();
        let id = "place:1";

        super::upsert(id, vec![1, 2, 3], 600, 315, "jpeg", 3, &conn)?;
        assert!(super::select_by_id(id, &conn)?.is_some());

        super::delete(id, &conn)?;
        assert!(super::select_by_id(id, &conn)?.is_none());

        Ok(())
    }
}
