use super::{blocking_queries, schema::Role, schema::User};
use crate::Result;
use deadpool_sqlite::Pool;

pub async fn insert(
    name: impl Into<String>,
    password: impl Into<String>,
    pool: &Pool,
) -> Result<User> {
    let name = name.into();
    let password = password.into();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::insert(&name, &password, conn))
        .await?
}

/// Insert a user with `npub` and `roles` set in a single statement.
///
/// There is no UNIQUE index on `user.npub` yet, so this does not by itself
/// reject a duplicate npub — uniqueness is enforced at the call sites (the
/// NIP-98 sign-in handler selects by npub first; the identity-link endpoint
/// checks for conflicts). The insert still sets `npub` and `roles`
/// atomically, so a row is never visible with empty roles. If a partial
/// unique index on `user.npub` is added later, a concurrent duplicate insert
/// would additionally fail here with a SQLite UNIQUE violation, which
/// `create_or_recover` already treats as the lost-race recovery path.
pub async fn insert_with_npub(
    name: impl Into<String>,
    password: impl Into<String>,
    npub: impl Into<String>,
    roles: &[Role],
    pool: &Pool,
) -> Result<User> {
    let name = name.into();
    let password = password.into();
    let npub = npub.into();
    let roles = roles.to_vec();
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::insert_with_npub(&name, &password, &npub, &roles, conn)
        })
        .await?
}

pub async fn insert_with_osm(
    name: impl Into<String>,
    password: impl Into<String>,
    osm_id: i64,
    osm_username: Option<String>,
    roles: &[Role],
    pool: &Pool,
) -> Result<User> {
    let name = name.into();
    let password = password.into();
    let roles = roles.to_vec();
    pool.get()
        .await?
        .interact(move |conn| {
            blocking_queries::insert_with_osm(
                &name,
                &password,
                osm_id,
                osm_username.as_deref(),
                &roles,
                conn,
            )
        })
        .await?
}

pub async fn select_by_id(id: i64, pool: &Pool) -> Result<User> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_id(id, conn))
        .await?
}

pub async fn select_by_ids(ids: &[i64], pool: &Pool) -> Result<Vec<User>> {
    let ids = ids.to_vec();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_ids(&ids, conn))
        .await?
}

pub async fn select_by_name(name: impl Into<String>, pool: &Pool) -> Result<User> {
    let name = name.into();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_name(&name, conn))
        .await?
}

pub async fn select_by_name_like(
    query: impl Into<String>,
    limit: i64,
    pool: &Pool,
) -> Result<Vec<User>> {
    let query = query.into();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_name_like(&query, limit, conn))
        .await?
}

pub async fn select_by_npub(npub: impl Into<String>, pool: &Pool) -> Result<Option<User>> {
    let npub = npub.into();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_npub(&npub, conn))
        .await?
}

pub async fn select_by_osm_id(osm_id: i64, pool: &Pool) -> Result<Option<User>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_by_osm_id(osm_id, conn))
        .await?
}

pub async fn set_password(id: i64, password: impl Into<String>, pool: &Pool) -> Result<usize> {
    let password = password.into();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_password(id, password, conn))
        .await?
}

pub async fn set_name(id: i64, name: impl Into<String>, pool: &Pool) -> Result<User> {
    let name = name.into();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_name(id, &name, conn))
        .await?
}

pub async fn set_display_name(id: i64, display_name: Option<String>, pool: &Pool) -> Result<User> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_display_name(id, display_name, conn))
        .await?
}

pub async fn set_roles(admin_id: i64, roles: &[Role], pool: &Pool) -> Result<User> {
    let roles = roles.to_vec();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_roles(admin_id, &roles, conn))
        .await?
}

#[allow(dead_code)]
pub async fn set_saved_places(id: i64, saved_places: &[i64], pool: &Pool) -> Result<User> {
    let saved_places = saved_places.to_vec();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_saved_places(id, &saved_places, conn))
        .await?
}

#[allow(dead_code)]
pub async fn set_saved_areas(id: i64, saved_areas: &[i64], pool: &Pool) -> Result<User> {
    let saved_areas = saved_areas.to_vec();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_saved_areas(id, &saved_areas, conn))
        .await?
}

pub async fn set_npub(id: i64, npub: Option<String>, pool: &Pool) -> Result<User> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_npub(id, npub, conn))
        .await?
}

pub async fn set_osm(
    id: i64,
    osm_id: Option<i64>,
    osm_username: Option<String>,
    pool: &Pool,
) -> Result<User> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_osm(id, osm_id, osm_username, conn))
        .await?
}

#[allow(dead_code)]
pub async fn set_deleted_at(
    id: i64,
    deleted_at: Option<time::OffsetDateTime>,
    pool: &Pool,
) -> Result<User> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_deleted_at(id, deleted_at, conn))
        .await?
}

pub async fn set_geofence(id: i64, geofence: &[i64], pool: &Pool) -> Result<User> {
    let geofence = geofence.to_vec();
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::set_geofence(id, &geofence, conn))
        .await?
}

pub async fn select_admins_by_geofence_area_id(area_id: i64, pool: &Pool) -> Result<Vec<User>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_admins_by_geofence_area_id(area_id, conn))
        .await?
}

pub async fn select_user_stats(pool: &Pool) -> Result<blocking_queries::UserStats> {
    pool.get()
        .await?
        .interact(|conn| blocking_queries::select_user_stats(conn))
        .await?
}
