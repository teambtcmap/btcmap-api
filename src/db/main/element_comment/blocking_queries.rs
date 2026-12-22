use super::schema::{self, Columns, ElementComment};
use crate::Result;
use rusqlite::{named_params, params, Connection};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

fn insert_with_pending(
    element_id: i64,
    comment: impl Into<String>,
    user_id: Option<i64>,
    anonymous: bool,
    pending_payment: bool,
    conn: &Connection,
) -> Result<ElementComment> {
    let sql = format!(
        r#"
            INSERT INTO {table} (
                {element_id},
                {user_id},
                {comment},
                {anonymous},
                {pending_payment}
            ) VALUES (
                ?1,
                ?2,
                ?3,
                ?4,
                ?5
            )
            RETURNING {projection}
        "#,
        table = schema::TABLE_NAME,
        element_id = Columns::ElementId.as_ref(),
        user_id = Columns::UserId.as_ref(),
        comment = Columns::Comment.as_ref(),
        anonymous = Columns::Anonymous.as_ref(),
        pending_payment = Columns::PendingPayment.as_ref(),
        projection = ElementComment::projection(),
    );
    conn.query_row(
        &sql,
        params![
            element_id,
            user_id,
            comment.into(),
            anonymous,
            pending_payment
        ],
        ElementComment::mapper(),
    )
    .map_err(Into::into)
}

pub fn insert(
    element_id: i64,
    comment: impl Into<String>,
    user_id: Option<i64>,
    anonymous: bool,
    conn: &Connection,
) -> Result<ElementComment> {
    insert_with_pending(element_id, comment, user_id, anonymous, false, conn)
}

/// Insert a comment that is hidden until its payment invoice is settled.
/// It starts soft-deleted as well, matching the historical pending state.
pub fn insert_pending(
    element_id: i64,
    comment: impl Into<String>,
    user_id: Option<i64>,
    anonymous: bool,
    conn: &Connection,
) -> Result<ElementComment> {
    let comment = insert_with_pending(element_id, comment, user_id, anonymous, true, conn)?;
    set_deleted_at(comment.id, Some(OffsetDateTime::now_utc()), conn)
}

pub fn select_updated_since(
    updated_since: &OffsetDateTime,
    include_deleted: bool,
    limit: Option<i64>,
    conn: &Connection,
) -> Result<Vec<ElementComment>> {
    let include_deleted_sql = if include_deleted {
        ""
    } else {
        "AND deleted_at IS NULL"
    };
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE pending_payment = 0
              AND julianday({updated_at}) > julianday(:updated_since) {include_deleted_sql}
            ORDER BY {updated_at}, {id}
            LIMIT :limit
        "#,
        projection = ElementComment::projection(),
        table = schema::TABLE_NAME,
        updated_at = Columns::UpdatedAt.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.prepare(&sql)?
        .query_map(
            named_params! {
                ":updated_since": updated_since.format(&Rfc3339)?,
                ":limit": limit.unwrap_or(i64::MAX),
            },
            ElementComment::mapper(),
        )?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn search(
    include_deleted: bool,
    area_ids: Option<&[i64]>,
    limit: i64,
    offset: i64,
    conn: &Connection,
) -> Result<Vec<ElementComment>> {
    let include_deleted_sql = if include_deleted {
        ""
    } else {
        "AND deleted_at IS NULL"
    };
    let sql = if area_ids.is_some() {
        format!(
            r#"
                SELECT {projection}
                FROM {table}
                WHERE 1 = 1
                  AND pending_payment = 0
                  {include_deleted_sql}
                  AND EXISTS (
                      SELECT 1
                      FROM {area_element_table} ae
                      WHERE ae.element_id = {table}.element_id
                        AND ae.deleted_at IS NULL
                        AND ae.area_id IN (SELECT value FROM json_each(?1))
                  )
                ORDER BY {updated_at} DESC, {id} DESC
                LIMIT ?2 OFFSET ?3
            "#,
            projection = ElementComment::projection(),
            table = schema::TABLE_NAME,
            area_element_table = crate::db::main::area_element::schema::TABLE_NAME,
            updated_at = Columns::UpdatedAt.as_ref(),
            id = Columns::Id.as_ref(),
        )
    } else {
        format!(
            r#"
                SELECT {projection}
                FROM {table}
                WHERE 1 = 1
                  AND pending_payment = 0
                  {include_deleted_sql}
                ORDER BY {updated_at} DESC, {id} DESC
                LIMIT ?1 OFFSET ?2
            "#,
            projection = ElementComment::projection(),
            table = schema::TABLE_NAME,
            updated_at = Columns::UpdatedAt.as_ref(),
            id = Columns::Id.as_ref(),
        )
    };

    let rows = if let Some(area_ids) = area_ids {
        let area_ids = serde_json::to_string(area_ids)?;
        conn.prepare(&sql)?
            .query_map(params![area_ids, limit, offset], ElementComment::mapper())?
            .collect::<Result<Vec<_>, _>>()?
    } else {
        conn.prepare(&sql)?
            .query_map(params![limit, offset], ElementComment::mapper())?
            .collect::<Result<Vec<_>, _>>()?
    };
    Ok(rows)
}

pub fn select_by_user_id(
    user_id: i64,
    updated_since: &OffsetDateTime,
    include_deleted: bool,
    limit: Option<i64>,
    conn: &Connection,
) -> Result<Vec<ElementComment>> {
    let include_deleted_sql = if include_deleted {
        ""
    } else {
        "AND deleted_at IS NULL"
    };
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {user_id_col} = :user_id
              AND pending_payment = 0
              AND julianday({updated_at}) > julianday(:updated_since)
              {include_deleted_sql}
            ORDER BY {updated_at}, {id}
            LIMIT :limit
        "#,
        projection = ElementComment::projection(),
        table = schema::TABLE_NAME,
        user_id_col = Columns::UserId.as_ref(),
        updated_at = Columns::UpdatedAt.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.prepare(&sql)?
        .query_map(
            named_params! {
                ":user_id": user_id,
                ":updated_since": updated_since.format(&Rfc3339)?,
                ":limit": limit.unwrap_or(i64::MAX),
            },
            ElementComment::mapper(),
        )?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn select_latest(limit: i64, conn: &Connection) -> Result<Vec<ElementComment>> {
    let sql: String = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE pending_payment = 0
            ORDER BY {updated_at} DESC, {id} DESC
            LIMIT ?1
        "#,
        projection = ElementComment::projection(),
        table = schema::TABLE_NAME,
        updated_at = Columns::UpdatedAt.as_ref(),
        id = Columns::Id.as_ref(),
    );
    let res = conn
        .prepare(&sql)?
        .query_map(params![limit], ElementComment::mapper())?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(res)
}

pub fn select_created_between(
    period_start: &OffsetDateTime,
    period_end: &OffsetDateTime,
    conn: &Connection,
) -> Result<Vec<ElementComment>> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE pending_payment = 0
              AND julianday({created_at}) > julianday(?1) AND julianday({created_at}) < julianday(?2)
            ORDER BY {updated_at}, {id}
        "#,
        projection = ElementComment::projection(),
        table = schema::TABLE_NAME,
        created_at = Columns::CreatedAt.as_ref(),
        updated_at = Columns::UpdatedAt.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.prepare(&sql)?
        .query_map(
            params![period_start.format(&Rfc3339)?, period_end.format(&Rfc3339)?,],
            ElementComment::mapper(),
        )?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

enum CommentScope {
    Area(i64),
    Element(i64),
}

fn select_created_between_for_scope(
    scope: CommentScope,
    period_start: &OffsetDateTime,
    period_end: &OffsetDateTime,
    limit: i64,
    conn: &Connection,
) -> Result<Vec<ElementComment>> {
    let (scope_id, scope_filter) = match scope {
        CommentScope::Area(area_id) => (
            area_id,
            format!(
                r#"{element_id} IN (
                SELECT element_id FROM {area_element_table}
                WHERE area_id = ?1 AND deleted_at IS NULL
            )"#,
                element_id = Columns::ElementId.as_ref(),
                area_element_table = crate::db::main::area_element::schema::TABLE_NAME,
            ),
        ),
        CommentScope::Element(element_id) => (
            element_id,
            format!(
                "{element_id} = ?1",
                element_id = Columns::ElementId.as_ref()
            ),
        ),
    };
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE pending_payment = 0
              AND {scope_filter}
              AND {deleted_at} IS NULL
              AND julianday({created_at}) > julianday(?2) AND julianday({created_at}) < julianday(?3)
            ORDER BY {created_at} DESC
            LIMIT ?4
        "#,
        projection = ElementComment::projection(),
        table = schema::TABLE_NAME,
        scope_filter = scope_filter,
        created_at = Columns::CreatedAt.as_ref(),
        deleted_at = Columns::DeletedAt.as_ref(),
    );
    conn.prepare(&sql)?
        .query_map(
            params![
                scope_id,
                period_start.format(&Rfc3339)?,
                period_end.format(&Rfc3339)?,
                limit,
            ],
            ElementComment::mapper(),
        )?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn select_created_between_for_area(
    area_id: i64,
    period_start: &OffsetDateTime,
    period_end: &OffsetDateTime,
    limit: i64,
    conn: &Connection,
) -> Result<Vec<ElementComment>> {
    select_created_between_for_scope(
        CommentScope::Area(area_id),
        period_start,
        period_end,
        limit,
        conn,
    )
}

pub fn select_created_between_for_element(
    element_id: i64,
    period_start: &OffsetDateTime,
    period_end: &OffsetDateTime,
    limit: i64,
    conn: &Connection,
) -> Result<Vec<ElementComment>> {
    select_created_between_for_scope(
        CommentScope::Element(element_id),
        period_start,
        period_end,
        limit,
        conn,
    )
}

pub fn select_by_element_id(
    element_id: i64,
    include_deleted: bool,
    limit: i64,
    conn: &Connection,
) -> Result<Vec<ElementComment>> {
    let include_deleted_sql = if include_deleted {
        ""
    } else {
        "AND deleted_at IS NULL"
    };
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {element_id} = :element_id
              AND pending_payment = 0 {include_deleted_sql}
            ORDER BY {updated_at}, {id}
            LIMIT :limit
        "#,
        projection = ElementComment::projection(),
        table = schema::TABLE_NAME,
        element_id = Columns::ElementId.as_ref(),
        updated_at = Columns::UpdatedAt.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.prepare(&sql)?
        .query_map(
            named_params! {
                ":element_id": element_id,
                ":limit": limit,
            },
            ElementComment::mapper(),
        )?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn select_by_id(id: i64, conn: &Connection) -> Result<ElementComment> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {id} = ?1
        "#,
        projection = ElementComment::projection(),
        table = schema::TABLE_NAME,
        id = Columns::Id.as_ref(),
    );
    conn.query_row(&sql, params![id], ElementComment::mapper())
        .map_err(Into::into)
}

#[cfg(test)]
pub fn set_created_at(
    id: i64,
    created_at: OffsetDateTime,
    conn: &Connection,
) -> Result<ElementComment> {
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
pub fn set_updated_at(
    id: i64,
    updated_at: OffsetDateTime,
    conn: &Connection,
) -> Result<ElementComment> {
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
    conn.execute(&sql, params![id, updated_at.format(&Rfc3339)?])?;
    select_by_id(id, conn)
}

pub fn set_anonymous(id: i64, anonymous: bool, conn: &Connection) -> Result<ElementComment> {
    let sql = format!(
        r#"
            UPDATE {table}
            SET {anonymous} = ?2
            WHERE {id} = ?1
        "#,
        table = schema::TABLE_NAME,
        anonymous = Columns::Anonymous.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.execute(&sql, params![id, anonymous])?;
    select_by_id(id, conn)
}

pub fn set_deleted_at(
    id: i64,
    deleted_at: Option<OffsetDateTime>,
    conn: &Connection,
) -> Result<ElementComment> {
    match deleted_at {
        Some(deleted_at) => {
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
            conn.execute(&sql, params![id, deleted_at.format(&Rfc3339)?])?;
        }
        None => {
            let sql = format!(
                r#"
                    UPDATE {table}
                    SET {deleted_at} = NULL
                    WHERE {id} = ?1
                "#,
                table = schema::TABLE_NAME,
                deleted_at = Columns::DeletedAt.as_ref(),
                id = Columns::Id.as_ref(),
            );
            conn.execute(&sql, params![id])?;
        }
    };
    select_by_id(id, conn)
}

/// Publish a pending comment atomically: clear the pending flag and the
/// placeholder deletion timestamp. Bumps `updated_at` via the table trigger.
pub fn publish(id: i64, conn: &Connection) -> Result<ElementComment> {
    let sql = format!(
        r#"
            UPDATE {table}
            SET {pending_payment} = 0, {deleted_at} = NULL
            WHERE {id} = ?1
        "#,
        table = schema::TABLE_NAME,
        pending_payment = Columns::PendingPayment.as_ref(),
        deleted_at = Columns::DeletedAt.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.execute(&sql, params![id])?;
    select_by_id(id, conn)
}

#[cfg(test)]
mod test {
    use crate::{db::main::test::conn, Result};
    use time::macros::datetime;
    use time::{Duration, OffsetDateTime};

    #[test]
    fn insert_and_select_by_id() -> Result<()> {
        let conn = conn();
        let element = crate::db::main::element::blocking_queries::insert(
            &crate::service::overpass::OverpassElement::mock(1),
            &conn,
        )?;

        // Test insert
        let inserted = super::insert(element.id, "Test comment", None, true, &conn)?;

        // Verify select_by_id
        let selected = super::select_by_id(inserted.id, &conn)?;
        assert_eq!(inserted.id, selected.id);
        assert_eq!(inserted.element_id, element.id);
        assert_eq!(inserted.user_id, None);
        assert_eq!(inserted.comment, "Test comment");
        assert!(inserted.anonymous);
        assert!(!inserted.pending_payment);
        assert_eq!(selected.deleted_at, None);

        Ok(())
    }

    #[test]
    fn insert_records_user_id_and_anonymous_flag() -> Result<()> {
        let conn = conn();
        conn.pragma_update(None, "foreign_keys", false)?;

        let comment = super::insert(1, "Public comment", Some(42), false, &conn)?;

        assert_eq!(comment.user_id, Some(42));
        assert!(!comment.anonymous);
        assert_eq!(super::select_by_id(comment.id, &conn)?, comment);

        let anonymous = super::insert(1, "Anonymous comment", Some(42), true, &conn)?;
        assert_eq!(anonymous.user_id, Some(42));
        assert!(anonymous.anonymous);

        Ok(())
    }

    #[test]
    fn set_anonymous_updates_flag_and_bumps_updated_at() -> Result<()> {
        let conn = conn();
        conn.pragma_update(None, "foreign_keys", false)?;

        let comment = super::insert(1, "Test", Some(42), true, &conn)?;
        let past = datetime!(2020-01-01 00:00:00 UTC);
        let comment = super::set_updated_at(comment.id, past, &conn)?;

        let updated = super::set_anonymous(comment.id, false, &conn)?;

        assert!(!updated.anonymous);
        assert_eq!(updated.user_id, Some(42));
        assert!(updated.updated_at > past);

        Ok(())
    }

    #[test]
    fn select_updated_since() -> Result<()> {
        let conn = conn();
        // Disable foreign keys for this test
        conn.pragma_update(None, "foreign_keys", false)?;

        let time1 = OffsetDateTime::now_utc().saturating_add(Duration::hours(-1));
        let comment1 = super::insert(1, "First", None, true, &conn)?;
        let _comment1 = super::set_updated_at(comment1.id, time1, &conn)?;

        let time2 = OffsetDateTime::now_utc().saturating_add(Duration::hours(1));
        let comment2 = super::insert(1, "Second", None, true, &conn)?;
        let comment2 = super::set_updated_at(comment2.id, time2, &conn)?;

        // Test updated_since
        let results = super::select_updated_since(&OffsetDateTime::now_utc(), false, None, &conn)?;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, comment2.id);

        Ok(())
    }

    #[test]
    fn select_updated_since_compares_by_instant_not_text() -> Result<()> {
        let conn = conn();
        // Disable foreign keys for this test
        conn.pragma_update(None, "foreign_keys", false)?;

        let comment = super::insert(1, "Test", None, true, &conn)?;
        // Production writes milliseconds with `strftime('%Y-%m-%dT%H:%M:%fZ')`,
        // so the stored value keeps all three digits. The bound is rendered by
        // `time` as "2024-01-01T10:00:00.5Z" (trailing zero trimmed), which
        // sorts before ".550Z" as text and used to drop the row.
        conn.execute(
            "UPDATE element_comment SET updated_at = '2024-01-01T10:00:00.550Z' WHERE id = ?1",
            [comment.id],
        )?;

        let results = super::select_updated_since(
            &datetime!(2024-01-01 10:00:00.500 UTC),
            true,
            None,
            &conn,
        )?;

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, comment.id);

        Ok(())
    }

    #[test]
    fn search_filters_areas_deleted_and_pages() -> Result<()> {
        let conn = conn();
        conn.pragma_update(None, "foreign_keys", false)?;

        let a = super::insert(1, "a", None, true, &conn)?;
        let b = super::insert(1, "b", None, true, &conn)?;
        let c = super::insert(2, "c", None, true, &conn)?;
        let d = super::insert(2, "deleted", None, true, &conn)?;
        super::set_deleted_at(d.id, Some(OffsetDateTime::now_utc()), &conn)?;
        let a = super::set_updated_at(a.id, datetime!(2024-01-03 00:00:00 UTC), &conn)?;
        let b = super::set_updated_at(b.id, datetime!(2024-01-02 00:00:00 UTC), &conn)?;
        let c = super::set_updated_at(c.id, datetime!(2024-01-01 00:00:00 UTC), &conn)?;
        conn.execute(
            "INSERT INTO area_element (area_id, element_id) VALUES (10, 1), (20, 2)",
            [],
        )?;

        let area10 = super::search(false, Some(&[10]), 10, 0, &conn)?;
        assert_eq!(
            area10.iter().map(|it| it.id).collect::<Vec<_>>(),
            vec![a.id, b.id]
        );

        let area20_live = super::search(false, Some(&[20]), 10, 0, &conn)?;
        assert_eq!(
            area20_live.iter().map(|it| it.id).collect::<Vec<_>>(),
            vec![c.id]
        );
        let area20_all = super::search(true, Some(&[20]), 10, 0, &conn)?;
        assert_eq!(area20_all.len(), 2);
        assert!(area20_all.iter().any(|it| it.id == d.id));

        let page = super::search(false, Some(&[10]), 1, 1, &conn)?;
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].id, b.id);

        let no_area = super::search(false, None, 2, 1, &conn)?;
        assert_eq!(no_area.len(), 2);
        assert!(!no_area.iter().any(|it| it.id == d.id));
        assert!(!no_area.iter().any(|it| it.id == a.id));

        Ok(())
    }

    #[test]
    fn select_by_user_id_filters_author_deleted_and_cursor() -> Result<()> {
        let conn = conn();
        conn.pragma_update(None, "foreign_keys", false)?;

        let mine = super::insert(1, "Mine", Some(1), true, &conn)?;
        let other = super::insert(1, "Theirs", Some(2), true, &conn)?;
        let deleted_mine = super::insert(1, "Deleted", Some(1), false, &conn)?;
        super::set_deleted_at(deleted_mine.id, Some(OffsetDateTime::now_utc()), &conn)?;
        let mine = super::set_created_at(mine.id, datetime!(2024-01-01 00:00:00 UTC), &conn)?;
        let mine = super::set_updated_at(mine.id, datetime!(2024-01-01 00:00:00 UTC), &conn)?;

        let live =
            super::select_by_user_id(1, &datetime!(2020-01-01 00:00:00 UTC), false, None, &conn)?;
        assert_eq!(live, vec![mine]);

        let all =
            super::select_by_user_id(1, &datetime!(2020-01-01 00:00:00 UTC), true, None, &conn)?;
        assert_eq!(all.len(), 2);
        assert!(all.iter().any(|it| it.id == deleted_mine.id));
        assert!(!all.iter().any(|it| it.id == other.id));

        let since =
            super::select_by_user_id(1, &datetime!(2024-01-02 00:00:00 UTC), true, None, &conn)?;
        assert_eq!(since.len(), 1);
        assert_eq!(since[0].id, deleted_mine.id);

        Ok(())
    }

    #[test]
    fn select_latest() -> Result<()> {
        let conn = conn();
        // Disable foreign keys for this test
        conn.pragma_update(None, "foreign_keys", false)?;
        let time1 = OffsetDateTime::now_utc().saturating_sub(Duration::hours(1));
        let comment1 = super::insert(1, "First", None, true, &conn)?;
        let _comment1 = super::set_updated_at(comment1.id, time1, &conn)?;

        let time2 = OffsetDateTime::now_utc();
        let comment2 = super::insert(1, "Second", None, true, &conn)?;
        let comment2 = super::set_updated_at(comment2.id, time2, &conn)?;

        // Test latest
        let results = super::select_latest(1, &conn)?;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, comment2.id);

        Ok(())
    }

    #[test]
    fn select_created_between() -> Result<()> {
        let conn = conn();
        // Disable foreign keys for this test
        conn.pragma_update(None, "foreign_keys", false)?;

        let time1 = OffsetDateTime::now_utc().saturating_sub(Duration::hours(1));
        let comment1 = super::insert(1, "First", None, true, &conn)?;
        let comment1 = super::set_created_at(comment1.id, time1, &conn)?;

        let time2 = OffsetDateTime::now_utc();
        let comment2 = super::insert(1, "Second", None, true, &conn)?;
        let _comment2 = super::set_created_at(comment2.id, time2, &conn)?;

        // Test created_between
        let results = super::select_created_between(
            &(time1 - time::Duration::seconds(1)),
            &(time1 + time::Duration::seconds(1)),
            &conn,
        )?;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0], comment1);

        Ok(())
    }

    #[test]
    fn select_by_element_id() -> Result<()> {
        let conn = conn();
        // Disable foreign keys for this test
        conn.pragma_update(None, "foreign_keys", false)?;
        let comment = super::insert(1, "First", None, true, &conn)?;

        // Test select_by_element_id
        let results = super::select_by_element_id(1, false, 10, &conn)?;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0], comment);

        Ok(())
    }

    #[test]
    fn schema_defaults_pending_payment_to_true() -> Result<()> {
        let conn = conn();
        conn.pragma_update(None, "foreign_keys", false)?;
        conn.execute(
            "INSERT INTO element_comment (element_id, comment) VALUES (1, 'raw')",
            [],
        )?;
        let raw = super::select_by_id(conn.last_insert_rowid(), &conn)?;
        assert!(raw.pending_payment);
        assert!(raw.anonymous);
        assert_eq!(raw.user_id, None);

        let published = super::insert(1, "published", None, true, &conn)?;
        assert!(!published.pending_payment);
        assert_eq!(published.deleted_at, None);

        let pending = super::insert_pending(1, "pending", Some(7), false, &conn)?;
        assert!(pending.pending_payment);
        assert!(pending.deleted_at.is_some());
        assert_eq!(pending.user_id, Some(7));

        Ok(())
    }

    #[test]
    fn pending_comments_are_hidden_from_all_list_queries() -> Result<()> {
        let conn = conn();
        conn.pragma_update(None, "foreign_keys", false)?;

        let published = super::insert(1, "published", Some(42), false, &conn)?;
        let pending = super::insert_pending(1, "pending", Some(42), false, &conn)?;
        conn.execute(
            "INSERT INTO area_element (area_id, element_id) VALUES (10, 1)",
            [],
        )?;

        let by_updated =
            super::select_updated_since(&datetime!(1970-01-01 00:00:00 UTC), true, None, &conn)?;
        assert_eq!(by_updated.as_slice(), std::slice::from_ref(&published));

        let searched = super::search(true, None, 10, 0, &conn)?;
        assert_eq!(searched.as_slice(), std::slice::from_ref(&published));

        let searched_with_area = super::search(true, Some(&[10]), 10, 0, &conn)?;
        assert_eq!(
            searched_with_area.as_slice(),
            std::slice::from_ref(&published)
        );

        let by_user =
            super::select_by_user_id(42, &datetime!(1970-01-01 00:00:00 UTC), true, None, &conn)?;
        assert_eq!(by_user.as_slice(), std::slice::from_ref(&published));

        let latest = super::select_latest(10, &conn)?;
        assert_eq!(latest.as_slice(), std::slice::from_ref(&published));

        let created = super::select_created_between(
            &datetime!(1970-01-01 00:00:00 UTC),
            &(OffsetDateTime::now_utc() + Duration::hours(1)),
            &conn,
        )?;
        assert_eq!(created.as_slice(), std::slice::from_ref(&published));

        let created_for_area = super::select_created_between_for_area(
            10,
            &datetime!(1970-01-01 00:00:00 UTC),
            &(OffsetDateTime::now_utc() + Duration::hours(1)),
            10,
            &conn,
        )?;
        assert_eq!(
            created_for_area.as_slice(),
            std::slice::from_ref(&published)
        );

        let created_for_element = super::select_created_between_for_element(
            1,
            &datetime!(1970-01-01 00:00:00 UTC),
            &(OffsetDateTime::now_utc() + Duration::hours(1)),
            10,
            &conn,
        )?;
        assert_eq!(
            created_for_element.as_slice(),
            std::slice::from_ref(&published)
        );

        let by_element = super::select_by_element_id(1, true, 10, &conn)?;
        assert_eq!(by_element.as_slice(), std::slice::from_ref(&published));
        assert!(!by_element.iter().any(|it| it.id == pending.id));

        Ok(())
    }

    #[test]
    fn publish_clears_pending_and_placeholder_deletion() -> Result<()> {
        let conn = conn();
        conn.pragma_update(None, "foreign_keys", false)?;

        let comment = super::insert_pending(1, "pending", Some(42), true, &conn)?;
        assert!(comment.pending_payment);
        assert!(comment.deleted_at.is_some());
        let past = datetime!(2020-01-01 00:00:00 UTC);
        let comment = super::set_updated_at(comment.id, past, &conn)?;

        let published = super::publish(comment.id, &conn)?;

        assert!(!published.pending_payment);
        assert_eq!(published.deleted_at, None);
        assert!(published.updated_at > past);
        let by_updated =
            super::select_updated_since(&datetime!(1970-01-01 00:00:00 UTC), false, None, &conn)?;
        assert_eq!(by_updated, vec![published]);

        Ok(())
    }

    #[test]
    fn set_deleted_at() -> Result<()> {
        let conn = conn();
        // Disable foreign keys for this test
        conn.pragma_update(None, "foreign_keys", false)?;

        let comment = super::insert(1, "Test", None, true, &conn)?;

        // Test setting deleted_at
        let deleted_time = OffsetDateTime::now_utc();
        let comment = super::set_deleted_at(comment.id, Some(deleted_time), &conn)?;
        assert_eq!(comment.deleted_at, Some(deleted_time));

        // Test including deleted items
        let results_with_deleted = super::select_by_element_id(1, true, 10, &conn)?;
        assert_eq!(results_with_deleted.len(), 1);

        // Test excluding deleted items
        let results_without_deleted = super::select_by_element_id(1, false, 10, &conn)?;
        assert_eq!(results_without_deleted.len(), 0);

        // Test un-deleting
        let comment = super::set_deleted_at(comment.id, None, &conn)?;
        assert_eq!(comment.deleted_at, None);

        Ok(())
    }
}
