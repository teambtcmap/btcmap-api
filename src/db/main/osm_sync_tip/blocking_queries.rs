use super::schema::{self, Columns, OsmSyncTip};
use crate::Result;
use rusqlite::{params, Connection, OptionalExtension};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

pub fn select(conn: &Connection) -> Result<Option<OsmSyncTip>> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {id} = 1
        "#,
        projection = OsmSyncTip::projection(),
        table = schema::TABLE_NAME,
        id = Columns::Id.as_ref(),
    );
    conn.query_row(&sql, [], OsmSyncTip::mapper())
        .optional()
        .map_err(Into::into)
}

pub fn upsert(
    feed: &str,
    sequence: i64,
    state_time: OffsetDateTime,
    conn: &Connection,
) -> Result<OsmSyncTip> {
    let sql = format!(
        r#"
            INSERT INTO {table} ({id}, {feed}, {sequence}, {state_time})
            VALUES (1, ?1, ?2, ?3)
            ON CONFLICT({id}) DO UPDATE SET
                {feed} = excluded.{feed},
                {sequence} = excluded.{sequence},
                {state_time} = excluded.{state_time},
                {updated_at} = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
            RETURNING {projection}
        "#,
        table = schema::TABLE_NAME,
        id = Columns::Id.as_ref(),
        feed = Columns::Feed.as_ref(),
        sequence = Columns::Sequence.as_ref(),
        state_time = Columns::StateTime.as_ref(),
        updated_at = Columns::UpdatedAt.as_ref(),
        projection = OsmSyncTip::projection(),
    );
    conn.query_row(
        &sql,
        params![feed, sequence, state_time.format(&Rfc3339)?],
        OsmSyncTip::mapper(),
    )
    .map_err(Into::into)
}

#[cfg(test)]
mod test {
    use crate::db::main::test::conn;
    use crate::Result;
    use time::macros::datetime;

    #[test]
    fn select_returns_none_before_initialization() -> Result<()> {
        let conn = conn();
        assert_eq!(None, super::select(&conn)?);
        Ok(())
    }

    #[test]
    fn upsert_inserts_and_updates_the_single_row() -> Result<()> {
        let conn = conn();
        let first = super::upsert("day", 0, datetime!(1970-01-01 00:00 UTC), &conn)?;
        assert_eq!("day", first.feed);
        assert_eq!(Some(first.clone()), super::select(&conn)?);

        let second = super::upsert("hour", 42, datetime!(2026-01-01 00:00 UTC), &conn)?;
        assert_eq!("hour", second.feed);
        assert_eq!(42, second.sequence);
        assert_eq!(Some(second), super::select(&conn)?);
        Ok(())
    }
}
