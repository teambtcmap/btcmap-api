use super::schema::{self, Columns, OriginSubmissionCounts, PlaceSubmission, RevocationAction};
use crate::Result;
use geojson::JsonObject;
use rusqlite::{named_params, params, Connection, OptionalExtension};
use serde_json::{Map, Value};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

pub struct InsertArgs {
    pub origin: String,
    pub external_id: String,
    pub lat: f64,
    pub lon: f64,
    pub category: String,
    pub name: String,
    pub extra_fields: Map<String, Value>,
    pub submitted_by: Option<i64>,
}

pub struct UpdateArgs {
    pub lat: f64,
    pub lon: f64,
    pub category: String,
    pub name: String,
    pub extra_fields: Map<String, Value>,
    pub ticket_url: Option<String>,
    pub revoked: bool,
    pub revocation_processed: bool,
    pub osm_id: Option<String>,
    pub closed_at: Option<OffsetDateTime>,
    pub deleted_at: Option<OffsetDateTime>,
}

pub fn insert(args: &InsertArgs, conn: &Connection) -> Result<PlaceSubmission> {
    let sql = format!(
        r#"
            INSERT INTO {table} ({origin}, {external_id}, {lat}, {lon}, {category}, {name}, {extra_fields}, {submitted_by})
            VALUES (:origin, :external_id, :lat, :lon, :category, :name, json(:extra_fields), :submitted_by)
            RETURNING {projection}
        "#,
        table = schema::TABLE_NAME,
        origin = Columns::Origin.as_ref(),
        external_id = Columns::ExternalId.as_ref(),
        lat = Columns::Lat.as_ref(),
        lon = Columns::Lon.as_ref(),
        category = Columns::Category.as_ref(),
        name = Columns::Name.as_ref(),
        extra_fields = Columns::ExtraFields.as_ref(),
        submitted_by = Columns::SubmittedBy.as_ref(),
        projection = PlaceSubmission::projection(),
    );
    conn.query_row(
        &sql,
        named_params! {
            ":origin": &args.origin,
            ":external_id": &args.external_id,
            ":lat": args.lat,
            ":lon": args.lon,
            ":category": &args.category,
            ":name": &args.name,
            ":extra_fields": serde_json::to_string(&args.extra_fields)?,
            ":submitted_by": args.submitted_by,

        },
        PlaceSubmission::mapper(),
    )
    .map_err(Into::into)
}

pub fn update(id: i64, args: &UpdateArgs, conn: &Connection) -> Result<PlaceSubmission> {
    let sql = format!(
        r#"
            UPDATE {table}
            SET {lat} = :lat,
                {lon} = :lon,
                {category} = :category,
                {name} = :name,
                {extra_fields} = json(:extra_fields),
                {ticket_url} = :ticket_url,
                {revoked} = :revoked,
                {revocation_action} = CASE WHEN :revoked = 0 THEN NULL ELSE {revocation_action} END,
                {revocation_processed} = :revocation_processed,
                {osm_id} = :osm_id,
                {closed_at} = :closed_at,
                {deleted_at} = :deleted_at
            WHERE {id} = :id
            RETURNING {projection}
        "#,
        table = schema::TABLE_NAME,
        lat = Columns::Lat.as_ref(),
        lon = Columns::Lon.as_ref(),
        category = Columns::Category.as_ref(),
        name = Columns::Name.as_ref(),
        extra_fields = Columns::ExtraFields.as_ref(),
        ticket_url = Columns::TicketUrl.as_ref(),
        revoked = Columns::Revoked.as_ref(),
        revocation_action = Columns::RevocationAction.as_ref(),
        revocation_processed = Columns::RevocationProcessed.as_ref(),
        osm_id = Columns::OsmId.as_ref(),
        closed_at = Columns::ClosedAt.as_ref(),
        deleted_at = Columns::DeletedAt.as_ref(),
        id = Columns::Id.as_ref(),
        projection = PlaceSubmission::projection(),
    );
    let closed_at = args.closed_at.map(|it| it.format(&Rfc3339)).transpose()?;
    let deleted_at = args.deleted_at.map(|it| it.format(&Rfc3339)).transpose()?;
    // A submission that is no longer revoked has no Gitea workflow in flight;
    // its processed flag is meaningless without a revocation.
    let revocation_processed = args.revoked && args.revocation_processed;
    conn.query_row(
        &sql,
        named_params! {
            ":id": id,
            ":lat": args.lat,
            ":lon": args.lon,
            ":category": &args.category,
            ":name": &args.name,
            ":extra_fields": serde_json::to_string(&args.extra_fields)?,
            ":ticket_url": &args.ticket_url,
            ":revoked": args.revoked,
            ":revocation_processed": revocation_processed,
            ":osm_id": &args.osm_id,
            ":closed_at": closed_at,
            ":deleted_at": deleted_at,
        },
        PlaceSubmission::mapper(),
    )
    .map_err(Into::into)
}

pub fn select_open_and_not_revoked(conn: &Connection) -> Result<Vec<PlaceSubmission>> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {closed_at} IS NULL AND {revoked} = 0
            ORDER BY {updated_at} DESC, {id} DESC
        "#,
        projection = PlaceSubmission::projection(),
        table = schema::TABLE_NAME,
        closed_at = Columns::ClosedAt.as_ref(),
        revoked = Columns::Revoked.as_ref(),
        updated_at = Columns::UpdatedAt.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.prepare(&sql)?
        .query_map(params![], PlaceSubmission::mapper())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn select_revoked_with_ticket_url(conn: &Connection) -> Result<Vec<PlaceSubmission>> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {revoked} = 1
                AND {ticket_url} IS NOT NULL
                AND {revocation_processed} = 0
            ORDER BY {updated_at} DESC, {id} DESC
        "#,
        projection = PlaceSubmission::projection(),
        table = schema::TABLE_NAME,
        revoked = Columns::Revoked.as_ref(),
        ticket_url = Columns::TicketUrl.as_ref(),
        revocation_processed = Columns::RevocationProcessed.as_ref(),
        updated_at = Columns::UpdatedAt.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.prepare(&sql)?
        .query_map(params![], PlaceSubmission::mapper())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn select_all(
    origin: Option<&str>,
    created_since: Option<OffsetDateTime>,
    revoked: Option<bool>,
    conn: &Connection,
) -> Result<Vec<PlaceSubmission>> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE (?1 IS NULL OR {origin} = ?1)
              AND (?2 IS NULL OR julianday({created_at}) >= julianday(?2))
              AND (?3 IS NULL OR {revoked} = ?3)
            ORDER BY {updated_at} DESC, {id} DESC
        "#,
        projection = PlaceSubmission::projection(),
        table = schema::TABLE_NAME,
        origin = Columns::Origin.as_ref(),
        created_at = Columns::CreatedAt.as_ref(),
        revoked = Columns::Revoked.as_ref(),
        updated_at = Columns::UpdatedAt.as_ref(),
        id = Columns::Id.as_ref(),
    );
    let created_since = created_since.map(|it| it.format(&Rfc3339)).transpose()?;
    conn.prepare(&sql)?
        .query_map(
            params![origin, created_since, revoked],
            PlaceSubmission::mapper(),
        )?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn select_by_submitted_by(
    submitted_by: i64,
    conn: &Connection,
) -> Result<Vec<PlaceSubmission>> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {submitted_by} = ?1 AND {deleted_at} IS NULL
            ORDER BY {updated_at} DESC, {id} DESC
        "#,
        projection = PlaceSubmission::projection(),
        table = schema::TABLE_NAME,
        submitted_by = Columns::SubmittedBy.as_ref(),
        deleted_at = Columns::DeletedAt.as_ref(),
        updated_at = Columns::UpdatedAt.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.prepare(&sql)?
        .query_map(params![submitted_by], PlaceSubmission::mapper())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn select_origin_counts_since(
    since: OffsetDateTime,
    conn: &Connection,
) -> Result<Vec<OriginSubmissionCounts>> {
    let sql = format!(
        r#"
            SELECT
                {origin} AS origin,
                COUNT(*) AS total,
                SUM(CASE WHEN {closed_at} IS NULL AND {revoked} = 0 THEN 1 ELSE 0 END) AS pending,
                SUM(CASE WHEN {revoked} = 1 THEN 1 ELSE 0 END) AS revoked
            FROM {table}
            WHERE {created_at} >= ?1
            GROUP BY {origin}
            ORDER BY {origin}
        "#,
        table = schema::TABLE_NAME,
        origin = Columns::Origin.as_ref(),
        closed_at = Columns::ClosedAt.as_ref(),
        revoked = Columns::Revoked.as_ref(),
        created_at = Columns::CreatedAt.as_ref(),
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![since.format(&Rfc3339)?], |row| {
        Ok(OriginSubmissionCounts {
            origin: row.get("origin")?,
            total: row.get("total")?,
            pending: row.get("pending")?,
            revoked: row.get("revoked")?,
        })
    })?;
    let mut res = vec![];
    for row in rows {
        res.push(row?);
    }
    Ok(res)
}

pub fn select_by_id(id: i64, conn: &Connection) -> Result<PlaceSubmission> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {id} = ?1
        "#,
        projection = PlaceSubmission::projection(),
        table = schema::TABLE_NAME,
        id = Columns::Id.as_ref(),
    );
    conn.query_row(&sql, params![id], PlaceSubmission::mapper())
        .map_err(Into::into)
}

pub fn select_by_origin_and_external_id(
    origin: &str,
    external_id: &str,
    conn: &Connection,
) -> Result<Option<PlaceSubmission>> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {origin} = ?1 AND {external_id} = ?2
        "#,
        projection = PlaceSubmission::projection(),
        table = schema::TABLE_NAME,
        origin = Columns::Origin.as_ref(),
        external_id = Columns::ExternalId.as_ref(),
    );
    conn.query_row(
        &sql,
        params![origin, external_id],
        PlaceSubmission::mapper(),
    )
    .optional()
    .map_err(Into::into)
}

pub fn set_fields(
    id: i64,
    lat: f64,
    lon: f64,
    category: &str,
    name: &str,
    extra_fields: JsonObject,
    conn: &Connection,
) -> Result<PlaceSubmission> {
    let sql = format!(
        r#"
            UPDATE {table}
            SET {lat} = :lat, {lon} = :lon, {category} = :category, {name} = :name, {extra_fields} = json(:extra_fields)
            WHERE {id} = :id
        "#,
        table = schema::TABLE_NAME,
        lat = Columns::Lat.as_ref(),
        lon = Columns::Lon.as_ref(),
        category = Columns::Category.as_ref(),
        name = Columns::Name.as_ref(),
        extra_fields = Columns::ExtraFields.as_ref(),
        id = Columns::Id.as_ref(),
    );
    let _rows = conn.execute(
        &sql,
        named_params! {
            ":id": id,
            ":lat": lat,
            ":lon": lon,
            ":category": category,
            ":name": name,
            ":extra_fields": Value::Object(extra_fields),
        },
    )?;
    select_by_id(id, conn)
}

pub fn set_revoked(id: i64, revoked: bool, conn: &Connection) -> Result<PlaceSubmission> {
    // Un-revoking ends any Gitea workflow in flight: clear the recorded decision
    // and completion marker so a later revocation is processed from scratch
    // instead of inheriting state from the previous one.
    let sql = if revoked {
        format!(
            r#"
                UPDATE {table}
                SET {revoked} = 1
                WHERE {id} = ?1
            "#,
            table = schema::TABLE_NAME,
            revoked = Columns::Revoked.as_ref(),
            id = Columns::Id.as_ref(),
        )
    } else {
        format!(
            r#"
                UPDATE {table}
                SET {revoked} = 0,
                    {revocation_action} = NULL,
                    {revocation_processed} = 0
                WHERE {id} = ?1
            "#,
            table = schema::TABLE_NAME,
            revoked = Columns::Revoked.as_ref(),
            revocation_action = Columns::RevocationAction.as_ref(),
            revocation_processed = Columns::RevocationProcessed.as_ref(),
            id = Columns::Id.as_ref(),
        )
    };
    conn.execute(&sql, params![id])?;
    select_by_id(id, conn)
}

pub fn set_ticket_url(id: i64, ticket_url: String, conn: &Connection) -> Result<PlaceSubmission> {
    let sql = format!(
        r#"
            UPDATE {table}
            SET {ticket_url} = ?2
            WHERE {id} = ?1
        "#,
        table = schema::TABLE_NAME,
        ticket_url = Columns::TicketUrl.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.execute(&sql, params![id, ticket_url])?;
    select_by_id(id, conn)
}

pub fn set_revocation_action(
    id: i64,
    action: RevocationAction,
    conn: &Connection,
) -> Result<PlaceSubmission> {
    let sql = format!(
        r#"
            UPDATE {table}
            SET {revocation_action} = ?2
            WHERE {id} = ?1
        "#,
        table = schema::TABLE_NAME,
        revocation_action = Columns::RevocationAction.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.execute(&sql, params![id, action])?;
    select_by_id(id, conn)
}

pub fn set_revocation_processed(
    id: i64,
    processed: bool,
    conn: &Connection,
) -> Result<PlaceSubmission> {
    let sql = format!(
        r#"
            UPDATE {table}
            SET {revocation_processed} = ?2
            WHERE {id} = ?1
        "#,
        table = schema::TABLE_NAME,
        revocation_processed = Columns::RevocationProcessed.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.execute(&sql, params![id, processed])?;
    select_by_id(id, conn)
}

#[cfg(test)]
pub fn set_created_at(
    id: i64,
    created_at: time::OffsetDateTime,
    conn: &Connection,
) -> Result<PlaceSubmission> {
    let sql = format!(
        r#"
            UPDATE {table}
            SET {created_at} = ?2
            WHERE {id} = ?1
        "#,
        table = schema::TABLE_NAME,
        created_at = Columns::CreatedAt.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.execute(&sql, params![id, created_at.format(&Rfc3339)?])?;
    select_by_id(id, conn)
}

#[cfg(test)]
pub fn set_deleted_at(
    id: i64,
    deleted_at: Option<time::OffsetDateTime>,
    conn: &Connection,
) -> Result<PlaceSubmission> {
    let sql = format!(
        r#"
            UPDATE {table}
            SET {deleted_at} = ?2
            WHERE {id} = ?1
        "#,
        table = schema::TABLE_NAME,
        deleted_at = Columns::DeletedAt.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.execute(
        &sql,
        params![id, deleted_at.map(|it| it.format(&Rfc3339)).transpose()?],
    )?;
    select_by_id(id, conn)
}

#[cfg(test)]
pub fn set_updated_at(
    id: i64,
    updated_at: time::OffsetDateTime,
    conn: &Connection,
) -> Result<PlaceSubmission> {
    let sql = format!(
        r#"
            UPDATE {table}
            SET {updated_at} = ?2
            WHERE {id} = ?1
        "#,
        table = schema::TABLE_NAME,
        updated_at = Columns::UpdatedAt.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.execute(
        &sql,
        params![
            id,
            updated_at
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap()
        ],
    )?;
    select_by_id(id, conn)
}

pub fn set_closed_at(
    id: i64,
    closed_at: Option<OffsetDateTime>,
    conn: &Connection,
) -> Result<PlaceSubmission> {
    match closed_at {
        Some(closed_at) => {
            let sql = format!(
                r#"
                    UPDATE {table}
                    SET {closed_at} = ?2
                    WHERE {id} = ?1
                "#,
                table = schema::TABLE_NAME,
                closed_at = Columns::ClosedAt.as_ref(),
                id = Columns::Id.as_ref(),
            );
            conn.execute(&sql, params![id, closed_at.format(&Rfc3339)?,])?;
        }
        None => {
            let sql = format!(
                r#"
                    UPDATE {table}
                    SET {closed_at} = NULL
                    WHERE {id} = ?1
                "#,
                table = schema::TABLE_NAME,
                closed_at = Columns::ClosedAt.as_ref(),
                id = Columns::Id.as_ref(),
            );
            conn.execute(&sql, params![id])?;
        }
    };
    select_by_id(id, conn)
}

#[cfg(test)]
mod test {
    use crate::db::main::place_submission::blocking_queries::InsertArgs;
    use crate::db::main::place_submission::schema::RevocationAction;
    use crate::db::main::test::conn;
    use crate::Result;
    use geojson::JsonObject;
    use rusqlite::Connection;
    use serde_json::Map;
    use time::macros::datetime;
    use time::OffsetDateTime;

    #[test]
    fn insert() -> Result<()> {
        let conn = conn();

        let origin = "acme";
        let external_id = "15";
        let lat = 1.23;
        let lon = 4.56;
        let category = "cafe";
        let name = "Satoshi Cafe";
        let extra_fields = Map::new();

        let args = InsertArgs {
            origin: origin.to_string(),
            external_id: external_id.to_string(),
            lat,
            lon,
            category: category.to_string(),
            name: name.to_string(),
            extra_fields: extra_fields.clone(),
            submitted_by: None,
        };
        let element = super::insert(&args, &conn)?;

        assert_eq!(extra_fields, element.extra_fields);

        let element = super::select_by_id(1, &conn)?;

        assert_eq!(origin, element.origin);
        assert_eq!(external_id, element.external_id);
        assert_eq!(lat, element.lat);
        assert_eq!(lon, element.lon);
        assert_eq!(category, element.category);
        assert_eq!(name, element.name);
        assert_eq!(extra_fields, element.extra_fields);

        Ok(())
    }

    #[test]
    fn select_by_id() -> Result<()> {
        let conn = conn();

        let origin = "acme";
        let external_id = "15";
        let lat = 1.23;
        let lon = 4.56;
        let category = "cafe";
        let name = "Satoshi Cafe";
        let extra_fields = Map::new();

        let args = InsertArgs {
            origin: origin.to_string(),
            external_id: external_id.to_string(),
            lat,
            lon,
            category: category.to_string(),
            name: name.to_string(),
            extra_fields: extra_fields.clone(),
            submitted_by: None,
        };
        let submission = super::insert(&args, &conn)?;

        assert_eq!(
            Some(submission),
            super::select_by_origin_and_external_id(origin, external_id, &conn)?
        );
        assert_eq!(
            None,
            super::select_by_origin_and_external_id(external_id, origin, &conn)?
        );

        Ok(())
    }

    #[test]
    fn set_fields() -> Result<()> {
        let conn = conn();

        let origin = "acme";
        let external_id = "15";
        let lat = 1.23;
        let lon = 4.56;
        let category = "cafe";
        let name = "Satoshi Cafe";
        let extra_fields = Map::new();

        let args = InsertArgs {
            origin: origin.to_string(),
            external_id: external_id.to_string(),
            lat,
            lon,
            category: category.to_string(),
            name: name.to_string(),
            extra_fields: extra_fields.clone(),
            submitted_by: None,
        };
        let submission = super::insert(&args, &conn)?;

        let new_lat = 1.11;
        let new_lon = 2.22;
        let new_category = "bar";
        let new_name = "FooBar";
        let mut new_extra_fields = JsonObject::new();
        new_extra_fields.insert("foo".into(), "bar".into());

        let submission = super::set_fields(
            submission.id,
            new_lat,
            new_lon,
            new_category,
            new_name,
            new_extra_fields.clone(),
            &conn,
        )?;

        assert_eq!(new_lat, submission.lat);
        assert_eq!(new_lon, submission.lon);
        assert_eq!(new_category, submission.category);
        assert_eq!(new_name, submission.name);
        assert_eq!(new_extra_fields, submission.extra_fields);

        Ok(())
    }

    #[test]
    fn set_revoked() -> Result<()> {
        let conn = conn();

        let args = InsertArgs {
            origin: "foo".to_string(),
            external_id: "bar".to_string(),
            lat: 1.11,
            lon: 2.22,
            category: "category".to_string(),
            name: "name".to_string(),
            extra_fields: JsonObject::new(),
            submitted_by: None,
        };
        let submission = super::insert(&args, &conn)?;

        assert!(!submission.revoked);

        let submission = super::set_revoked(submission.id, true, &conn)?;

        assert!(submission.revoked);

        let submission = super::set_revoked(submission.id, false, &conn)?;

        assert!(!submission.revoked);

        Ok(())
    }

    #[test]
    fn set_updated_at() -> Result<()> {
        let conn = conn();

        let origin = "acme";
        let external_id = "15";
        let lat = 1.23;
        let lon = 4.56;
        let category = "cafe";
        let name = "Satoshi Cafe";
        let extra_fields = Map::new();

        let args = InsertArgs {
            origin: origin.to_string(),
            external_id: external_id.to_string(),
            lat,
            lon,
            category: category.to_string(),
            name: name.to_string(),
            extra_fields,
            submitted_by: None,
        };
        let submission = super::insert(&args, &conn)?;

        let updated_at = OffsetDateTime::now_utc();

        let submission = super::set_updated_at(submission.id, updated_at, &conn)?;

        assert_eq!(
            updated_at,
            super::select_by_id(submission.id, &conn)?.updated_at,
        );
        Ok(())
    }

    #[test]
    fn updating_submitted_by_bumps_updated_at() -> Result<()> {
        let conn = conn();
        let args = InsertArgs {
            origin: "foo".to_string(),
            external_id: "bar".to_string(),
            lat: 1.11,
            lon: 2.22,
            category: "category".to_string(),
            name: "name".to_string(),
            extra_fields: JsonObject::new(),
            submitted_by: None,
        };
        let submission = super::insert(&args, &conn)?;
        let owner = crate::db::main::user::blocking_queries::insert("owner", "pwd", &conn)?;
        std::thread::sleep(std::time::Duration::from_millis(10));

        conn.execute(
            "UPDATE place_submission SET submitted_by = ?1 WHERE id = ?2",
            rusqlite::params![owner.id, submission.id],
        )?;
        let updated = super::select_by_id(submission.id, &conn)?;
        assert_eq!(Some(owner.id), updated.submitted_by);
        assert!(
            updated.updated_at > submission.updated_at,
            "changing submitted_by must bump updated_at for sync clients"
        );
        Ok(())
    }

    #[test]
    fn select_by_submitted_by_returns_only_that_users_undeleted_rows() -> Result<()> {
        let conn = conn();
        let insert = |submitted_by: Option<i64>, name: &str| -> Result<i64> {
            let args = InsertArgs {
                origin: "user".to_string(),
                external_id: name.to_string(),
                lat: 1.0,
                lon: 2.0,
                category: "cafe".to_string(),
                name: name.to_string(),
                extra_fields: Map::new(),
                submitted_by,
            };
            Ok(super::insert(&args, &conn)?.id)
        };

        let open = insert(Some(7), "open")?;
        let closed = insert(Some(7), "closed")?;
        let revoked = insert(Some(7), "revoked")?;
        let deleted = insert(Some(7), "deleted")?;
        insert(Some(8), "other")?;
        insert(None, "unattributed")?;

        super::set_closed_at(closed, Some(datetime!(2024-06-01 00:00 UTC)), &conn)?;
        super::set_revoked(revoked, true, &conn)?;
        conn.execute(
            "UPDATE place_submission SET deleted_at = '2024-06-01T00:00:00Z' WHERE id = ?1",
            rusqlite::params![deleted],
        )?;

        super::set_updated_at(open, datetime!(2024-01-01 00:00 UTC), &conn)?;
        super::set_updated_at(revoked, datetime!(2024-02-01 00:00 UTC), &conn)?;
        super::set_updated_at(closed, datetime!(2024-03-01 00:00 UTC), &conn)?;

        let res = super::select_by_submitted_by(7, &conn)?;
        let ids: Vec<i64> = res.iter().map(|it| it.id).collect();
        assert_eq!(vec![closed, revoked, open], ids);
        assert!(res[0].closed_at.is_some());
        assert!(res[1].revoked);
        assert!(res[2].closed_at.is_none());

        Ok(())
    }

    #[test]
    fn select_origin_counts_since_groups_by_origin() -> Result<()> {
        let conn = conn();

        let insert = |origin: &str, external_id: &str| -> Result<i64> {
            let args = InsertArgs {
                origin: origin.to_string(),
                external_id: external_id.to_string(),
                lat: 1.0,
                lon: 2.0,
                category: "cafe".to_string(),
                name: "Place".to_string(),
                extra_fields: Map::new(),
                submitted_by: None,
            };
            Ok(super::insert(&args, &conn)?.id)
        };

        let square_recent_1 = insert("square", "1")?;
        let square_recent_2 = insert("square", "2")?;
        let square_old = insert("square", "3")?;
        let coinos_recent = insert("coinos", "1")?;
        let coinos_closed = insert("coinos", "2")?;
        let coinos_revoked = insert("coinos", "3")?;
        let coinos_old = insert("coinos", "4")?;

        for id in [square_old, coinos_old] {
            conn.execute(
                "UPDATE place_submission SET created_at = '2020-01-01T00:00:00Z' WHERE id = ?1",
                rusqlite::params![id],
            )?;
        }

        super::set_closed_at(coinos_closed, Some(datetime!(2024-06-01 00:00 UTC)), &conn)?;
        super::set_revoked(coinos_revoked, true, &conn)?;

        let _ = square_recent_1;
        let _ = square_recent_2;
        let _ = coinos_recent;

        let counts = super::select_origin_counts_since(datetime!(2024-01-01 00:00 UTC), &conn)?;
        assert_eq!(
            vec![
                super::schema::OriginSubmissionCounts {
                    origin: "coinos".to_string(),
                    total: 3,
                    pending: 1,
                    revoked: 1,
                },
                super::schema::OriginSubmissionCounts {
                    origin: "square".to_string(),
                    total: 2,
                    pending: 2,
                    revoked: 0,
                },
            ],
            counts
        );

        let counts = super::select_origin_counts_since(datetime!(2019-01-01 00:00 UTC), &conn)?;
        assert_eq!(
            vec![
                super::schema::OriginSubmissionCounts {
                    origin: "coinos".to_string(),
                    total: 4,
                    pending: 2,
                    revoked: 1,
                },
                super::schema::OriginSubmissionCounts {
                    origin: "square".to_string(),
                    total: 3,
                    pending: 3,
                    revoked: 0,
                },
            ],
            counts
        );

        let counts = super::select_origin_counts_since(datetime!(2030-01-01 00:00 UTC), &conn)?;
        assert!(counts.is_empty());

        Ok(())
    }

    fn insert_place(conn: &Connection) -> Result<super::schema::PlaceSubmission> {
        super::insert(
            &InsertArgs {
                origin: "foo".to_string(),
                external_id: "1".to_string(),
                lat: 1.0,
                lon: 2.0,
                category: "cafe".to_string(),
                name: "Place 1".to_string(),
                extra_fields: Map::new(),
                submitted_by: None,
            },
            conn,
        )
    }

    #[test]
    fn select_revoked_with_ticket_url() -> Result<()> {
        let conn = conn();
        let submission = insert_place(&conn)?;

        assert!(super::select_revoked_with_ticket_url(&conn)?.is_empty());

        super::set_revoked(submission.id, true, &conn)?;
        assert!(super::select_revoked_with_ticket_url(&conn)?.is_empty());

        super::set_ticket_url(
            submission.id,
            "https://gitea.btcmap.org/api/v1/repos/teambtcmap/btcmap-data/issues/1".to_string(),
            &conn,
        )?;
        let results = super::select_revoked_with_ticket_url(&conn)?;
        assert_eq!(1, results.len());
        assert_eq!(submission.id, results[0].id);

        // A finished revocation must not be handed to the sync again: this
        // query runs on every cron tick.
        super::set_revocation_processed(submission.id, true, &conn)?;
        assert!(super::select_revoked_with_ticket_url(&conn)?.is_empty());

        Ok(())
    }

    #[test]
    fn set_revocation_action_persists_the_decision() -> Result<()> {
        let conn = conn();
        let submission = insert_place(&conn)?;
        assert_eq!(None, submission.revocation_action);

        let submission =
            super::set_revocation_action(submission.id, RevocationAction::Reopen, &conn)?;
        assert_eq!(Some(RevocationAction::Reopen), submission.revocation_action);

        // Read back: the sync re-applies this on a retry.
        let submission = super::select_by_id(submission.id, &conn)?;
        assert_eq!(Some(RevocationAction::Reopen), submission.revocation_action);

        Ok(())
    }

    #[test]
    fn set_revocation_processed_marks_the_submission_finished() -> Result<()> {
        let conn = conn();
        let submission = insert_place(&conn)?;
        assert!(!submission.revocation_processed);

        let submission = super::set_revocation_processed(submission.id, true, &conn)?;
        assert!(submission.revocation_processed);

        let submission = super::set_revocation_processed(submission.id, false, &conn)?;
        assert!(!submission.revocation_processed);

        Ok(())
    }

    #[test]
    fn unrevoking_clears_the_revocation_workflow() -> Result<()> {
        let conn = conn();
        let submission = insert_place(&conn)?;
        super::set_revoked(submission.id, true, &conn)?;
        super::set_ticket_url(
            submission.id,
            "https://gitea.btcmap.org/api/v1/repos/teambtcmap/btcmap-data/issues/1".to_string(),
            &conn,
        )?;
        super::set_revocation_action(submission.id, RevocationAction::Close, &conn)?;
        super::set_revocation_processed(submission.id, true, &conn)?;

        let submission = super::set_revoked(submission.id, false, &conn)?;
        assert!(!submission.revoked);
        assert_eq!(None, submission.revocation_action);
        assert!(!submission.revocation_processed);

        // Re-revoking must be handed to the sync again and decide afresh.
        let submission = super::set_revoked(submission.id, true, &conn)?;
        assert_eq!(None, submission.revocation_action);
        assert!(!submission.revocation_processed);
        assert_eq!(1, super::select_revoked_with_ticket_url(&conn)?.len());

        Ok(())
    }

    #[test]
    fn updating_a_submission_to_not_revoked_clears_the_revocation_workflow() -> Result<()> {
        let conn = conn();
        let submission = insert_place(&conn)?;
        let submission = super::set_revoked(submission.id, true, &conn)?;
        let submission =
            super::set_revocation_action(submission.id, RevocationAction::Close, &conn)?;
        let submission = super::set_revocation_processed(submission.id, true, &conn)?;

        let submission = super::update(
            submission.id,
            &super::UpdateArgs {
                lat: submission.lat,
                lon: submission.lon,
                category: submission.category.clone(),
                name: submission.name.clone(),
                extra_fields: submission.extra_fields.clone(),
                ticket_url: submission.ticket_url.clone(),
                revoked: false,
                revocation_processed: true,
                osm_id: submission.osm_id.clone(),
                closed_at: submission.closed_at,
                deleted_at: submission.deleted_at,
            },
            &conn,
        )?;
        assert!(!submission.revoked);
        assert_eq!(None, submission.revocation_action);
        assert!(!submission.revocation_processed);

        Ok(())
    }
}
