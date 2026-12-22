use super::schema::{self, Columns, OsmElementHistory, OsmElementHistoryInput};
use crate::db::main::area_element::schema as area_element_schema;
use crate::db::main::element::schema as element_schema;
use crate::db::main::osm_element::schema as osm_element_schema;
use crate::db::main::user::schema as user_schema;
use crate::Result;
use rusqlite::{named_params, params, Connection, OptionalExtension};
use serde_json::{Map, Value};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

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

#[derive(Clone, Debug, PartialEq)]
pub struct HistorySnapshot {
    pub visible: bool,
    pub tags: Map<String, Value>,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActivityHistoryRow {
    pub place_id: i64,
    pub place_name: Option<String>,
    pub user_id: Option<i64>,
    pub history: OsmElementHistory,
    pub previous: Option<HistorySnapshot>,
}

enum ActivityScope {
    Area(i64),
    Place(i64),
}

/// Returns recent OSM history versions for all active places linked to an
/// area. The place -> OSM element mapping goes through `area_element` and
/// `element`, then `osm_element` is used as the archive identity, and the
/// previous version is joined in so callers can describe exact tag changes.
pub fn select_area_activity(
    area_id: i64,
    since: OffsetDateTime,
    limit: i64,
    conn: &Connection,
) -> Result<Vec<ActivityHistoryRow>> {
    select_activity(ActivityScope::Area(area_id), since, limit, conn)
}

/// Returns recent OSM history versions for a single active place. The place is
/// mapped to `osm_element` as its archive identity, and the previous version
/// is joined in so callers can describe exact tag changes.
pub fn select_place_history(
    place_id: i64,
    since: OffsetDateTime,
    limit: i64,
    conn: &Connection,
) -> Result<Vec<ActivityHistoryRow>> {
    select_activity(ActivityScope::Place(place_id), since, limit, conn)
}

fn select_activity(
    scope: ActivityScope,
    since: OffsetDateTime,
    limit: i64,
    conn: &Connection,
) -> Result<Vec<ActivityHistoryRow>> {
    let (scope_id, from_clause, scope_filter) = match scope {
        ActivityScope::Area(area_id) => (
            area_id,
            format!(
                r#"{area_element} ae
            JOIN {element} e
              ON e.{element_id} = ae.{ae_element_id}
             AND e.{element_deleted_at} IS NULL"#,
                area_element = area_element_schema::TABLE_NAME,
                element = element_schema::TABLE_NAME,
                element_id = element_schema::Columns::Id.as_ref(),
                ae_element_id = area_element_schema::Columns::ElementId.as_ref(),
                element_deleted_at = element_schema::Columns::DeletedAt.as_ref(),
            ),
            format!(
                r#"ae.{ae_area_id} = ?1
              AND ae.{ae_deleted_at} IS NULL"#,
                ae_area_id = area_element_schema::Columns::AreaId.as_ref(),
                ae_deleted_at = area_element_schema::Columns::DeletedAt.as_ref(),
            ),
        ),
        ActivityScope::Place(place_id) => (
            place_id,
            format!("{element} e", element = element_schema::TABLE_NAME),
            format!(
                r#"e.{element_id} = ?1
              AND e.{element_deleted_at} IS NULL"#,
                element_id = element_schema::Columns::Id.as_ref(),
                element_deleted_at = element_schema::Columns::DeletedAt.as_ref(),
            ),
        ),
    };

    let sql = format!(
        r#"
            SELECT
                h.{id},
                h.{osm_type},
                h.{osm_id},
                h.{version},
                h.{sequence},
                h.{visible},
                h.{tags},
                h.{lat},
                h.{lon},
                h.{members},
                h.{changeset_id},
                h.{uid},
                h.{user},
                h.{edited_at},
                h.{recorded_at},
                e.{element_id} AS place_id,
                COALESCE(
                    json_extract(h.{tags}, '$.name'),
                    json_extract(e.{overpass_data}, '$.tags.name')
                ) AS place_name,
                p.{tags} AS prev_tags,
                p.{visible} AS prev_visible,
                p.{lat} AS prev_lat,
                p.{lon} AS prev_lon,
                u.{user_id} AS user_id
            FROM {from_clause}
            JOIN {osm_element} oe
              ON oe.{oe_type} = e.{element_osm_type}
             AND oe.{oe_osm_id} = e.{element_osm_id}
            JOIN {history} h
              ON h.{osm_type} = oe.{oe_type}
             AND h.{osm_id} = oe.{oe_osm_id}
            LEFT JOIN {history} p
              ON p.{osm_type} = h.{osm_type}
             AND p.{osm_id} = h.{osm_id}
             AND p.{version} = (
                 SELECT MAX(p2.{version})
                 FROM {history} p2
                 WHERE p2.{osm_type} = h.{osm_type}
                   AND p2.{osm_id} = h.{osm_id}
                   AND p2.{version} < h.{version}
             )
            LEFT JOIN {user_table} u
              ON u.{user_osm_id} = h.{uid}
            WHERE {scope_filter}
              AND julianday(h.{edited_at}) >= julianday(?2)
            ORDER BY julianday(h.{edited_at}) DESC, h.{id} DESC
            LIMIT ?3
        "#,
        from_clause = from_clause,
        scope_filter = scope_filter,
        id = Columns::Id.as_ref(),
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
        recorded_at = Columns::RecordedAt.as_ref(),
        element_id = element_schema::Columns::Id.as_ref(),
        element_osm_type = element_schema::Columns::OsmType.as_ref(),
        element_osm_id = element_schema::Columns::OsmId.as_ref(),
        overpass_data = element_schema::Columns::OverpassData.as_ref(),
        osm_element = osm_element_schema::TABLE_NAME,
        oe_type = osm_element_schema::Columns::Type.as_ref(),
        oe_osm_id = osm_element_schema::Columns::OsmId.as_ref(),
        history = schema::TABLE_NAME,
        user_table = user_schema::TABLE_NAME,
        user_id = user_schema::Columns::Id.as_ref(),
        user_osm_id = user_schema::Columns::OsmId.as_ref(),
    );

    conn.prepare(&sql)?
        .query_map(params![scope_id, since.format(&Rfc3339)?, limit], |row| {
            let history = (OsmElementHistory::mapper())(row)?;
            let place_id: i64 = row.get("place_id")?;
            let place_name: Option<String> = row.get("place_name")?;
            let user_id: Option<i64> = row.get("user_id")?;

            let prev_tags: Option<String> = row.get("prev_tags")?;
            let prev_tags: Option<Map<String, Value>> = prev_tags
                .map(|it| serde_json::from_str(&it))
                .transpose()
                .map_err(|err| {
                    rusqlite::Error::FromSqlConversionFailure(
                        16,
                        rusqlite::types::Type::Text,
                        Box::new(err),
                    )
                })?;
            let prev_visible: Option<bool> = row.get("prev_visible")?;
            let prev_lat: Option<f64> = row.get("prev_lat")?;
            let prev_lon: Option<f64> = row.get("prev_lon")?;

            let previous = match (prev_visible, prev_tags, prev_lat, prev_lon) {
                (Some(visible), Some(tags), Some(lat), Some(lon)) => Some(HistorySnapshot {
                    visible,
                    tags,
                    lat,
                    lon,
                }),
                _ => None,
            };

            Ok(ActivityHistoryRow {
                place_id,
                place_name,
                user_id,
                history,
                previous,
            })
        })?
        .collect::<Result<Vec<_>, _>>()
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
