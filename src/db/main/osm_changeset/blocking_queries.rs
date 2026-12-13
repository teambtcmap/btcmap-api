use super::schema::{self, Columns, OsmChangeset, OsmChangesetInput};
use crate::Result;
use rusqlite::{named_params, params, Connection, OptionalExtension};
use time::format_description::well_known::Rfc3339;

pub fn select_by_id(id: i64, conn: &Connection) -> Result<Option<OsmChangeset>> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {id} = ?1
        "#,
        projection = OsmChangeset::projection(),
        table = schema::TABLE_NAME,
        id = Columns::Id.as_ref(),
    );
    conn.query_row(&sql, params![id], OsmChangeset::mapper())
        .optional()
        .map_err(Into::into)
}

pub fn upsert(input: &OsmChangesetInput, conn: &Connection) -> Result<OsmChangeset> {
    let tags = serde_json::to_string(&input.tags)?;
    let opened_at = input.opened_at.map(|it| it.format(&Rfc3339)).transpose()?;
    let closed_at = input.closed_at.map(|it| it.format(&Rfc3339)).transpose()?;

    let sql = format!(
        r#"
            INSERT INTO {table} (
                {id},
                {uid},
                {user},
                {opened_at},
                {closed_at},
                {num_changes},
                {comment},
                {tags},
                {bbox_west},
                {bbox_south},
                {bbox_east},
                {bbox_north}
            ) VALUES (
                :id,
                :uid,
                :user,
                :opened_at,
                :closed_at,
                :num_changes,
                :comment,
                :tags,
                :bbox_west,
                :bbox_south,
                :bbox_east,
                :bbox_north
            )
            ON CONFLICT({id}) DO UPDATE SET
                {uid} = excluded.{uid},
                {user} = excluded.{user},
                {opened_at} = excluded.{opened_at},
                {closed_at} = excluded.{closed_at},
                {num_changes} = excluded.{num_changes},
                {comment} = excluded.{comment},
                {tags} = excluded.{tags},
                {bbox_west} = excluded.{bbox_west},
                {bbox_south} = excluded.{bbox_south},
                {bbox_east} = excluded.{bbox_east},
                {bbox_north} = excluded.{bbox_north},
                {synced_at} = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
            RETURNING {projection}
        "#,
        table = schema::TABLE_NAME,
        id = Columns::Id.as_ref(),
        uid = Columns::Uid.as_ref(),
        user = Columns::User.as_ref(),
        opened_at = Columns::OpenedAt.as_ref(),
        closed_at = Columns::ClosedAt.as_ref(),
        num_changes = Columns::NumChanges.as_ref(),
        comment = Columns::Comment.as_ref(),
        tags = Columns::Tags.as_ref(),
        bbox_west = Columns::BboxWest.as_ref(),
        bbox_south = Columns::BboxSouth.as_ref(),
        bbox_east = Columns::BboxEast.as_ref(),
        bbox_north = Columns::BboxNorth.as_ref(),
        synced_at = Columns::SyncedAt.as_ref(),
        projection = OsmChangeset::projection(),
    );

    conn.query_row(
        &sql,
        named_params! {
            ":id": input.id,
            ":uid": input.uid,
            ":user": input.user,
            ":opened_at": opened_at,
            ":closed_at": closed_at,
            ":num_changes": input.num_changes,
            ":comment": input.comment,
            ":tags": tags,
            ":bbox_west": input.bbox_west,
            ":bbox_south": input.bbox_south,
            ":bbox_east": input.bbox_east,
            ":bbox_north": input.bbox_north,
        },
        OsmChangeset::mapper(),
    )
    .map_err(Into::into)
}

#[cfg(test)]
mod test {
    use super::schema::OsmChangesetInput;
    use crate::db::main::test::conn;
    use crate::Result;
    use serde_json::{json, Map};
    use time::macros::datetime;

    fn input() -> OsmChangesetInput {
        let mut tags = Map::new();
        tags.insert("comment".into(), json!("add merchant"));
        OsmChangesetInput {
            id: 999,
            uid: Some(42),
            user: Some("alice".into()),
            opened_at: Some(datetime!(2026-01-01 00:00 UTC)),
            closed_at: Some(datetime!(2026-01-01 00:01 UTC)),
            num_changes: Some(7),
            comment: Some("add merchant".into()),
            tags,
            bbox_west: Some(1.0),
            bbox_south: Some(2.0),
            bbox_east: Some(3.0),
            bbox_north: Some(4.0),
        }
    }

    #[test]
    fn select_returns_none_for_unknown_changeset() -> Result<()> {
        let conn = conn();
        assert_eq!(None, super::select_by_id(999, &conn)?);
        Ok(())
    }

    #[test]
    fn upsert_inserts_and_updates() -> Result<()> {
        let conn = conn();
        let changeset = super::upsert(&input(), &conn)?;
        assert_eq!(999, changeset.id);
        assert_eq!(Some("add merchant".into()), changeset.comment);
        assert_eq!(Some(changeset), super::select_by_id(999, &conn)?);

        let mut changed = input();
        changed.comment = Some("updated".into());
        changed.num_changes = Some(8);
        let changeset = super::upsert(&changed, &conn)?;
        assert_eq!(Some("updated".into()), changeset.comment);
        assert_eq!(Some(8), changeset.num_changes);
        Ok(())
    }
}
