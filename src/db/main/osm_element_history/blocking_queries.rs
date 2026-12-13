use super::schema::{self, Columns, OsmElementHistory, OsmElementHistoryInput};
use crate::Result;
use rusqlite::{named_params, params, Connection, OptionalExtension};
use time::format_description::well_known::Rfc3339;

/// Records a version. Replaying the same version is a no-op.
pub fn insert(
    input: &OsmElementHistoryInput,
    conn: &Connection,
) -> Result<Option<OsmElementHistory>> {
    let tags = serde_json::to_string(&input.tags)?;
    let members = input
        .members
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let edited_at = input.edited_at.format(&Rfc3339)?;

    let sql = format!(
        r#"
            INSERT INTO {table} (
                {osm_type},
                {osm_id},
                {version},
                {sequence},
                {visible},
                {tags},
                {lat},
                {lon},
                {members},
                {changeset_id},
                {uid},
                {user},
                {edited_at}
            ) VALUES (
                :osm_type,
                :osm_id,
                :version,
                :sequence,
                :visible,
                :tags,
                :lat,
                :lon,
                :members,
                :changeset_id,
                :uid,
                :user,
                :edited_at
            )
            ON CONFLICT({osm_type}, {osm_id}, {version}) DO NOTHING
            RETURNING {projection}
        "#,
        table = schema::TABLE_NAME,
        osm_type = Columns::OsmType.as_ref(),
        osm_id = Columns::OsmId.as_ref(),
        version = Columns::Version.as_ref(),
        sequence = Columns::Sequence.as_ref(),
        visible = Columns::Visible.as_ref(),
        tags = Columns::Tags.as_ref(),
        lat = Columns::Lat.as_ref(),
        lon = Columns::Lon.as_ref(),
        members = Columns::Members.as_ref(),
        changeset_id = Columns::ChangesetId.as_ref(),
        uid = Columns::Uid.as_ref(),
        user = Columns::User.as_ref(),
        edited_at = Columns::EditedAt.as_ref(),
        projection = OsmElementHistory::projection(),
    );

    conn.query_row(
        &sql,
        named_params! {
            ":osm_type": input.osm_type,
            ":osm_id": input.osm_id,
            ":version": input.version,
            ":sequence": input.sequence,
            ":visible": input.visible,
            ":tags": tags,
            ":lat": input.lat,
            ":lon": input.lon,
            ":members": members,
            ":changeset_id": input.changeset_id,
            ":uid": input.uid,
            ":user": input.user,
            ":edited_at": edited_at,
        },
        OsmElementHistory::mapper(),
    )
    .optional()
    .map_err(Into::into)
}

pub fn select_by_osm(
    osm_type: &str,
    osm_id: i64,
    conn: &Connection,
) -> Result<Vec<OsmElementHistory>> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {osm_type} = ?1 AND {osm_id} = ?2
            ORDER BY {version}
        "#,
        projection = OsmElementHistory::projection(),
        table = schema::TABLE_NAME,
        osm_type = Columns::OsmType.as_ref(),
        osm_id = Columns::OsmId.as_ref(),
        version = Columns::Version.as_ref(),
    );
    conn.prepare(&sql)?
        .query_map(params![osm_type, osm_id], OsmElementHistory::mapper())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn select_by_sequence(sequence: i64, conn: &Connection) -> Result<Vec<OsmElementHistory>> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {sequence} = ?1
            ORDER BY {osm_type}, {osm_id}, {version}
        "#,
        projection = OsmElementHistory::projection(),
        table = schema::TABLE_NAME,
        sequence = Columns::Sequence.as_ref(),
        osm_type = Columns::OsmType.as_ref(),
        osm_id = Columns::OsmId.as_ref(),
        version = Columns::Version.as_ref(),
    );
    conn.prepare(&sql)?
        .query_map(params![sequence], OsmElementHistory::mapper())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn select_latest(
    osm_type: &str,
    osm_id: i64,
    conn: &Connection,
) -> Result<Option<OsmElementHistory>> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {osm_type} = ?1 AND {osm_id} = ?2
            ORDER BY {version} DESC
            LIMIT 1
        "#,
        projection = OsmElementHistory::projection(),
        table = schema::TABLE_NAME,
        osm_type = Columns::OsmType.as_ref(),
        osm_id = Columns::OsmId.as_ref(),
        version = Columns::Version.as_ref(),
    );
    conn.query_row(&sql, params![osm_type, osm_id], OsmElementHistory::mapper())
        .optional()
        .map_err(Into::into)
}

#[cfg(test)]
mod test {
    use super::schema::OsmElementHistoryInput;
    use crate::db::main::test::conn;
    use crate::Result;
    use serde_json::{json, Map};
    use time::macros::datetime;

    fn input(osm_id: i64, version: i64) -> OsmElementHistoryInput {
        let mut tags = Map::new();
        tags.insert("currency:XBT".into(), json!("yes"));
        OsmElementHistoryInput {
            osm_type: "node".into(),
            osm_id,
            version,
            sequence: version * 10,
            visible: true,
            tags,
            lat: 1.0,
            lon: 2.0,
            members: None,
            changeset_id: Some(1),
            uid: Some(2),
            user: Some("alice".into()),
            edited_at: datetime!(2026-01-01 00:00 UTC),
        }
    }

    #[test]
    fn insert_returns_version() -> Result<()> {
        let conn = conn();
        let version = super::insert(&input(123, 1), &conn)?.unwrap();
        assert_eq!("node", version.osm_type);
        assert_eq!(123, version.osm_id);
        assert_eq!(1, version.version);
        assert_eq!(10, version.sequence);
        Ok(())
    }

    #[test]
    fn insert_is_idempotent() -> Result<()> {
        let conn = conn();
        let version = super::insert(&input(123, 1), &conn)?;
        assert!(version.is_some());
        assert_eq!(None, super::insert(&input(123, 1), &conn)?);
        assert_eq!(1, super::select_by_osm("node", 123, &conn)?.len());
        Ok(())
    }

    #[test]
    fn select_by_osm_orders_by_version() -> Result<()> {
        let conn = conn();
        super::insert(&input(123, 2), &conn)?;
        super::insert(&input(123, 1), &conn)?;
        let versions = super::select_by_osm("node", 123, &conn)?;
        assert_eq!(
            vec![1, 2],
            versions.iter().map(|it| it.version).collect::<Vec<_>>()
        );
        assert_eq!(
            2,
            super::select_latest("node", 123, &conn)?.unwrap().version
        );
        Ok(())
    }

    #[test]
    fn select_by_sequence_returns_all_elements() -> Result<()> {
        let conn = conn();
        super::insert(&input(123, 1), &conn)?;
        assert_eq!(1, super::select_by_sequence(10, &conn)?.len());
        assert!(super::select_by_sequence(99, &conn)?.is_empty());
        Ok(())
    }
}
