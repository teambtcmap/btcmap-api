use super::schema::{self, Columns, PlaceSubmissionComment};
use crate::Result;
use rusqlite::{named_params, params, Connection};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

pub fn insert(
    place_submission_id: i64,
    user_id: i64,
    comment: impl Into<String>,
    conn: &Connection,
) -> Result<PlaceSubmissionComment> {
    let sql = format!(
        r#"
            INSERT INTO {table} (
                {place_submission_id},
                {user_id},
                {comment}
            ) VALUES (
                ?1,
                ?2,
                ?3
            )
            RETURNING {projection}
        "#,
        table = schema::TABLE_NAME,
        place_submission_id = Columns::PlaceSubmissionId.as_ref(),
        user_id = Columns::UserId.as_ref(),
        comment = Columns::Comment.as_ref(),
        projection = PlaceSubmissionComment::projection(),
    );
    conn.query_row(
        &sql,
        params![place_submission_id, user_id, comment.into()],
        PlaceSubmissionComment::mapper(),
    )
    .map_err(Into::into)
}

pub fn select_by_id(id: i64, conn: &Connection) -> Result<PlaceSubmissionComment> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {id} = ?1
        "#,
        projection = PlaceSubmissionComment::projection(),
        table = schema::TABLE_NAME,
        id = Columns::Id.as_ref(),
    );
    conn.query_row(&sql, params![id], PlaceSubmissionComment::mapper())
        .map_err(Into::into)
}

pub fn select_by_place_submission_id(
    place_submission_id: i64,
    include_deleted: bool,
    conn: &Connection,
) -> Result<Vec<PlaceSubmissionComment>> {
    let include_deleted_sql = if include_deleted {
        ""
    } else {
        "AND deleted_at IS NULL"
    };
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {place_submission_id} = ?1 {include_deleted_sql}
            ORDER BY created_at, id
        "#,
        projection = PlaceSubmissionComment::projection(),
        table = schema::TABLE_NAME,
        place_submission_id = Columns::PlaceSubmissionId.as_ref(),
    );
    conn.prepare(&sql)?
        .query_map(
            params![place_submission_id],
            PlaceSubmissionComment::mapper(),
        )?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn update(
    id: i64,
    comment: impl Into<String>,
    conn: &Connection,
) -> Result<PlaceSubmissionComment> {
    let sql = format!(
        r#"
            UPDATE {table}
            SET {comment} = ?2
            WHERE {id} = ?1
        "#,
        table = schema::TABLE_NAME,
        comment = Columns::Comment.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.execute(&sql, params![id, comment.into()])?;
    select_by_id(id, conn)
}

pub fn set_deleted_at(
    id: i64,
    deleted_at: Option<OffsetDateTime>,
    conn: &Connection,
) -> Result<PlaceSubmissionComment> {
    let sql = format!(
        r#"
            UPDATE {table}
            SET {deleted_at} = :deleted_at
            WHERE {id} = :id
        "#,
        table = schema::TABLE_NAME,
        deleted_at = Columns::DeletedAt.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.execute(
        &sql,
        named_params! {
            ":id": id,
            ":deleted_at": deleted_at.map(|it| it.format(&Rfc3339)).transpose()?,
        },
    )?;
    select_by_id(id, conn)
}

#[cfg(test)]
mod test {
    use crate::db::main::test::conn;
    use crate::Result;
    use time::macros::datetime;
    use time::OffsetDateTime;

    fn seed_submission_and_user(conn: &rusqlite::Connection) -> Result<(i64, i64)> {
        let user = crate::db::main::user::blocking_queries::insert("tester", "", conn)?;
        let submission = crate::db::main::place_submission::blocking_queries::insert(
            &crate::db::main::place_submission::blocking_queries::InsertArgs {
                origin: "user".to_string(),
                external_id: "1".to_string(),
                lat: 1.0,
                lon: 2.0,
                category: "cafe".to_string(),
                name: "Cafe".to_string(),
                extra_fields: serde_json::Map::new(),
                submitted_by: Some(user.id),
            },
            conn,
        )?;
        Ok((submission.id, user.id))
    }

    #[test]
    fn insert_and_select() -> Result<()> {
        let conn = conn();
        let (submission_id, user_id) = seed_submission_and_user(&conn)?;
        let inserted = super::insert(submission_id, user_id, "hello", &conn)?;

        assert_eq!(inserted.place_submission_id, submission_id);
        assert_eq!(inserted.user_id, user_id);
        assert_eq!(inserted.comment, "hello");
        assert_eq!(super::select_by_id(inserted.id, &conn)?, inserted);
        assert_eq!(
            super::select_by_place_submission_id(submission_id, false, &conn)?,
            vec![inserted],
        );
        Ok(())
    }

    #[test]
    fn select_by_place_submission_id_orders_and_hides_deleted() -> Result<()> {
        let conn = conn();
        let (submission_id, user_id) = seed_submission_and_user(&conn)?;
        let first = super::insert(submission_id, user_id, "first", &conn)?;
        conn.execute(
            "UPDATE place_submission_comment SET created_at = ?1 WHERE id = ?2",
            rusqlite::params![
                datetime!(2024-01-01 10:00:00 UTC)
                    .format(&time::format_description::well_known::Rfc3339)?,
                first.id
            ],
        )?;
        let second = super::insert(submission_id, user_id, "second", &conn)?;
        conn.execute(
            "UPDATE place_submission_comment SET created_at = ?1 WHERE id = ?2",
            rusqlite::params![
                datetime!(2024-01-01 11:00:00 UTC)
                    .format(&time::format_description::well_known::Rfc3339)?,
                second.id
            ],
        )?;
        let deleted = super::insert(submission_id, user_id, "deleted", &conn)?;
        super::set_deleted_at(deleted.id, Some(OffsetDateTime::now_utc()), &conn)?;

        let first = super::select_by_id(first.id, &conn)?;
        let second = super::select_by_id(second.id, &conn)?;
        assert_eq!(
            super::select_by_place_submission_id(submission_id, false, &conn)?,
            vec![first, second],
        );
        assert_eq!(
            super::select_by_place_submission_id(submission_id, true, &conn)?.len(),
            3,
        );
        Ok(())
    }

    #[test]
    fn update_bumps_updated_at() -> Result<()> {
        let conn = conn();
        let (submission_id, user_id) = seed_submission_and_user(&conn)?;
        let comment = super::insert(submission_id, user_id, "before", &conn)?;
        conn.execute(
            "UPDATE place_submission_comment SET updated_at = '2020-01-01T00:00:00Z' WHERE id = ?1",
            [comment.id],
        )?;
        let updated = super::update(comment.id, "after", &conn)?;
        assert_eq!(updated.comment, "after");
        assert!(updated.updated_at > datetime!(2020-01-01 00:00:00 UTC));
        Ok(())
    }
}
