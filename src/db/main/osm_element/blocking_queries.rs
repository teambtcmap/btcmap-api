use super::schema::{self, Columns, OsmElement, OsmElementInput};
use crate::db::main::area_element::schema as area_element_schema;
use crate::db::main::element::schema as element_schema;
use crate::db::main::osm_element_history::schema as history_schema;
use crate::Result;
use rusqlite::{named_params, params, Connection, OptionalExtension};
use time::format_description::well_known::Rfc3339;

pub fn select_active(conn: &Connection) -> Result<Vec<OsmElement>> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {in_scope} = 1 AND {visible} = 1
            ORDER BY {id}
        "#,
        projection = OsmElement::projection(),
        table = schema::TABLE_NAME,
        in_scope = Columns::InScope.as_ref(),
        visible = Columns::Visible.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.prepare(&sql)?
        .query_map([], OsmElement::mapper())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn select_active_by_area_id(area_id: i64, conn: &Connection) -> Result<Vec<OsmElement>> {
    let sql = format!(
        r#"
            SELECT
                oe.{id},
                oe.{type},
                oe.{osm_id},
                oe.{version},
                oe.{visible},
                oe.{in_scope},
                oe.{tags},
                oe.{lat},
                oe.{lon},
                oe.{members},
                oe.{changeset_id},
                oe.{uid},
                oe.{user},
                oe.{edited_at},
                oe.{first_seen_at},
                oe.{last_seen_at},
                oe.{removed_at},
                oe.{removal_reason},
                oe.{last_sequence}
            FROM {osm_element} oe
            JOIN {element} e
              ON e.{element_osm_type} = oe.{type}
             AND e.{element_osm_id} = oe.{osm_id}
             AND e.{element_deleted_at} IS NULL
            JOIN {area_element} ae
              ON ae.{ae_element_id} = e.{element_id}
             AND ae.{ae_area_id} = ?1
             AND ae.{ae_deleted_at} IS NULL
            WHERE oe.{in_scope} = 1 AND oe.{visible} = 1
            ORDER BY oe.{id}
        "#,
        id = Columns::Id.as_ref(),
        r#type = Columns::Type.as_ref(),
        osm_id = Columns::OsmId.as_ref(),
        version = Columns::Version.as_ref(),
        visible = Columns::Visible.as_ref(),
        in_scope = Columns::InScope.as_ref(),
        tags = Columns::Tags.as_ref(),
        lat = Columns::Lat.as_ref(),
        lon = Columns::Lon.as_ref(),
        members = Columns::Members.as_ref(),
        changeset_id = Columns::ChangesetId.as_ref(),
        uid = Columns::Uid.as_ref(),
        user = Columns::User.as_ref(),
        edited_at = Columns::EditedAt.as_ref(),
        first_seen_at = Columns::FirstSeenAt.as_ref(),
        last_seen_at = Columns::LastSeenAt.as_ref(),
        removed_at = Columns::RemovedAt.as_ref(),
        removal_reason = Columns::RemovalReason.as_ref(),
        last_sequence = Columns::LastSequence.as_ref(),
        osm_element = schema::TABLE_NAME,
        element = element_schema::TABLE_NAME,
        element_id = element_schema::Columns::Id.as_ref(),
        element_osm_type = element_schema::Columns::OsmType.as_ref(),
        element_osm_id = element_schema::Columns::OsmId.as_ref(),
        element_deleted_at = element_schema::Columns::DeletedAt.as_ref(),
        area_element = area_element_schema::TABLE_NAME,
        ae_element_id = area_element_schema::Columns::ElementId.as_ref(),
        ae_area_id = area_element_schema::Columns::AreaId.as_ref(),
        ae_deleted_at = area_element_schema::Columns::DeletedAt.as_ref(),
    );
    conn.prepare(&sql)?
        .query_map(params![area_id], OsmElement::mapper())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn select_by_id(id: i64, conn: &Connection) -> Result<OsmElement> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {id} = ?1
        "#,
        projection = OsmElement::projection(),
        table = schema::TABLE_NAME,
        id = Columns::Id.as_ref(),
    );
    conn.query_row(&sql, params![id], OsmElement::mapper())
        .map_err(Into::into)
}

pub fn select_by_osm(r#type: &str, osm_id: i64, conn: &Connection) -> Result<Option<OsmElement>> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {type} = ?1 AND {osm_id} = ?2
        "#,
        projection = OsmElement::projection(),
        table = schema::TABLE_NAME,
        r#type = Columns::Type.as_ref(),
        osm_id = Columns::OsmId.as_ref(),
    );
    conn.query_row(&sql, params![r#type, osm_id], OsmElement::mapper())
        .optional()
        .map_err(Into::into)
}

/// Every known element and whether it is currently in scope. Used to build the
/// ingester's in-memory watch set on startup.
pub fn select_all_states(conn: &Connection) -> Result<Vec<(String, i64, bool)>> {
    let sql = format!(
        r#"
            SELECT {type}, {osm_id}, {in_scope}
            FROM {table}
        "#,
        table = schema::TABLE_NAME,
        r#type = Columns::Type.as_ref(),
        osm_id = Columns::OsmId.as_ref(),
        in_scope = Columns::InScope.as_ref(),
    );
    conn.prepare(&sql)?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

/// Rebuilds the current-element projection from the immutable history. Used
/// when a history-only seed has been imported and `osm_element` is empty.
pub fn rebuild_from_history(conn: &Connection) -> Result<usize> {
    let tx = conn.unchecked_transaction()?;
    tx.execute(&format!("DELETE FROM {}", schema::TABLE_NAME), [])?;

    let sql = format!(
        r#"
            WITH latest AS (
                SELECT h.*,
                       ROW_NUMBER() OVER (
                           PARTITION BY osm_type, osm_id ORDER BY version DESC
                       ) AS rn,
                       MIN(recorded_at) OVER (PARTITION BY osm_type, osm_id) AS first_seen,
                       MAX(recorded_at) OVER (PARTITION BY osm_type, osm_id) AS last_seen
                FROM {history} h
            ),
            projected AS (
                SELECT *,
                    (CASE WHEN json_extract(tags, '$.currency:XBT') = 'yes'
                           OR json_extract(tags, '$.payment:bitcoin') IN ('yes', 'only')
                          THEN 1 ELSE 0 END) AS in_scope
                FROM latest
                WHERE rn = 1
            )
            INSERT INTO {element} (
                {type},
                {osm_id},
                {version},
                {visible},
                {in_scope},
                {tags},
                {lat},
                {lon},
                {members},
                {changeset_id},
                {uid},
                {user},
                {edited_at},
                {first_seen_at},
                {last_seen_at},
                {removed_at},
                {removal_reason},
                {last_sequence}
            )
            SELECT
                osm_type,
                osm_id,
                version,
                visible,
                in_scope,
                tags,
                lat,
                lon,
                members,
                changeset_id,
                uid,
                user,
                edited_at,
                first_seen,
                last_seen,
                CASE WHEN in_scope THEN NULL ELSE edited_at END,
                CASE WHEN in_scope THEN NULL
                     WHEN visible = 0 THEN 'deleted'
                     ELSE 'untagged'
                END,
                sequence
            FROM projected
        "#,
        history = history_schema::TABLE_NAME,
        element = schema::TABLE_NAME,
        r#type = Columns::Type.as_ref(),
        osm_id = Columns::OsmId.as_ref(),
        version = Columns::Version.as_ref(),
        visible = Columns::Visible.as_ref(),
        in_scope = Columns::InScope.as_ref(),
        tags = Columns::Tags.as_ref(),
        lat = Columns::Lat.as_ref(),
        lon = Columns::Lon.as_ref(),
        members = Columns::Members.as_ref(),
        changeset_id = Columns::ChangesetId.as_ref(),
        uid = Columns::Uid.as_ref(),
        user = Columns::User.as_ref(),
        edited_at = Columns::EditedAt.as_ref(),
        first_seen_at = Columns::FirstSeenAt.as_ref(),
        last_seen_at = Columns::LastSeenAt.as_ref(),
        removed_at = Columns::RemovedAt.as_ref(),
        removal_reason = Columns::RemovalReason.as_ref(),
        last_sequence = Columns::LastSequence.as_ref(),
    );
    tx.execute(&sql, [])?;

    let count: i64 = tx.query_row(
        &format!("SELECT COUNT(*) FROM {}", schema::TABLE_NAME),
        [],
        |row| row.get(0),
    )?;
    tx.commit()?;
    Ok(count as usize)
}

/// Rebuilds the projection only when it is empty but history is not. This is
/// the history-seed bootstrap path; a normal running DB does nothing.
pub fn rebuild_if_empty(conn: &Connection) -> Result<Option<usize>> {
    let elements: i64 = conn.query_row(
        &format!("SELECT COUNT(*) FROM {}", schema::TABLE_NAME),
        [],
        |row| row.get(0),
    )?;
    if elements > 0 {
        return Ok(None);
    }

    let history: i64 = conn.query_row(
        &format!("SELECT COUNT(*) FROM {}", history_schema::TABLE_NAME),
        [],
        |row| row.get(0),
    )?;
    if history == 0 {
        return Ok(None);
    }

    Ok(Some(rebuild_from_history(conn)?))
}

/// Inserts a new element or updates an existing one. Older or duplicate
/// versions are ignored, which makes replaying overlapping diffs safe.
pub fn upsert(input: &OsmElementInput, conn: &Connection) -> Result<Option<OsmElement>> {
    let tags = serde_json::to_string(&input.tags)?;
    let members = input
        .members
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let edited_at = input.edited_at.format(&Rfc3339)?;
    let removed_at = input.removed_at.map(|it| it.format(&Rfc3339)).transpose()?;

    let sql = format!(
        r#"
            INSERT INTO {table} (
                {type},
                {osm_id},
                {version},
                {visible},
                {in_scope},
                {tags},
                {lat},
                {lon},
                {members},
                {changeset_id},
                {uid},
                {user},
                {edited_at},
                {removed_at},
                {removal_reason},
                {last_sequence}
            ) VALUES (
                :type,
                :osm_id,
                :version,
                :visible,
                :in_scope,
                :tags,
                :lat,
                :lon,
                :members,
                :changeset_id,
                :uid,
                :user,
                :edited_at,
                :removed_at,
                :removal_reason,
                :last_sequence
            )
            ON CONFLICT({type}, {osm_id}) DO UPDATE SET
                {version} = excluded.{version},
                {visible} = excluded.{visible},
                {in_scope} = excluded.{in_scope},
                {tags} = excluded.{tags},
                {lat} = excluded.{lat},
                {lon} = excluded.{lon},
                {members} = excluded.{members},
                {changeset_id} = excluded.{changeset_id},
                {uid} = excluded.{uid},
                {user} = excluded.{user},
                {edited_at} = excluded.{edited_at},
                {removed_at} = excluded.{removed_at},
                {removal_reason} = excluded.{removal_reason},
                {last_seen_at} = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
                {last_sequence} = excluded.{last_sequence}
            WHERE excluded.{version} > {table}.{version}
            RETURNING {projection}
        "#,
        table = schema::TABLE_NAME,
        r#type = Columns::Type.as_ref(),
        osm_id = Columns::OsmId.as_ref(),
        version = Columns::Version.as_ref(),
        visible = Columns::Visible.as_ref(),
        in_scope = Columns::InScope.as_ref(),
        tags = Columns::Tags.as_ref(),
        lat = Columns::Lat.as_ref(),
        lon = Columns::Lon.as_ref(),
        members = Columns::Members.as_ref(),
        changeset_id = Columns::ChangesetId.as_ref(),
        uid = Columns::Uid.as_ref(),
        user = Columns::User.as_ref(),
        edited_at = Columns::EditedAt.as_ref(),
        removed_at = Columns::RemovedAt.as_ref(),
        removal_reason = Columns::RemovalReason.as_ref(),
        last_seen_at = Columns::LastSeenAt.as_ref(),
        last_sequence = Columns::LastSequence.as_ref(),
        projection = OsmElement::projection(),
    );

    conn.query_row(
        &sql,
        named_params! {
            ":type": input.r#type,
            ":osm_id": input.osm_id,
            ":version": input.version,
            ":visible": input.visible,
            ":in_scope": input.in_scope,
            ":tags": tags,
            ":lat": input.lat,
            ":lon": input.lon,
            ":members": members,
            ":changeset_id": input.changeset_id,
            ":uid": input.uid,
            ":user": input.user,
            ":edited_at": edited_at,
            ":removed_at": removed_at,
            ":removal_reason": input.removal_reason,
            ":last_sequence": input.last_sequence,
        },
        OsmElement::mapper(),
    )
    .optional()
    .map_err(Into::into)
}

#[cfg(test)]
mod test {
    use super::schema::OsmElementInput;
    use crate::db::main::test::conn;
    use crate::Result;
    use serde_json::{json, Map};
    use time::macros::datetime;
    use time::OffsetDateTime;

    fn input(version: i64) -> OsmElementInput {
        let mut tags = Map::new();
        tags.insert("currency:XBT".into(), json!("yes"));
        OsmElementInput {
            r#type: "node".into(),
            osm_id: 123,
            version,
            visible: true,
            in_scope: true,
            tags,
            lat: 1.5,
            lon: 2.5,
            members: None,
            changeset_id: Some(10),
            uid: Some(20),
            user: Some("alice".into()),
            edited_at: datetime!(2026-01-01 00:00 UTC),
            removed_at: None,
            removal_reason: None,
            last_sequence: 100,
        }
    }

    #[test]
    fn upsert_inserts_element() -> Result<()> {
        let conn = conn();
        let element = super::upsert(&input(1), &conn)?.unwrap();
        assert_eq!("node", element.r#type);
        assert_eq!(123, element.osm_id);
        assert_eq!(1, element.version);
        assert!(element.visible);
        assert!(element.in_scope);
        assert_eq!("yes", element.tag("currency:XBT"));
        assert_eq!(1.5, element.lat);
        assert_eq!(2.5, element.lon);
        assert_eq!(Some(element), super::select_by_osm("node", 123, &conn)?);
        Ok(())
    }

    #[test]
    fn upsert_updates_newer_version() -> Result<()> {
        let conn = conn();
        let first = super::upsert(&input(1), &conn)?.unwrap();
        let mut newer = input(2);
        newer.lat = 3.5;
        let second = super::upsert(&newer, &conn)?.unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(2, second.version);
        assert_eq!(3.5, second.lat);
        Ok(())
    }

    #[test]
    fn upsert_ignores_older_and_duplicate_versions() -> Result<()> {
        let conn = conn();
        let element = super::upsert(&input(2), &conn)?.unwrap();
        assert_eq!(None, super::upsert(&input(1), &conn)?);
        assert_eq!(None, super::upsert(&input(2), &conn)?);
        assert_eq!(element, super::select_by_osm("node", 123, &conn)?.unwrap());
        Ok(())
    }

    #[test]
    fn removed_elements_keep_their_row() -> Result<()> {
        let conn = conn();
        let mut seen = input(1);
        seen.in_scope = false;
        seen.removed_at = Some(datetime!(2026-01-02 00:00 UTC));
        seen.removal_reason = Some("untagged".into());
        let element = super::upsert(&seen, &conn)?.unwrap();
        assert!(!element.in_scope);
        assert_eq!(Some("untagged"), element.removal_reason.as_deref());
        assert!(super::select_by_osm("node", 123, &conn)?.is_some());
        Ok(())
    }

    #[test]
    fn select_active_filters_scope_and_visibility() -> Result<()> {
        let conn = conn();
        super::upsert(&input(1), &conn)?;

        let mut removed = input(1);
        removed.osm_id = 456;
        removed.in_scope = false;
        removed.removal_reason = Some("untagged".into());
        super::upsert(&removed, &conn)?;

        let mut invisible = input(1);
        invisible.osm_id = 789;
        invisible.visible = false;
        super::upsert(&invisible, &conn)?;

        let active = super::select_active(&conn)?;
        assert_eq!(
            vec![123],
            active.iter().map(|it| it.osm_id).collect::<Vec<_>>()
        );
        Ok(())
    }

    #[test]
    fn select_active_by_area_id_joins_area_elements() -> Result<()> {
        use crate::db::main::area::schema::Area;
        use crate::service::overpass::OverpassElement;

        let conn = conn();
        let area_1 = crate::db::main::area::blocking_queries::insert(Area::mock_tags(), &conn)?;
        let mut area_2_tags = Area::mock_tags();
        area_2_tags.insert("url_alias".into(), json!("test-2"));
        let area_2 = crate::db::main::area::blocking_queries::insert(area_2_tags, &conn)?;

        let area_1_active = crate::db::main::element::blocking_queries::insert(
            &OverpassElement::mock_with_tags(1, &[("currency:XBT", "yes")]),
            &conn,
        )?;
        let area_1_dropped_link = crate::db::main::element::blocking_queries::insert(
            &OverpassElement::mock_with_tags(2, &[("currency:XBT", "yes")]),
            &conn,
        )?;
        let area_1_deleted_element = crate::db::main::element::blocking_queries::insert(
            &OverpassElement::mock_with_tags(3, &[("currency:XBT", "yes")]),
            &conn,
        )?;
        let area_2_element = crate::db::main::element::blocking_queries::insert(
            &OverpassElement::mock_with_tags(4, &[("currency:XBT", "yes")]),
            &conn,
        )?;
        let unlinked_element = crate::db::main::element::blocking_queries::insert(
            &OverpassElement::mock_with_tags(5, &[("currency:XBT", "yes")]),
            &conn,
        )?;

        for osm_id in 1..=5 {
            let mut element = input(1);
            element.osm_id = osm_id;
            super::upsert(&element, &conn)?;
        }

        let ae_active = crate::db::main::area_element::blocking_queries::insert(
            area_1.id,
            area_1_active.id,
            &conn,
        )?;
        let ae_dropped = crate::db::main::area_element::blocking_queries::insert(
            area_1.id,
            area_1_dropped_link.id,
            &conn,
        )?;
        let _ae_deleted_element = crate::db::main::area_element::blocking_queries::insert(
            area_1.id,
            area_1_deleted_element.id,
            &conn,
        )?;
        let _ae_other_area = crate::db::main::area_element::blocking_queries::insert(
            area_2.id,
            area_2_element.id,
            &conn,
        )?;

        crate::db::main::area_element::blocking_queries::set_deleted_at(
            ae_dropped.id,
            Some(&OffsetDateTime::now_utc()),
            &conn,
        )?;
        crate::db::main::element::blocking_queries::set_deleted_at(
            area_1_deleted_element.id,
            Some(OffsetDateTime::now_utc()),
            &conn,
        )?;

        let results = super::select_active_by_area_id(area_1.id, &conn)?;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].osm_id, 1);

        let results = super::select_active_by_area_id(area_2.id, &conn)?;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].osm_id, 4);

        assert!(super::select_active_by_area_id(99, &conn)?.is_empty());
        assert!(ae_active.deleted_at.is_none());
        assert!(
            crate::db::main::area_element::blocking_queries::select_by_element_id(
                unlinked_element.id,
                true,
                &conn,
            )?
            .is_empty()
        );
        Ok(())
    }

    #[test]
    fn select_all_states_returns_scope_flag() -> Result<()> {
        let conn = conn();
        super::upsert(&input(1), &conn)?;
        let mut removed = input(1);
        removed.osm_id = 456;
        removed.in_scope = false;
        removed.removal_reason = Some("untagged".into());
        super::upsert(&removed, &conn)?;

        let mut states = super::select_all_states(&conn)?;
        states.sort_by_key(|it| it.1);
        assert_eq!(
            vec![
                ("node".to_string(), 123, true),
                ("node".to_string(), 456, false),
            ],
            states
        );
        Ok(())
    }

    #[test]
    fn rebuild_from_history_creates_projection() -> Result<()> {
        use crate::db::main::osm_element_history;
        use crate::db::main::osm_element_history::schema::OsmElementHistoryInput;

        let conn = conn();

        let mut tags = Map::new();
        tags.insert("currency:XBT".into(), json!("yes"));
        let mut version = OsmElementHistoryInput {
            osm_type: "node".into(),
            osm_id: 10,
            version: 1,
            sequence: 1,
            visible: true,
            tags,
            lat: 1.0,
            lon: 2.0,
            members: None,
            changeset_id: Some(1),
            uid: Some(2),
            user: Some("alice".into()),
            edited_at: datetime!(2026-01-01 00:00 UTC),
        };
        osm_element_history::blocking_queries::insert(&version, &conn)?;

        version.version = 2;
        version.sequence = 2;
        version.tags.insert("currency:XBT".into(), json!("no"));
        osm_element_history::blocking_queries::insert(&version, &conn)?;

        let rebuilt = super::rebuild_if_empty(&conn)?.unwrap();
        assert_eq!(1, rebuilt);

        let element = super::select_by_osm("node", 10, &conn)?.unwrap();
        assert_eq!(2, element.version);
        assert!(!element.in_scope);
        assert_eq!(Some("untagged"), element.removal_reason.as_deref());
        assert_eq!(Some(version.edited_at), element.removed_at);
        Ok(())
    }

    #[test]
    fn rebuild_treats_currency_xbt_only_as_out_of_scope() -> Result<()> {
        use crate::db::main::osm_element_history;
        use crate::db::main::osm_element_history::schema::OsmElementHistoryInput;

        let conn = conn();

        let mut tags = Map::new();
        tags.insert("currency:XBT".into(), json!("only"));
        let version = OsmElementHistoryInput {
            osm_type: "node".into(),
            osm_id: 11,
            version: 1,
            sequence: 1,
            visible: true,
            tags,
            lat: 1.0,
            lon: 2.0,
            members: None,
            changeset_id: Some(1),
            uid: Some(2),
            user: Some("alice".into()),
            edited_at: datetime!(2026-01-01 00:00 UTC),
        };
        osm_element_history::blocking_queries::insert(&version, &conn)?;

        let rebuilt = super::rebuild_if_empty(&conn)?.unwrap();
        assert_eq!(1, rebuilt);

        let element = super::select_by_osm("node", 11, &conn)?.unwrap();
        assert!(!element.in_scope);
        assert_eq!(Some("untagged"), element.removal_reason.as_deref());
        assert_eq!(Some(version.edited_at), element.removed_at);
        Ok(())
    }
}
