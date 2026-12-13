use super::schema::{self, Columns, OsmDiffRun, OsmDiffRunInput};
use crate::Result;
use rusqlite::{named_params, params, Connection, OptionalExtension};
use time::format_description::well_known::Rfc3339;

pub fn select_by_feed_and_sequence(
    feed: &str,
    sequence: i64,
    conn: &Connection,
) -> Result<Option<OsmDiffRun>> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {feed} = ?1 AND {sequence} = ?2
        "#,
        projection = OsmDiffRun::projection(),
        table = schema::TABLE_NAME,
        feed = Columns::Feed.as_ref(),
        sequence = Columns::Sequence.as_ref(),
    );
    conn.query_row(&sql, params![feed, sequence], OsmDiffRun::mapper())
        .optional()
        .map_err(Into::into)
}

pub fn upsert(input: &OsmDiffRunInput, conn: &Connection) -> Result<OsmDiffRun> {
    let state_time = input.state_time.map(|it| it.format(&Rfc3339)).transpose()?;
    let fetched_at = input.fetched_at.format(&Rfc3339)?;
    let applied_at = input.applied_at.format(&Rfc3339)?;

    let sql = format!(
        r#"
            INSERT INTO {table} (
                {feed},
                {sequence},
                {state_time},
                {fetched_at},
                {applied_at},
                {bytes},
                {versions},
                {created},
                {modified},
                {deleted},
                {duration_ms},
                {error}
            ) VALUES (
                :feed,
                :sequence,
                :state_time,
                :fetched_at,
                :applied_at,
                :bytes,
                :versions,
                :created,
                :modified,
                :deleted,
                :duration_ms,
                :error
            )
            ON CONFLICT({feed}, {sequence}) DO UPDATE SET
                {state_time} = excluded.{state_time},
                {fetched_at} = excluded.{fetched_at},
                {applied_at} = excluded.{applied_at},
                {bytes} = excluded.{bytes},
                {versions} = excluded.{versions},
                {created} = excluded.{created},
                {modified} = excluded.{modified},
                {deleted} = excluded.{deleted},
                {duration_ms} = excluded.{duration_ms},
                {error} = excluded.{error}
            RETURNING {projection}
        "#,
        table = schema::TABLE_NAME,
        feed = Columns::Feed.as_ref(),
        sequence = Columns::Sequence.as_ref(),
        state_time = Columns::StateTime.as_ref(),
        fetched_at = Columns::FetchedAt.as_ref(),
        applied_at = Columns::AppliedAt.as_ref(),
        bytes = Columns::Bytes.as_ref(),
        versions = Columns::Versions.as_ref(),
        created = Columns::Created.as_ref(),
        modified = Columns::Modified.as_ref(),
        deleted = Columns::Deleted.as_ref(),
        duration_ms = Columns::DurationMs.as_ref(),
        error = Columns::Error.as_ref(),
        projection = OsmDiffRun::projection(),
    );

    conn.query_row(
        &sql,
        named_params! {
            ":feed": input.feed,
            ":sequence": input.sequence,
            ":state_time": state_time,
            ":fetched_at": fetched_at,
            ":applied_at": applied_at,
            ":bytes": input.bytes,
            ":versions": input.versions,
            ":created": input.created,
            ":modified": input.modified,
            ":deleted": input.deleted,
            ":duration_ms": input.duration_ms,
            ":error": input.error,
        },
        OsmDiffRun::mapper(),
    )
    .map_err(Into::into)
}

#[cfg(test)]
mod test {
    use super::schema::OsmDiffRunInput;
    use crate::db::main::test::conn;
    use crate::Result;
    use time::macros::datetime;

    fn input() -> OsmDiffRunInput {
        OsmDiffRunInput {
            feed: "minute".into(),
            sequence: 100,
            state_time: Some(datetime!(2026-01-01 00:00 UTC)),
            fetched_at: datetime!(2026-01-01 00:00 UTC),
            applied_at: datetime!(2026-01-01 00:00 UTC),
            bytes: Some(1234),
            versions: 10,
            created: 1,
            modified: 2,
            deleted: 3,
            duration_ms: Some(4),
            error: None,
        }
    }

    #[test]
    fn select_returns_none_for_unknown_run() -> Result<()> {
        let conn = conn();
        assert_eq!(
            None,
            super::select_by_feed_and_sequence("minute", 100, &conn)?
        );
        Ok(())
    }

    #[test]
    fn upsert_inserts_and_updates() -> Result<()> {
        let conn = conn();
        let run = super::upsert(&input(), &conn)?;
        assert_eq!(100, run.sequence);
        assert_eq!(10, run.versions);
        assert_eq!(
            Some(run),
            super::select_by_feed_and_sequence("minute", 100, &conn)?
        );

        let mut failed = input();
        failed.error = Some("boom".into());
        let run = super::upsert(&failed, &conn)?;
        assert_eq!(Some("boom".into()), run.error);
        Ok(())
    }

    #[test]
    fn feeds_are_independent() -> Result<()> {
        let conn = conn();
        super::upsert(&input(), &conn)?;
        let mut other = input();
        other.feed = "changesets".into();
        super::upsert(&other, &conn)?;
        assert!(super::select_by_feed_and_sequence("minute", 100, &conn)?.is_some());
        assert!(super::select_by_feed_and_sequence("changesets", 100, &conn)?.is_some());
        Ok(())
    }
}
