use super::schema::Role;
use super::schema::{self, User};
use crate::Error;
use crate::Result;
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use schema::Columns::*;
use schema::TABLE_NAME as TABLE;
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

/// Case-insensitive username lookup (ASCII, matching `COLLATE NOCASE` used
/// elsewhere for usernames). All rows are checked, including soft-deleted
/// ones, because the exact `user.name` UNIQUE constraint also covers them.
fn is_name_taken(name: &str, exclude_id: Option<i64>, conn: &Connection) -> Result<bool> {
    conn.query_row(
        &format!(
            r#"
                SELECT EXISTS(
                    SELECT 1 FROM {TABLE}
                    WHERE {Name} = ?1 COLLATE NOCASE
                      AND (?2 IS NULL OR {Id} != ?2)
                )
            "#,
        ),
        params![name, exclude_id],
        |row| row.get(0),
    )
    .map_err(Into::into)
}

pub fn insert(name: &str, password: &str, conn: &Connection) -> Result<User> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if is_name_taken(name, None, &tx)? {
        return Err(Error::NameTaken);
    }
    let user = tx.query_row(
        &format!(
            r#"
                INSERT INTO {TABLE} ({Name}, {Password})
                VALUES (?1, ?2)
                RETURNING {projection}
            "#,
            projection = User::projection(),
        ),
        params![name, password],
        User::mapper(),
    )?;
    tx.commit()?;
    Ok(user)
}

pub fn insert_with_npub(
    name: &str,
    password: &str,
    npub: &str,
    roles: &[Role],
    conn: &Connection,
) -> Result<User> {
    let roles_json: Vec<String> = roles.iter().map(|r| r.to_string()).collect();
    let roles_json = serde_json::to_string(&roles_json)?;
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if is_name_taken(name, None, &tx)? {
        return Err(Error::NameTaken);
    }
    let user = tx.query_row(
        &format!(
            r#"
                INSERT INTO {TABLE} ({Name}, {Password}, {Npub}, {Roles})
                VALUES (?1, ?2, ?3, json(?4))
                RETURNING {projection}
            "#,
            projection = User::projection(),
        ),
        params![name, password, npub, roles_json],
        User::mapper(),
    )?;
    tx.commit()?;
    Ok(user)
}

pub fn insert_with_osm(
    name: &str,
    password: &str,
    osm_id: i64,
    osm_username: Option<&str>,
    roles: &[Role],
    conn: &Connection,
) -> Result<User> {
    let roles_json: Vec<String> = roles.iter().map(|r| r.to_string()).collect();
    let roles_json = serde_json::to_string(&roles_json)?;
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if is_name_taken(name, None, &tx)? {
        return Err(Error::NameTaken);
    }
    let user = tx.query_row(
        &format!(
            r#"
                INSERT INTO {TABLE} ({Name}, {Password}, {OsmId}, {OsmUsername}, {Roles})
                VALUES (?1, ?2, ?3, ?4, json(?5))
                RETURNING {projection}
            "#,
            projection = User::projection(),
        ),
        params![name, password, osm_id, osm_username, roles_json],
        User::mapper(),
    )?;
    tx.commit()?;
    Ok(user)
}

#[allow(dead_code)]
pub fn select_all(conn: &Connection) -> Result<Vec<User>> {
    conn.prepare(&format!(
        r#"
            SELECT {projection}
            FROM {TABLE}
        "#,
        projection = User::projection(),
    ))?
    .query_map({}, User::mapper())?
    .collect::<Result<Vec<_>, _>>()
    .map_err(Into::into)
}

pub fn select_by_id(id: i64, conn: &Connection) -> Result<User> {
    conn.query_row(
        &format!(
            r#"
                SELECT {projection}
                FROM {TABLE}
                WHERE {Id} = ?1
            "#,
            projection = User::projection(),
        ),
        params![id],
        User::mapper(),
    )
    .map_err(Into::into)
}

pub fn select_by_ids(ids: &[i64], conn: &Connection) -> Result<Vec<User>> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let placeholders: Vec<String> = ids.iter().map(|_| "?".to_string()).collect();
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {TABLE}
            WHERE {Id} IN ({placeholders})
        "#,
        projection = User::projection(),
        placeholders = placeholders.join(", "),
    );
    let mut stmt = conn.prepare(&sql)?;
    let params: Vec<&dyn rusqlite::ToSql> =
        ids.iter().map(|id| id as &dyn rusqlite::ToSql).collect();
    let mut rows = stmt.query(params.as_slice())?;
    let mut users = Vec::new();
    while let Some(row) = rows.next()? {
        users.push(User::mapper()(row)?);
    }
    Ok(users)
}

/// Case-insensitive username lookup (ASCII, matching `COLLATE NOCASE`).
pub fn select_by_name(name: &str, conn: &Connection) -> Result<User> {
    conn.query_row(
        &format!(
            r#"
                SELECT {projection}
                FROM {TABLE}
                WHERE {Name} = ?1 COLLATE NOCASE AND {DeletedAt} IS NULL
            "#,
            projection = User::projection(),
        ),
        params![name],
        User::mapper(),
    )
    .map_err(Into::into)
}

/// Case-insensitive substring match on `name`, for the admin user search.
/// Deleted users are excluded. `query` is escaped so `%`/`_` are literal;
/// an empty `query` matches every (non-deleted) user up to `limit`.
pub fn select_by_name_like(query: &str, limit: i64, conn: &Connection) -> Result<Vec<User>> {
    let pattern = format!("%{}%", crate::service::search::escape_like(query));
    conn.prepare(&format!(
        r#"
            SELECT {projection}
            FROM {TABLE}
            WHERE {Name} LIKE ?1 ESCAPE '\' AND {DeletedAt} IS NULL
            ORDER BY {Name} COLLATE NOCASE
            LIMIT ?2
        "#,
        projection = User::projection(),
    ))?
    .query_map(params![pattern, limit], User::mapper())?
    .collect::<Result<Vec<_>, _>>()
    .map_err(Into::into)
}

#[allow(dead_code)]
pub fn select_by_npub(npub: &str, conn: &Connection) -> Result<Option<User>> {
    conn.query_row(
        &format!(
            r#"
                SELECT {projection}
                FROM {TABLE}
                WHERE {Npub} = ?1
            "#,
            projection = User::projection(),
        ),
        params![npub],
        User::mapper(),
    )
    .optional()
    .map_err(Into::into)
}

pub fn select_by_osm_id(osm_id: i64, conn: &Connection) -> Result<Option<User>> {
    conn.query_row(
        &format!(
            r#"
                SELECT {projection}
                FROM {TABLE}
                WHERE {OsmId} = ?1
            "#,
            projection = User::projection(),
        ),
        params![osm_id],
        User::mapper(),
    )
    .optional()
    .map_err(Into::into)
}

pub fn set_password(id: i64, password: impl Into<String>, conn: &Connection) -> Result<usize> {
    conn.execute(
        &format!(
            r#"
                UPDATE {TABLE}
                SET {Password} = ?1
                WHERE {Id} = ?2
            "#,
        ),
        params![password.into(), id],
    )
    .map_err(Into::into)
}

pub fn set_name(id: i64, name: &str, conn: &Connection) -> Result<User> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if is_name_taken(name, Some(id), &tx)? {
        return Err(Error::NameTaken);
    }
    let user = tx.query_row(
        &format!(
            r#"
                UPDATE {TABLE}
                SET {Name} = ?1
                WHERE {Id} = ?2
                RETURNING {projection}
            "#,
            projection = User::projection(),
        ),
        params![name, id],
        User::mapper(),
    )?;
    tx.commit()?;
    Ok(user)
}

pub fn set_display_name(id: i64, display_name: Option<String>, conn: &Connection) -> Result<User> {
    conn.query_row(
        &format!(
            r#"
                UPDATE {TABLE}
                SET {DisplayName} = ?1
                WHERE {Id} = ?2
                RETURNING {projection}
            "#,
            projection = User::projection(),
        ),
        params![display_name, id],
        User::mapper(),
    )
    .map_err(Into::into)
}

pub fn set_roles(admin_id: i64, roles: &[Role], conn: &Connection) -> Result<User> {
    let roles: Vec<String> = roles.iter().map(|role| role.to_string()).collect();
    conn.query_row(
        &format!(
            r#"
                UPDATE {TABLE}
                SET {Roles} = json(?1)
                WHERE {Id} = ?2
                RETURNING {projection}
            "#,
            projection = User::projection(),
        ),
        params![serde_json::to_string(&roles)?, admin_id],
        User::mapper(),
    )
    .map_err(Into::into)
}

#[allow(dead_code)]
pub fn set_saved_places(id: i64, saved_places: &[i64], conn: &Connection) -> Result<User> {
    let saved_places: String = saved_places
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    conn.query_row(
        &format!(
            r#"
                UPDATE {TABLE}
                SET {SavedPlaces} = ?1
                WHERE {Id} = ?2
                RETURNING {projection}
            "#,
            projection = User::projection(),
        ),
        params![saved_places, id],
        User::mapper(),
    )
    .map_err(Into::into)
}

#[allow(dead_code)]
pub fn set_saved_areas(id: i64, saved_areas: &[i64], conn: &Connection) -> Result<User> {
    let saved_areas: String = saved_areas
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    conn.query_row(
        &format!(
            r#"
                UPDATE {TABLE}
                SET {SavedAreas} = ?1
                WHERE {Id} = ?2
                RETURNING {projection}
            "#,
            projection = User::projection(),
        ),
        params![saved_areas, id],
        User::mapper(),
    )
    .map_err(Into::into)
}

#[allow(dead_code)]
pub fn set_npub(id: i64, npub: Option<String>, conn: &Connection) -> Result<User> {
    conn.query_row(
        &format!(
            r#"
                UPDATE {TABLE}
                SET {Npub} = ?1
                WHERE {Id} = ?2
                RETURNING {projection}
            "#,
            projection = User::projection(),
        ),
        params![npub, id],
        User::mapper(),
    )
    .map_err(Into::into)
}

pub fn set_osm(
    id: i64,
    osm_id: Option<i64>,
    osm_username: Option<String>,
    conn: &Connection,
) -> Result<User> {
    conn.query_row(
        &format!(
            r#"
                UPDATE {TABLE}
                SET {OsmId} = ?1, {OsmUsername} = ?2
                WHERE {Id} = ?3
                RETURNING {projection}
            "#,
            projection = User::projection(),
        ),
        params![osm_id, osm_username, id],
        User::mapper(),
    )
    .map_err(Into::into)
}

#[allow(dead_code)]
pub fn set_deleted_at(
    id: i64,
    deleted_at: Option<OffsetDateTime>,
    conn: &Connection,
) -> Result<User> {
    match deleted_at {
        Some(deleted_at) => {
            conn.execute(
                &format!(
                    r#"
                        UPDATE {TABLE}
                        SET {DeletedAt} = ?2
                        WHERE {Id} = ?1
                    "#,
                ),
                params![id, deleted_at.format(&Rfc3339)?],
            )?;
        }
        None => {
            conn.execute(
                &format!(
                    r#"
                        UPDATE {TABLE}
                        SET {DeletedAt} = NULL
                        WHERE {Id} = ?1
                    "#,
                ),
                params![id],
            )?;
        }
    };
    select_by_id(id, conn)
}

pub fn set_geofence(id: i64, geofence: &[i64], conn: &Connection) -> Result<User> {
    let geofence: String = geofence
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    conn.query_row(
        &format!(
            r#"
                UPDATE {TABLE}
                SET {Geofence} = ?1
                WHERE {Id} = ?2
                RETURNING {projection}
            "#,
            projection = User::projection(),
        ),
        params![geofence, id],
        User::mapper(),
    )
    .map_err(Into::into)
}

/// Non-deleted users holding an admin, event_manager or area_manager role whose
/// geofence includes `area_id`.
pub fn select_admins_by_geofence_area_id(area_id: i64, conn: &Connection) -> Result<Vec<User>> {
    conn.prepare(&format!(
        r#"
            SELECT {projection}
            FROM {TABLE}
            WHERE {DeletedAt} IS NULL
              AND EXISTS (
                  SELECT 1 FROM json_each({TABLE}.{Roles})
                  WHERE json_each.value IN ('admin', 'event_manager', 'area_manager')
              )
              AND instr(
                  ',' || replace({Geofence}, ' ', '') || ',',
                  ',' || ?1 || ','
              ) > 0
            ORDER BY {Name} COLLATE NOCASE
        "#,
        projection = User::projection(),
    ))?
    .query_map(params![area_id], User::mapper())?
    .collect::<Result<Vec<_>, _>>()
    .map_err(Into::into)
}

pub struct UserStats {
    pub total: i64,
    pub new_1d: i64,
    pub new_1m: i64,
}

pub fn select_user_stats(conn: &Connection) -> Result<UserStats> {
    let total: i64 = conn.query_row(&format!(r#"SELECT COUNT(*) FROM {TABLE}"#), [], |row| {
        row.get(0)
    })?;

    let new_1d: i64 = conn.query_row(
        &format!(
            r#"
                SELECT COUNT(*) FROM {TABLE}
                WHERE {CreatedAt} >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 day')
            "#
        ),
        [],
        |row| row.get(0),
    )?;

    let new_1m: i64 = conn.query_row(
        &format!(
            r#"
                SELECT COUNT(*) FROM {TABLE}
                WHERE {CreatedAt} >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 month')
            "#
        ),
        [],
        |row| row.get(0),
    )?;

    Ok(UserStats {
        total,
        new_1d,
        new_1m,
    })
}

#[cfg(test)]
mod test {
    use super::schema::Role;
    use crate::{db::main::test::conn, Result};

    #[test]
    fn insert() -> Result<()> {
        let admin_name = "name";
        let admin_pwd = "pwd";
        let conn = conn();
        let admin_id = super::insert(admin_name, admin_pwd, &conn)?.id;
        let res_admin = super::select_by_id(admin_id, &conn)?;
        assert_eq!(admin_id, res_admin.id);
        assert_eq!(admin_name, res_admin.name);
        assert_eq!(admin_pwd, res_admin.password);
        Ok(())
    }

    #[test]
    fn insert_rejects_case_insensitive_duplicate_name() -> Result<()> {
        let conn = conn();
        super::insert("foobar", "pwd", &conn)?;
        match super::insert("FooBar", "pwd", &conn) {
            Err(e) => assert!(e.is_name_taken()),
            Ok(_) => panic!("expected case-insensitive duplicate to be rejected"),
        }
        Ok(())
    }

    #[test]
    fn database_rejects_case_insensitive_duplicate_name() -> Result<()> {
        let conn = conn();
        super::insert("foobar", "pwd", &conn)?;
        let res = conn.execute(
            r#"INSERT INTO "user" (name, password) VALUES ('FooBar', 'pwd')"#,
            [],
        );
        assert!(res.is_err());
        Ok(())
    }

    #[test]
    fn set_name_rejects_case_insensitive_duplicate_of_another_user() -> Result<()> {
        let conn = conn();
        super::insert("foobar", "pwd", &conn)?;
        let other = super::insert("other", "pwd", &conn)?;
        match super::set_name(other.id, "FooBar", &conn) {
            Err(e) => assert!(e.is_name_taken()),
            Ok(_) => panic!("expected case-insensitive duplicate to be rejected"),
        }
        Ok(())
    }

    #[test]
    fn set_name_allows_changing_own_name_casing() -> Result<()> {
        let conn = conn();
        let user = super::insert("FooBar", "pwd", &conn)?;
        let updated = super::set_name(user.id, "foobar", &conn)?;
        assert_eq!(updated.name, "foobar");
        Ok(())
    }

    #[test]
    fn select_all() -> Result<()> {
        let conn = conn();
        let admin_1_id = super::insert("name_1", "pwd_1", &conn)?.id;
        let admin_2_id = super::insert("name_2", "pwd_2", &conn)?.id;
        let query_res = super::select_all(&conn)?;
        assert_eq!(2, query_res.len());
        assert_eq!(admin_1_id, query_res.first().unwrap().id);
        assert_eq!(admin_2_id, query_res.last().unwrap().id);
        Ok(())
    }

    #[test]
    fn select_by_id() -> Result<()> {
        let conn = conn();
        let admin_id = super::insert("name", "pwd", &conn)?.id;
        let res_admin = super::select_by_id(admin_id, &conn)?;
        assert_eq!(admin_id, res_admin.id);
        Ok(())
    }

    #[test]
    fn select_by_ids() -> Result<()> {
        let conn = conn();
        let first = super::insert("name_1", "pwd", &conn)?.id;
        let second = super::insert("name_2", "pwd", &conn)?.id;
        let third = super::insert("name_3", "pwd", &conn)?.id;

        let res = super::select_by_ids(&[first, third], &conn)?;
        let ids: Vec<i64> = res.iter().map(|it| it.id).collect();
        assert_eq!(2, ids.len());
        assert!(ids.contains(&first));
        assert!(ids.contains(&third));
        assert!(!ids.contains(&second));

        assert!(super::select_by_ids(&[], &conn)?.is_empty());
        Ok(())
    }

    #[test]
    fn select_by_name() -> Result<()> {
        let admin_name = "admin_1";
        let conn = conn();
        let admin_id = super::insert(admin_name, "", &conn)?.id;
        let res_admin = super::select_by_name(admin_name, &conn)?;
        assert_eq!(admin_id, res_admin.id);
        assert_eq!(admin_name, res_admin.name);
        Ok(())
    }

    #[test]
    fn select_by_name_is_case_insensitive() -> Result<()> {
        let conn = conn();
        let admin_id = super::insert("john", "", &conn)?.id;
        for name in ["john", "John", "JOHN"] {
            let res = super::select_by_name(name, &conn)?;
            assert_eq!(admin_id, res.id);
            assert_eq!("john", res.name);
        }
        Ok(())
    }

    #[test]
    fn select_by_name_like_matches_substring_case_insensitively() -> Result<()> {
        let conn = conn();
        let nathan = super::insert("Nathan", "", &conn)?.id;
        let natasha = super::insert("natasha", "", &conn)?.id;
        super::insert("bob", "", &conn)?;

        let res = super::select_by_name_like("na", 10, &conn)?;
        let ids: Vec<i64> = res.iter().map(|it| it.id).collect();
        assert_eq!(2, ids.len());
        assert!(ids.contains(&nathan));
        assert!(ids.contains(&natasha));
        Ok(())
    }

    #[test]
    fn select_by_name_like_escapes_wildcards() -> Result<()> {
        let conn = conn();
        super::insert("alice", "", &conn)?;
        // `%` must be treated as a literal, not a wildcard matching every user.
        assert!(super::select_by_name_like("%", 10, &conn)?.is_empty());
        Ok(())
    }

    #[test]
    fn select_by_name_like_respects_limit_and_orders_by_name() -> Result<()> {
        let conn = conn();
        super::insert("carol", "", &conn)?;
        super::insert("alice", "", &conn)?;
        super::insert("bob", "", &conn)?;

        let res = super::select_by_name_like("", 2, &conn)?;
        let names: Vec<&str> = res.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(vec!["alice", "bob"], names);
        Ok(())
    }

    #[test]
    fn select_by_name_like_excludes_deleted() -> Result<()> {
        use super::schema::{Columns, TABLE_NAME};
        let conn = conn();
        let deleted = super::insert("nat", "", &conn)?.id;
        conn.execute(
            &format!(
                r#"UPDATE {TABLE_NAME} SET {DeletedAt} = '2020-01-01T00:00:00Z' WHERE {Id} = ?1"#,
                DeletedAt = Columns::DeletedAt.as_ref(),
                Id = Columns::Id.as_ref(),
            ),
            rusqlite::params![deleted],
        )?;
        assert!(super::select_by_name_like("nat", 10, &conn)?.is_empty());
        Ok(())
    }

    #[test]
    fn select_by_npub() -> Result<()> {
        let conn = conn();
        let npub_value = "npub1test123";
        let admin_id = super::insert("name", "pwd", &conn)?.id;
        super::set_npub(admin_id, Some(npub_value.to_string()), &conn)?;
        let res_admin = super::select_by_npub(npub_value, &conn)?;
        assert_eq!(admin_id, res_admin.unwrap().id);
        Ok(())
    }

    #[test]
    fn set_display_name() -> Result<()> {
        let conn = conn();
        let user = super::insert("name", "pwd", &conn)?;
        assert_eq!(user.display_name, None);
        let updated = super::set_display_name(user.id, Some("Alice".into()), &conn)?;
        assert_eq!(updated.display_name.as_deref(), Some("Alice"));
        let cleared = super::set_display_name(user.id, None, &conn)?;
        assert_eq!(cleared.display_name, None);
        Ok(())
    }

    #[test]
    fn set_roles() -> Result<()> {
        let conn = conn();
        let admin_id = super::insert("name", "pwd", &conn)?.id;
        let roles = vec![Role::User, Role::Admin];
        super::set_roles(admin_id, &roles, &conn)?;
        assert_eq!(roles, super::select_by_id(admin_id, &conn)?.roles,);
        Ok(())
    }

    #[test]
    fn set_saved_places() -> Result<()> {
        let conn = conn();
        let admin_id = super::insert("name", "pwd", &conn)?.id;
        let saved_places = vec![1, 2, 3];
        super::set_saved_places(admin_id, &saved_places, &conn)?;
        assert_eq!(
            saved_places,
            super::select_by_id(admin_id, &conn)?.saved_places
        );
        Ok(())
    }

    #[test]
    fn set_saved_areas() -> Result<()> {
        let conn = conn();
        let admin_id = super::insert("name", "pwd", &conn)?.id;
        let saved_areas = vec![10, 20, 30];
        super::set_saved_areas(admin_id, &saved_areas, &conn)?;
        assert_eq!(
            saved_areas,
            super::select_by_id(admin_id, &conn)?.saved_areas
        );
        Ok(())
    }

    #[test]
    fn set_npub() -> Result<()> {
        let conn = conn();
        let admin_id = super::insert("name", "pwd", &conn)?;
        let npub_value = "npub1test123";
        super::set_npub(admin_id.id, Some(npub_value.to_string()), &conn)?;
        assert_eq!(
            Some(npub_value.to_string()),
            super::select_by_id(admin_id.id, &conn)?.npub
        );
        Ok(())
    }

    #[test]
    fn set_npub_null() -> Result<()> {
        let conn = conn();
        let admin_id = super::insert("name", "pwd", &conn)?;
        super::set_npub(admin_id.id, Some("npub1test123".to_string()), &conn)?;
        super::set_npub(admin_id.id, None, &conn)?;
        assert_eq!(None, super::select_by_id(admin_id.id, &conn)?.npub);
        Ok(())
    }

    #[test]
    fn insert_with_osm_and_select_by_osm_id() -> Result<()> {
        let conn = conn();
        let user =
            super::insert_with_osm("mapper", "pwd", 123, Some("Mapper"), &[Role::User], &conn)?;
        assert_eq!(user.osm_id, Some(123));
        assert_eq!(user.osm_username.as_deref(), Some("Mapper"));
        assert_eq!(
            super::select_by_osm_id(123, &conn)?.map(|u| u.id),
            Some(user.id)
        );
        assert!(super::select_by_osm_id(456, &conn)?.is_none());
        Ok(())
    }

    #[test]
    fn set_osm_sets_and_clears_link() -> Result<()> {
        let conn = conn();
        let user = super::insert("mapper", "pwd", &conn)?;
        let updated = super::set_osm(user.id, Some(42), Some("Mapper".into()), &conn)?;
        assert_eq!(updated.osm_id, Some(42));
        assert_eq!(updated.osm_username.as_deref(), Some("Mapper"));
        let cleared = super::set_osm(user.id, None, None, &conn)?;
        assert_eq!(cleared.osm_id, None);
        assert_eq!(cleared.osm_username, None);
        Ok(())
    }

    #[test]
    fn osm_id_is_unique_across_users() -> Result<()> {
        let conn = conn();
        super::insert_with_osm("first", "pwd", 1, None, &[Role::User], &conn)?;
        let result = super::insert_with_osm("second", "pwd", 1, None, &[Role::User], &conn);
        match result {
            Err(e) => assert!(e.is_unique_violation_on("user.osm_id")),
            Ok(_) => panic!("expected duplicate osm_id to be rejected"),
        }
        Ok(())
    }

    #[test]
    fn set_geofence() -> Result<()> {
        let conn = conn();
        let admin_id = super::insert("name", "pwd", &conn)?.id;
        let geofence = vec![1, 5, 14];
        super::set_geofence(admin_id, &geofence, &conn)?;
        assert_eq!(geofence, super::select_by_id(admin_id, &conn)?.geofence);

        let empty: Vec<i64> = vec![];
        super::set_geofence(admin_id, &empty, &conn)?;
        assert!(super::select_by_id(admin_id, &conn)?.geofence.is_empty());
        Ok(())
    }
}
