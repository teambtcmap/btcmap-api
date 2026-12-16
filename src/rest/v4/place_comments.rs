use crate::db;
use crate::db::main::conf::schema::Conf;
use crate::db::main::element_comment::schema::ElementComment;
use crate::db::main::user::schema::Role;
use crate::db::main::MainPool;
use crate::rest::auth::Auth;
use crate::rest::error::RestApiError;
use crate::rest::error::RestResult;
use crate::rest::v4::Nullable;
use crate::service;
use crate::Error;
use actix_web::delete;
use actix_web::get;
use actix_web::patch;
use actix_web::post;
use actix_web::web::Data;
use actix_web::web::Json;
use actix_web::web::Path;
use actix_web::web::Query;
use serde::Deserialize;
use serde::Serialize;
use time::OffsetDateTime;

#[derive(Deserialize)]
pub struct Args {
    #[serde(default = "default_updated_since")]
    #[serde(with = "time::serde::rfc3339")]
    updated_since: OffsetDateTime,
    #[serde(default = "default_limit")]
    limit: i64,
    #[serde(default = "default_include_deleted")]
    include_deleted: bool,
}

const fn default_updated_since() -> OffsetDateTime {
    OffsetDateTime::UNIX_EPOCH
}

const fn default_limit() -> i64 {
    i64::MAX
}

const fn default_include_deleted() -> bool {
    false
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export, rename = "PlaceCommentListItem")]
pub struct Item {
    #[ts(type = "number")]
    pub id: i64,
    #[ts(type = "number")]
    pub place_id: i64,
    pub text: String,
    pub anonymous: bool,
    /// Present only for public comments that were posted by an authenticated
    /// user. Omitted for anonymous comments and legacy rows without an author.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub user_id: Option<i64>,
    #[serde(with = "time::serde::rfc3339")]
    #[ts(type = "string")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[ts(type = "string")]
    pub updated_at: OffsetDateTime,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(with = "time::serde::rfc3339::option")]
    #[ts(optional, type = "string")]
    pub deleted_at: Option<OffsetDateTime>,
}

impl From<ElementComment> for Item {
    fn from(val: ElementComment) -> Self {
        let user_id = if val.anonymous { None } else { val.user_id };
        Item {
            id: val.id,
            place_id: val.element_id,
            text: val.comment,
            anonymous: val.anonymous,
            user_id,
            created_at: val.created_at,
            updated_at: val.updated_at,
            deleted_at: val.deleted_at,
        }
    }
}

impl From<ElementComment> for Json<Item> {
    fn from(val: ElementComment) -> Self {
        Json(val.into())
    }
}

#[get("")]
pub async fn get(args: Query<Args>, pool: Data<MainPool>) -> Result<Json<Vec<Item>>, Error> {
    let items = db::main::element_comment::queries::select_updated_since(
        args.updated_since,
        args.include_deleted,
        Some(args.limit),
        &pool,
    )
    .await?;
    Ok(Json(items.into_iter().map(|it| it.into()).collect()))
}

#[derive(Deserialize)]
pub struct SearchArgs {
    #[serde(default)]
    include_deleted: bool,
    #[serde(default, alias = "areas", alias = "area_id")]
    area_ids: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

fn parse_area_ids(raw: Option<&str>) -> Result<Vec<i64>, RestApiError> {
    let mut ids = Vec::new();
    let Some(raw) = raw else {
        return Ok(ids);
    };
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let id = part.parse::<i64>().map_err(|_| {
            RestApiError::invalid_input("area_ids must be a comma-separated list of integers")
        })?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

fn is_comment_moderator(auth: &Auth) -> bool {
    auth.effective_roles()
        .iter()
        .any(|role| matches!(role, Role::Admin | Role::Root | Role::AreaManager))
}

/// `GET /v4/place-comments/search`
///
/// Moderation search available to admins, roots and area managers. Local
/// moderators with a geofence only see comments on places inside their
/// fenced areas. Supports filtering by one or more comma-separated area ids,
/// including soft-deleted comments, and offset/limit paging.
#[get("/search")]
pub async fn search(
    auth: Auth,
    args: Query<SearchArgs>,
    pool: Data<MainPool>,
) -> RestResult<Vec<Item>> {
    let user = auth.user.as_ref().ok_or_else(RestApiError::unauthorized)?;
    if !is_comment_moderator(&auth) {
        return Err(RestApiError::forbidden());
    }

    let requested_areas = parse_area_ids(args.area_ids.as_deref())?;
    if !user.geofence.is_empty() {
        for area_id in &requested_areas {
            if !user.geofence.contains(area_id) {
                return Err(RestApiError::forbidden());
            }
        }
    }
    let area_filter = if !requested_areas.is_empty() {
        Some(requested_areas)
    } else if !user.geofence.is_empty() {
        Some(user.geofence.clone())
    } else {
        None
    };

    let limit = args.limit.unwrap_or(100).clamp(1, 500);
    let offset = args.offset.unwrap_or(0).max(0);
    let items = db::main::element_comment::queries::search(
        args.include_deleted,
        area_filter,
        limit,
        offset,
        &pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;
    Ok(Json(items.into_iter().map(Item::from).collect()))
}

#[get("{id}")]
pub async fn get_by_id(id: Path<i64>, pool: Data<MainPool>) -> RestResult<Item> {
    let comment = db::main::element_comment::queries::select_by_id(*id, &pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;
    if comment.pending_payment {
        return Err(RestApiError::not_found());
    }
    Ok(Json(comment.into()))
}

/// `GET /v4/users/me/comments`
///
/// Lists every comment belonging to the authenticated user, including
/// anonymous ones. Supports `updated_since`/`include_deleted`/`limit` so a
/// client can cache and incrementally refresh its own comments.
#[get("/me/comments")]
pub async fn get_me(auth: Auth, args: Query<Args>, pool: Data<MainPool>) -> RestResult<Vec<Item>> {
    let user = auth.user.ok_or_else(RestApiError::unauthorized)?;
    let items = db::main::element_comment::queries::select_by_user_id(
        user.id,
        args.updated_since,
        args.include_deleted,
        Some(args.limit),
        &pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;
    Ok(Json(items.into_iter().map(Item::from).collect()))
}

/// `DELETE /v4/place-comments/{id}`
///
/// Soft-deletes the caller's own comment. Admin and root users may also
/// moderate comments authored by others, constrained by their geofence when
/// set. The row is retained with `deleted_at` set and `updated_at` bumped so
/// sync clients can evict it.
#[delete("{id}")]
pub async fn delete(auth: Auth, id: Path<i64>, pool: Data<MainPool>) -> RestResult<Item> {
    let user = auth.user.as_ref().ok_or_else(RestApiError::unauthorized)?;
    let id = id.into_inner();
    let existing = db::main::element_comment::queries::select_by_id(id, &pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;
    if existing.pending_payment || existing.deleted_at.is_some() {
        return Err(RestApiError::not_found());
    }

    let element = db::main::element::queries::select_by_id(existing.element_id, &pool)
        .await
        .map_err(|_| RestApiError::database())?;

    let is_owner = existing.user_id == Some(user.id);
    if !is_owner {
        if !is_comment_moderator(&auth) {
            return Err(RestApiError::not_found());
        }
        service::geofence::check(user, element.lat(), element.lon(), &pool)
            .await
            .map_err(|_| RestApiError::forbidden())?;
    }

    let comment = db::main::element_comment::queries::set_deleted_at(
        id,
        Some(OffsetDateTime::now_utc()),
        &pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;
    service::comment::refresh_comment_count_tag(&element, &pool)
        .await
        .map_err(|_| RestApiError::database())?;
    Ok(Json(comment.into()))
}

#[derive(Deserialize, ts_rs::TS)]
#[ts(export, rename = "PatchPlaceCommentArgs")]
pub struct PatchArgs {
    #[serde(default)]
    #[ts(optional)]
    pub anonymous: Option<bool>,
    /// Set to `null` to un-delete a soft-deleted comment. Omit to leave the
    /// deletion state unchanged.
    #[serde(default)]
    #[ts(optional, type = "string | null")]
    pub deleted_at: Nullable<String>,
}

async fn restore_comment(
    auth: &Auth,
    id: i64,
    pool: &MainPool,
) -> Result<ElementComment, RestApiError> {
    let user = auth.user.as_ref().ok_or_else(RestApiError::unauthorized)?;
    let existing = db::main::element_comment::queries::select_by_id(id, pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;

    if existing.pending_payment {
        return Err(RestApiError::not_found());
    }

    let is_owner = existing.user_id == Some(user.id);
    if !is_owner {
        if !is_comment_moderator(auth) {
            return Err(RestApiError::not_found());
        }
        let element = db::main::element::queries::select_by_id(existing.element_id, pool)
            .await
            .map_err(|_| RestApiError::database())?;
        service::geofence::check(user, element.lat(), element.lon(), pool)
            .await
            .map_err(|_| RestApiError::forbidden())?;
    }

    if existing.deleted_at.is_none() {
        return Ok(existing);
    }
    let comment = db::main::element_comment::queries::set_deleted_at(id, None, pool)
        .await
        .map_err(|_| RestApiError::database())?;
    let element = db::main::element::queries::select_by_id(comment.element_id, pool)
        .await
        .map_err(|_| RestApiError::database())?;
    service::comment::refresh_comment_count_tag(&element, pool)
        .await
        .map_err(|_| RestApiError::database())?;
    Ok(comment)
}

/// `PATCH /v4/place-comments/{id}`
///
/// Lets the author change a comment's anonymity, and lets moderators restore
/// soft-deleted comments (including ones they do not own) via
/// `deleted_at: null`. Changing a field bumps `updated_at`, so incremental
/// sync clients receive the new state.
#[patch("{id}")]
pub async fn patch(
    auth: Auth,
    id: Path<i64>,
    args: Json<PatchArgs>,
    pool: Data<MainPool>,
) -> RestResult<Item> {
    let user = auth.user.as_ref().ok_or_else(RestApiError::unauthorized)?;
    let id = id.into_inner();
    let args = args.into_inner();
    let has_deleted_at = args.deleted_at.0.is_some();
    let clear_deleted = matches!(args.deleted_at.0, Some(None));
    if matches!(args.deleted_at.0, Some(Some(_))) {
        return Err(RestApiError::invalid_input(
            "deleted_at can only be cleared with null",
        ));
    }
    if args.anonymous.is_none() && !has_deleted_at {
        return Err(RestApiError::invalid_input(
            "Provide anonymous and/or deleted_at",
        ));
    }

    let existing = db::main::element_comment::queries::select_by_id(id, &pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;

    if let Some(anonymous) = args.anonymous {
        if existing.pending_payment
            || (!clear_deleted && existing.deleted_at.is_some())
            || existing.user_id != Some(user.id)
        {
            return Err(RestApiError::not_found());
        }
        // Apply the restore first when both fields are supplied, so the
        // anonymity update happens on the restored row.
        if clear_deleted {
            restore_comment(&auth, id, &pool).await?;
        }
        let comment = db::main::element_comment::queries::set_anonymous(id, anonymous, &pool)
            .await
            .map_err(|_| RestApiError::database())?;
        return Ok(Json(comment.into()));
    }

    if clear_deleted {
        let comment = restore_comment(&auth, id, &pool).await?;
        return Ok(Json(comment.into()));
    }

    Ok(Json(existing.into()))
}

/// `POST /v4/place-comments/{id}/restore`
///
/// Restores a soft-deleted comment. The author may restore their own comment;
/// admins, roots and area managers may also restore comments by others within
/// their geofence.
#[post("{id}/restore")]
pub async fn restore(auth: Auth, id: Path<i64>, pool: Data<MainPool>) -> RestResult<Item> {
    let comment = restore_comment(&auth, id.into_inner(), &pool).await?;
    Ok(Json(comment.into()))
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export, rename = "PlaceCommentQuote")]
pub struct Quote {
    /// The price that applies to the caller: the admin price for an admin or
    /// root token, the regular comment price otherwise.
    #[ts(type = "number")]
    pub quote_sat: i64,
    /// The discounted comment price for admins and roots.
    #[ts(type = "number")]
    pub admin_quote_sat: i64,
}

fn comment_price_sat(conf: &Conf, is_admin: bool) -> i64 {
    if is_admin {
        conf.paywall_add_element_comment_admin_price_sat
    } else {
        conf.paywall_add_element_comment_price_sat
    }
}

#[get("/quote")]
pub async fn get_quote(auth: Auth, conf: Data<Conf>) -> RestResult<Quote> {
    Ok(Json(Quote {
        quote_sat: comment_price_sat(&conf, auth.is_admin()),
        admin_quote_sat: conf.paywall_add_element_comment_admin_price_sat,
    }))
}

#[derive(Deserialize, ts_rs::TS)]
#[ts(export, rename = "PostPlaceCommentArgs")]
pub struct PostArgs {
    pub place_id: String,
    pub comment: String,
    /// Publish without exposing the author. Defaults to `true` when omitted.
    /// The author's user id is still recorded for authorized requests.
    #[serde(default)]
    #[ts(optional)]
    pub anonymous: Option<bool>,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export, rename = "PostPlaceCommentResponse")]
pub struct PostResponse {
    pub invoice_id: String,
    pub invoice: String,
}

#[post("")]
pub async fn post(
    auth: Auth,
    args: Json<PostArgs>,
    conf: Data<Conf>,
    pool: Data<MainPool>,
) -> RestResult<PostResponse> {
    if args.comment.trim().is_empty() {
        return Err(RestApiError::invalid_input("Comment cannot be empty"));
    }

    let element = db::main::element::queries::select_by_id_or_osm_id(&args.place_id, &pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;
    let anonymous = args.anonymous.unwrap_or(true);
    let user_id = auth.user.as_ref().map(|user| user.id);
    let comment = db::main::element_comment::queries::insert_pending(
        element.id,
        &args.comment,
        user_id,
        anonymous,
        &pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;
    let invoice = service::invoice::create(
        "lnd",
        format!("element_comment:{}:publish", comment.id),
        comment_price_sat(&conf, auth.is_admin()),
        &pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;
    Ok(Json(PostResponse {
        invoice_id: invoice.uuid,
        invoice: invoice.payment_request,
    }))
}

#[cfg(test)]
mod test {
    use crate::db;
    use crate::db::main::conf::schema::Conf;
    use crate::db::main::user::schema::Role;
    use crate::rest::error::RestApiError;
    use crate::rest::error::RestResult;
    use crate::service::overpass::OverpassElement;
    use actix_web::http::header;
    use actix_web::http::header::ContentType;
    use actix_web::http::StatusCode;
    use actix_web::post;
    use actix_web::test::TestRequest;
    use actix_web::web::scope;
    use actix_web::web::Data;
    use actix_web::web::Json;
    use actix_web::{test, App};
    use time::OffsetDateTime;

    fn test_conf() -> Conf {
        Conf {
            paywall_add_element_comment_price_sat: 500,
            paywall_add_element_comment_admin_price_sat: 1,
            ..Conf::default()
        }
    }

    #[test]
    async fn quote_returns_regular_and_admin_prices_for_anonymous() -> crate::Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(test_conf()))
                .service(scope("/place-comments").service(super::get_quote)),
        )
        .await;
        let req = TestRequest::get().uri("/place-comments/quote").to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res["quote_sat"], 500);
        assert_eq!(res["admin_quote_sat"], 1);
        Ok(())
    }

    #[test]
    async fn quote_uses_admin_price_for_admin_token() -> crate::Result<()> {
        let pool = crate::db::main::test::pool();
        let user = crate::db::main::user::queries::insert("admin", "", &pool).await?;
        crate::db::main::access_token::queries::insert(
            user.id,
            "".into(),
            "admin-secret".into(),
            vec![Role::Admin],
            &pool,
        )
        .await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(test_conf()))
                .app_data(Data::new(pool))
                .service(scope("/place-comments").service(super::get_quote)),
        )
        .await;
        let req = TestRequest::get()
            .insert_header((header::AUTHORIZATION, "Bearer admin-secret"))
            .uri("/place-comments/quote")
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res["quote_sat"], 1);
        assert_eq!(res["admin_quote_sat"], 1);
        Ok(())
    }

    #[test]
    async fn comment_price_uses_admin_price_only_for_admins() {
        let conf = test_conf();
        assert_eq!(super::comment_price_sat(&conf, false), 500);
        assert_eq!(super::comment_price_sat(&conf, true), 1);
    }

    #[test]
    async fn sync_exposes_anonymous_and_public_author() -> crate::Result<()> {
        let pool = db::main::test::pool();
        let user = db::main::user::queries::insert("alice", "", &pool).await?;
        let element = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let anonymous = db::main::element_comment::queries::insert(
            element.id,
            "anonymous",
            Some(user.id),
            true,
            &pool,
        )
        .await?;
        let public = db::main::element_comment::queries::insert(
            element.id,
            "public",
            Some(user.id),
            false,
            &pool,
        )
        .await?;
        let unattributed = db::main::element_comment::queries::insert(
            element.id,
            "public without author",
            None,
            false,
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new().app_data(Data::new(pool)).service(
                scope("/place-comments")
                    .service(super::get)
                    .service(super::get_by_id),
            ),
        )
        .await;

        let req = TestRequest::get().uri("/place-comments").to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        let find = |id: i64| {
            res.iter()
                .find(|item| item["id"].as_i64() == Some(id))
                .unwrap()
        };

        let anonymous_item = find(anonymous.id);
        assert_eq!(anonymous_item["anonymous"], true);
        assert!(anonymous_item.get("user_id").is_none());

        let public_item = find(public.id);
        assert_eq!(public_item["anonymous"], false);
        assert_eq!(public_item["user_id"].as_i64(), Some(user.id));

        let unattributed_item = find(unattributed.id);
        assert_eq!(unattributed_item["anonymous"], false);
        assert!(unattributed_item.get("user_id").is_none());

        let req = TestRequest::get()
            .uri(&format!("/place-comments/{}", public.id))
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res["anonymous"], false);
        assert_eq!(res["user_id"].as_i64(), Some(user.id));
        Ok(())
    }

    #[test]
    async fn patch_makes_comment_public_and_shows_up_in_sync() -> crate::Result<()> {
        let pool = db::main::test::pool();
        let user = db::main::user::queries::insert("alice", "", &pool).await?;
        db::main::access_token::queries::insert(
            user.id,
            "".into(),
            "secret".into(),
            vec![Role::User],
            &pool,
        )
        .await?;
        let element = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let comment = db::main::element_comment::queries::insert(
            element.id,
            "hello",
            Some(user.id),
            true,
            &pool,
        )
        .await?;
        let comment_id = comment.id;
        pool.get()
            .await?
            .interact(move |conn| {
                conn.execute(
                    "UPDATE element_comment SET updated_at = '2020-01-01T00:00:00.000Z' WHERE id = ?1",
                    rusqlite::params![comment_id],
                )?;
                Ok::<_, rusqlite::Error>(())
            })
            .await??;

        let app = test::init_service(
            App::new().app_data(Data::new(pool)).service(
                scope("/place-comments")
                    .service(super::get)
                    .service(super::get_by_id)
                    .service(super::patch),
            ),
        )
        .await;

        let req = TestRequest::patch()
            .uri(&format!("/place-comments/{}", comment.id))
            .insert_header(ContentType::json())
            .set_payload(r#"{"anonymous":false}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        let req = TestRequest::patch()
            .uri(&format!("/place-comments/{}", comment.id))
            .insert_header((header::AUTHORIZATION, "Bearer secret"))
            .insert_header(ContentType::json())
            .set_payload(r#"{"anonymous":false}"#.as_bytes())
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res["anonymous"], false);
        assert_eq!(res["user_id"].as_i64(), Some(user.id));
        assert!(res["updated_at"].as_str().unwrap() > "2020-01-01T00:00:00.000Z");

        let req = TestRequest::get()
            .uri("/place-comments?updated_since=2020-01-01T00%3A00%3A00Z")
            .to_request();
        let synced: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        let synced_comment = synced
            .iter()
            .find(|item| item["id"].as_i64() == Some(comment.id))
            .unwrap();
        assert_eq!(synced_comment["anonymous"], false);
        assert_eq!(synced_comment["user_id"].as_i64(), Some(user.id));
        Ok(())
    }

    async fn seed_user_with_token(
        pool: &db::main::MainPool,
        name: &str,
        secret: &str,
    ) -> crate::Result<i64> {
        seed_privileged_user_with_token(pool, name, secret, &[Role::User], &[]).await
    }

    async fn seed_privileged_user_with_token(
        pool: &db::main::MainPool,
        name: &str,
        secret: &str,
        roles: &[Role],
        geofence: &[i64],
    ) -> crate::Result<i64> {
        let user = db::main::user::queries::insert(name, "", pool).await?;
        db::main::user::queries::set_roles(user.id, roles, pool).await?;
        if !geofence.is_empty() {
            db::main::user::queries::set_geofence(user.id, geofence, pool).await?;
        }
        db::main::access_token::queries::insert(
            user.id,
            "".into(),
            secret.into(),
            roles.to_vec(),
            pool,
        )
        .await?;
        Ok(user.id)
    }

    fn phuket_area_tags() -> serde_json::Map<String, serde_json::Value> {
        let mut tags = db::main::area::schema::Area::mock_tags();
        tags.insert(
            "geo_json".into(),
            serde_json::json!({
                "type": "Feature",
                "properties": {},
                "geometry": {
                    "type": "Polygon",
                    "coordinates": [[
                        [98.21, 7.74],
                        [98.49, 7.74],
                        [98.35, 8.21],
                        [98.21, 7.74]
                    ]]
                }
            }),
        );
        tags
    }

    #[test]
    async fn search_requires_moderator() -> crate::Result<()> {
        let pool = db::main::test::pool();
        seed_user_with_token(&pool, "alice", "user-secret").await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/place-comments").service(super::search)),
        )
        .await;

        let req = TestRequest::get()
            .uri("/place-comments/search")
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        let req = TestRequest::get()
            .uri("/place-comments/search")
            .insert_header((header::AUTHORIZATION, "Bearer user-secret"))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        Ok(())
    }

    #[test]
    async fn search_filters_by_areas_deleted_and_paginates() -> crate::Result<()> {
        let pool = db::main::test::pool();
        seed_privileged_user_with_token(&pool, "admin", "admin-secret", &[Role::Admin], &[])
            .await?;
        let area1 =
            db::main::area::queries::insert(db::main::area::schema::Area::mock_tags(), &pool)
                .await?;
        let mut area2_tags = db::main::area::schema::Area::mock_tags();
        area2_tags.insert("url_alias".into(), serde_json::json!("other"));
        let area2 = db::main::area::queries::insert(area2_tags, &pool).await?;
        let element1 = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let element2 = db::main::element::queries::insert(OverpassElement::mock(2), &pool).await?;
        db::main::area_element::queries::insert(area1.id, element1.id, &pool).await?;
        db::main::area_element::queries::insert(area2.id, element2.id, &pool).await?;

        let c1 = db::main::element_comment::queries::insert(element1.id, "one", None, true, &pool)
            .await?;
        let c2 = db::main::element_comment::queries::insert(element1.id, "two", None, true, &pool)
            .await?;
        let c3 =
            db::main::element_comment::queries::insert(element2.id, "three", None, true, &pool)
                .await?;
        let c4 =
            db::main::element_comment::queries::insert(element2.id, "deleted", None, true, &pool)
                .await?;
        db::main::element_comment::queries::set_deleted_at(
            c4.id,
            Some(OffsetDateTime::now_utc()),
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/place-comments").service(super::search)),
        )
        .await;

        let req = TestRequest::get()
            .uri(&format!("/place-comments/search?area_ids={}", area1.id))
            .insert_header((header::AUTHORIZATION, "Bearer admin-secret"))
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        let ids: Vec<i64> = res.iter().map(|it| it["id"].as_i64().unwrap()).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&c1.id));
        assert!(ids.contains(&c2.id));

        let req = TestRequest::get()
            .uri(&format!(
                "/place-comments/search?area_ids={},{}&include_deleted=true",
                area1.id, area2.id
            ))
            .insert_header((header::AUTHORIZATION, "Bearer admin-secret"))
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        let ids: Vec<i64> = res.iter().map(|it| it["id"].as_i64().unwrap()).collect();
        assert_eq!(ids.len(), 4);
        assert!(ids.contains(&c3.id));
        assert!(ids.contains(&c4.id));

        let req = TestRequest::get()
            .uri(&format!(
                "/place-comments/search?area_ids={}&limit=1&offset=1",
                area1.id
            ))
            .insert_header((header::AUTHORIZATION, "Bearer admin-secret"))
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        Ok(())
    }

    #[test]
    async fn search_scopes_local_moderator_by_geofence() -> crate::Result<()> {
        let pool = db::main::test::pool();
        let area = db::main::area::queries::insert(phuket_area_tags(), &pool).await?;
        seed_privileged_user_with_token(
            &pool,
            "manager",
            "manager-secret",
            &[Role::AreaManager],
            &[area.id],
        )
        .await?;
        let inside_element = db::main::element::queries::insert(
            OverpassElement {
                lat: Some(7.98),
                lon: Some(98.33),
                ..OverpassElement::mock(1)
            },
            &pool,
        )
        .await?;
        let outside_element = db::main::element::queries::insert(
            OverpassElement {
                lat: Some(51.5),
                lon: Some(-0.1),
                ..OverpassElement::mock(2)
            },
            &pool,
        )
        .await?;
        let inside = db::main::element_comment::queries::insert(
            inside_element.id,
            "inside",
            None,
            true,
            &pool,
        )
        .await?;
        db::main::element_comment::queries::insert(
            outside_element.id,
            "outside",
            None,
            true,
            &pool,
        )
        .await?;
        db::main::area_element::queries::insert(area.id, inside_element.id, &pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool.clone()))
                .service(scope("/place-comments").service(super::search)),
        )
        .await;

        let req = TestRequest::get()
            .uri("/place-comments/search")
            .insert_header((header::AUTHORIZATION, "Bearer manager-secret"))
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        assert_eq!(res[0]["id"].as_i64(), Some(inside.id));

        let req = TestRequest::get()
            .uri("/place-comments/search?area_ids=999")
            .insert_header((header::AUTHORIZATION, "Bearer manager-secret"))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        Ok(())
    }

    #[test]
    async fn moderators_can_restore_deleted_comments() -> crate::Result<()> {
        let pool = db::main::test::pool();
        let owner_id = seed_user_with_token(&pool, "alice", "owner-secret").await?;
        seed_privileged_user_with_token(&pool, "admin", "admin-secret", &[Role::Admin], &[])
            .await?;
        seed_user_with_token(&pool, "bob", "other-secret").await?;
        let element = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let comment = db::main::element_comment::queries::insert(
            element.id,
            "hello",
            Some(owner_id),
            true,
            &pool,
        )
        .await?;
        db::main::element_comment::queries::set_deleted_at(
            comment.id,
            Some(OffsetDateTime::now_utc()),
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool.clone()))
                .service(scope("/place-comments").service(super::patch)),
        )
        .await;

        let req = TestRequest::patch()
            .uri(&format!("/place-comments/{}", comment.id))
            .insert_header((header::AUTHORIZATION, "Bearer other-secret"))
            .insert_header(ContentType::json())
            .set_payload(r#"{"deleted_at":null}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);

        let req = TestRequest::patch()
            .uri(&format!("/place-comments/{}", comment.id))
            .insert_header((header::AUTHORIZATION, "Bearer admin-secret"))
            .insert_header(ContentType::json())
            .set_payload(r#"{"deleted_at":null}"#.as_bytes())
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert!(res.get("deleted_at").is_none());
        let stored = db::main::element_comment::queries::select_by_id(comment.id, &pool).await?;
        assert!(stored.deleted_at.is_none());
        Ok(())
    }

    #[test]
    async fn restore_respects_geofence_and_post_route() -> crate::Result<()> {
        let pool = db::main::test::pool();
        let owner_id = seed_user_with_token(&pool, "alice", "owner-secret").await?;
        let area = db::main::area::queries::insert(phuket_area_tags(), &pool).await?;
        seed_privileged_user_with_token(
            &pool,
            "manager",
            "manager-secret",
            &[Role::AreaManager],
            &[area.id],
        )
        .await?;
        let outside_element = db::main::element::queries::insert(
            OverpassElement {
                lat: Some(51.5),
                lon: Some(-0.1),
                ..OverpassElement::mock(1)
            },
            &pool,
        )
        .await?;
        let inside_element = db::main::element::queries::insert(
            OverpassElement {
                lat: Some(7.98),
                lon: Some(98.33),
                ..OverpassElement::mock(2)
            },
            &pool,
        )
        .await?;
        let outside = db::main::element_comment::queries::insert(
            outside_element.id,
            "outside",
            Some(owner_id),
            true,
            &pool,
        )
        .await?;
        let inside = db::main::element_comment::queries::insert(
            inside_element.id,
            "inside",
            Some(owner_id),
            true,
            &pool,
        )
        .await?;
        for id in [outside.id, inside.id] {
            db::main::element_comment::queries::set_deleted_at(
                id,
                Some(OffsetDateTime::now_utc()),
                &pool,
            )
            .await?;
        }

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool.clone()))
                .service(scope("/place-comments").service(super::restore)),
        )
        .await;

        let req = TestRequest::post()
            .uri(&format!("/place-comments/{}/restore", outside.id))
            .insert_header((header::AUTHORIZATION, "Bearer manager-secret"))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        let req = TestRequest::post()
            .uri(&format!("/place-comments/{}/restore", inside.id))
            .insert_header((header::AUTHORIZATION, "Bearer manager-secret"))
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert!(res.get("deleted_at").is_none());
        Ok(())
    }

    #[test]
    async fn get_me_requires_auth() -> crate::Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(db::main::test::pool()))
                .service(scope("/users").service(super::get_me)),
        )
        .await;
        let req = TestRequest::get().uri("/users/me/comments").to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        Ok(())
    }

    #[test]
    async fn get_me_returns_only_own_comments() -> crate::Result<()> {
        let pool = db::main::test::pool();
        let user_id = seed_user_with_token(&pool, "alice", "secret").await?;
        let other_id = seed_user_with_token(&pool, "bob", "other").await?;
        let element = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let mine_anonymous = db::main::element_comment::queries::insert(
            element.id,
            "mine anonymous",
            Some(user_id),
            true,
            &pool,
        )
        .await?;
        let mine_public = db::main::element_comment::queries::insert(
            element.id,
            "mine public",
            Some(user_id),
            false,
            &pool,
        )
        .await?;
        let mine_deleted = db::main::element_comment::queries::insert(
            element.id,
            "mine deleted",
            Some(user_id),
            true,
            &pool,
        )
        .await?;
        db::main::element_comment::queries::set_deleted_at(
            mine_deleted.id,
            Some(OffsetDateTime::now_utc()),
            &pool,
        )
        .await?;
        db::main::element_comment::queries::insert(
            element.id,
            "theirs",
            Some(other_id),
            false,
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/users").service(super::get_me)),
        )
        .await;

        let req = TestRequest::get()
            .uri("/users/me/comments")
            .insert_header((header::AUTHORIZATION, "Bearer secret"))
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 2);
        let ids: Vec<i64> = res.iter().map(|it| it["id"].as_i64().unwrap()).collect();
        assert!(ids.contains(&mine_anonymous.id));
        assert!(ids.contains(&mine_public.id));
        assert!(!ids.contains(&mine_deleted.id));
        let public_item = res
            .iter()
            .find(|it| it["id"].as_i64() == Some(mine_public.id))
            .unwrap();
        assert_eq!(public_item["user_id"].as_i64(), Some(user_id));
        let anonymous_item = res
            .iter()
            .find(|it| it["id"].as_i64() == Some(mine_anonymous.id))
            .unwrap();
        assert_eq!(anonymous_item["anonymous"], true);
        assert!(anonymous_item.get("user_id").is_none());

        let req = TestRequest::get()
            .uri("/users/me/comments?include_deleted=true")
            .insert_header((header::AUTHORIZATION, "Bearer secret"))
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 3);
        assert!(res
            .iter()
            .any(|it| it["id"].as_i64() == Some(mine_deleted.id) && it["deleted_at"].is_string()));
        Ok(())
    }

    #[test]
    async fn delete_soft_deletes_own_comment() -> crate::Result<()> {
        let pool = db::main::test::pool();
        let user_id = seed_user_with_token(&pool, "alice", "secret").await?;
        let element = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let comment = db::main::element_comment::queries::insert(
            element.id,
            "hello",
            Some(user_id),
            true,
            &pool,
        )
        .await?;
        crate::service::comment::refresh_comment_count_tag(&element, &pool).await?;
        let comment_id = comment.id;
        pool.get()
            .await?
            .interact(move |conn| {
                conn.execute(
                    "UPDATE element_comment SET updated_at = '2020-01-01T00:00:00.000Z' WHERE id = ?1",
                    rusqlite::params![comment_id],
                )?;
                Ok::<_, rusqlite::Error>(())
            })
            .await??;

        let app = test::init_service(
            App::new().app_data(Data::new(pool.clone())).service(
                scope("/place-comments")
                    .service(super::get_by_id)
                    .service(super::delete),
            ),
        )
        .await;

        let req = TestRequest::delete()
            .uri(&format!("/place-comments/{}", comment.id))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        let req = TestRequest::delete()
            .uri(&format!("/place-comments/{}", comment.id))
            .insert_header((header::AUTHORIZATION, "Bearer secret"))
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert!(res["deleted_at"].is_string());

        let stored = db::main::element_comment::queries::select_by_id(comment.id, &pool).await?;
        assert!(stored.deleted_at.is_some());
        assert!(stored.updated_at > time::macros::datetime!(2020-01-01 00:00:00 UTC));
        let element = db::main::element::queries::select_by_id(element.id, &pool).await?;
        assert!(element.tags.get("comments").is_none());

        let req = TestRequest::delete()
            .uri(&format!("/place-comments/{}", comment.id))
            .insert_header((header::AUTHORIZATION, "Bearer secret"))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        Ok(())
    }

    #[test]
    async fn delete_allows_admin_moderation_of_other_users_comment() -> crate::Result<()> {
        let pool = db::main::test::pool();
        let owner_id = seed_user_with_token(&pool, "alice", "owner-secret").await?;
        seed_privileged_user_with_token(&pool, "admin", "admin-secret", &[Role::Admin], &[])
            .await?;
        let element = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let comment = db::main::element_comment::queries::insert(
            element.id,
            "hello",
            Some(owner_id),
            true,
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool.clone()))
                .service(scope("/place-comments").service(super::delete)),
        )
        .await;

        let req = TestRequest::delete()
            .uri(&format!("/place-comments/{}", comment.id))
            .insert_header((header::AUTHORIZATION, "Bearer admin-secret"))
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert!(res["deleted_at"].is_string());
        let stored = db::main::element_comment::queries::select_by_id(comment.id, &pool).await?;
        assert!(stored.deleted_at.is_some());
        Ok(())
    }

    #[test]
    async fn delete_moderation_respects_geofence() -> crate::Result<()> {
        let pool = db::main::test::pool();
        let owner_id = seed_user_with_token(&pool, "alice", "owner-secret").await?;
        let area = db::main::area::queries::insert(phuket_area_tags(), &pool).await?;
        seed_privileged_user_with_token(&pool, "admin", "admin-secret", &[Role::Admin], &[area.id])
            .await?;

        let inside_element = db::main::element::queries::insert(
            OverpassElement {
                lat: Some(7.98),
                lon: Some(98.33),
                ..OverpassElement::mock(1)
            },
            &pool,
        )
        .await?;
        let outside_element = db::main::element::queries::insert(
            OverpassElement {
                lat: Some(51.5),
                lon: Some(-0.1),
                ..OverpassElement::mock(2)
            },
            &pool,
        )
        .await?;
        let outside_comment = db::main::element_comment::queries::insert(
            outside_element.id,
            "outside",
            Some(owner_id),
            true,
            &pool,
        )
        .await?;
        let inside_comment = db::main::element_comment::queries::insert(
            inside_element.id,
            "inside",
            Some(owner_id),
            true,
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool.clone()))
                .service(scope("/place-comments").service(super::delete)),
        )
        .await;

        let req = TestRequest::delete()
            .uri(&format!("/place-comments/{}", outside_comment.id))
            .insert_header((header::AUTHORIZATION, "Bearer admin-secret"))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert!(
            db::main::element_comment::queries::select_by_id(outside_comment.id, &pool)
                .await?
                .deleted_at
                .is_none()
        );

        let req = TestRequest::delete()
            .uri(&format!("/place-comments/{}", inside_comment.id))
            .insert_header((header::AUTHORIZATION, "Bearer admin-secret"))
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert!(res["deleted_at"].is_string());
        Ok(())
    }

    #[test]
    async fn delete_rejects_other_users_comment() -> crate::Result<()> {
        let pool = db::main::test::pool();
        let owner_id = seed_user_with_token(&pool, "alice", "owner-secret").await?;
        seed_user_with_token(&pool, "bob", "other-secret").await?;
        let element = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let comment = db::main::element_comment::queries::insert(
            element.id,
            "hello",
            Some(owner_id),
            true,
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/place-comments").service(super::delete)),
        )
        .await;

        let req = TestRequest::delete()
            .uri(&format!("/place-comments/{}", comment.id))
            .insert_header((header::AUTHORIZATION, "Bearer other-secret"))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        Ok(())
    }

    #[test]
    async fn patch_rejects_other_users_comment() -> crate::Result<()> {
        let pool = db::main::test::pool();
        let owner = db::main::user::queries::insert("alice", "", &pool).await?;
        let other = db::main::user::queries::insert("bob", "", &pool).await?;
        db::main::access_token::queries::insert(
            other.id,
            "".into(),
            "secret".into(),
            vec![Role::User],
            &pool,
        )
        .await?;
        let element = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let comment = db::main::element_comment::queries::insert(
            element.id,
            "hello",
            Some(owner.id),
            true,
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/place-comments").service(super::patch)),
        )
        .await;

        let req = TestRequest::patch()
            .uri(&format!("/place-comments/{}", comment.id))
            .insert_header((header::AUTHORIZATION, "Bearer secret"))
            .insert_header(ContentType::json())
            .set_payload(r#"{"anonymous":false}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        Ok(())
    }

    #[test]
    async fn patch_applies_anonymous_and_restore_together() -> crate::Result<()> {
        let pool = db::main::test::pool();
        let owner_id = seed_user_with_token(&pool, "alice", "owner-secret").await?;
        let element = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let comment = db::main::element_comment::queries::insert(
            element.id,
            "hello",
            Some(owner_id),
            true,
            &pool,
        )
        .await?;
        db::main::element_comment::queries::set_deleted_at(
            comment.id,
            Some(OffsetDateTime::now_utc()),
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool.clone()))
                .service(scope("/place-comments").service(super::patch)),
        )
        .await;

        let req = TestRequest::patch()
            .uri(&format!("/place-comments/{}", comment.id))
            .insert_header((header::AUTHORIZATION, "Bearer owner-secret"))
            .insert_header(ContentType::json())
            .set_payload(r#"{"anonymous":false,"deleted_at":null}"#.as_bytes())
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res["anonymous"], false);
        assert_eq!(res["user_id"].as_i64(), Some(owner_id));
        assert!(res.get("deleted_at").is_none());

        let stored = db::main::element_comment::queries::select_by_id(comment.id, &pool).await?;
        assert!(!stored.anonymous);
        assert!(stored.deleted_at.is_none());

        // A moderator who is not the author cannot change anonymity even when
        // also asking to restore, and the comment must stay deleted.
        db::main::element_comment::queries::set_deleted_at(
            comment.id,
            Some(OffsetDateTime::now_utc()),
            &pool,
        )
        .await?;
        seed_privileged_user_with_token(&pool, "admin", "admin-secret", &[Role::Admin], &[])
            .await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool.clone()))
                .service(scope("/place-comments").service(super::patch)),
        )
        .await;
        let req = TestRequest::patch()
            .uri(&format!("/place-comments/{}", comment.id))
            .insert_header((header::AUTHORIZATION, "Bearer admin-secret"))
            .insert_header(ContentType::json())
            .set_payload(r#"{"anonymous":true,"deleted_at":null}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let stored = db::main::element_comment::queries::select_by_id(comment.id, &pool).await?;
        assert!(stored.deleted_at.is_some());
        assert!(!stored.anonymous);
        Ok(())
    }

    #[test]
    async fn pending_comments_are_hidden_from_public_and_owner_reads() -> crate::Result<()> {
        let pool = db::main::test::pool();
        let user_id = seed_user_with_token(&pool, "alice", "secret").await?;
        seed_privileged_user_with_token(&pool, "admin", "admin-secret", &[Role::Admin], &[])
            .await?;
        let element = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let published = db::main::element_comment::queries::insert(
            element.id,
            "published",
            Some(user_id),
            false,
            &pool,
        )
        .await?;
        let pending = db::main::element_comment::queries::insert_pending(
            element.id,
            "pending",
            Some(user_id),
            false,
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(
                    scope("/place-comments")
                        .service(super::get)
                        .service(super::search)
                        .service(super::get_by_id),
                )
                .service(scope("/users").service(super::get_me)),
        )
        .await;

        let req = TestRequest::get()
            .uri("/place-comments?include_deleted=true")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        assert_eq!(res[0]["id"].as_i64(), Some(published.id));

        let req = TestRequest::get()
            .uri(&format!("/place-comments/{}", pending.id))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);

        let req = TestRequest::get()
            .uri(&format!("/place-comments/{}", published.id))
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res["id"].as_i64(), Some(published.id));

        let req = TestRequest::get()
            .uri("/place-comments/search?include_deleted=true")
            .insert_header((header::AUTHORIZATION, "Bearer admin-secret"))
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        assert_eq!(res[0]["id"].as_i64(), Some(published.id));

        let req = TestRequest::get()
            .uri("/users/me/comments?include_deleted=true")
            .insert_header((header::AUTHORIZATION, "Bearer secret"))
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        assert_eq!(res[0]["id"].as_i64(), Some(published.id));

        Ok(())
    }

    #[test]
    async fn restore_patch_and_delete_reject_pending_comments() -> crate::Result<()> {
        let pool = db::main::test::pool();
        let owner_id = seed_user_with_token(&pool, "alice", "owner-secret").await?;
        seed_privileged_user_with_token(&pool, "admin", "admin-secret", &[Role::Admin], &[])
            .await?;
        let element = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let pending = db::main::element_comment::queries::insert_pending(
            element.id,
            "pending",
            Some(owner_id),
            true,
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new().app_data(Data::new(pool.clone())).service(
                scope("/place-comments")
                    .service(super::restore)
                    .service(super::patch)
                    .service(super::delete),
            ),
        )
        .await;

        for secret in ["owner-secret", "admin-secret"] {
            let req = TestRequest::post()
                .uri(&format!("/place-comments/{}/restore", pending.id))
                .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
                .to_request();
            let res = test::call_service(&app, req).await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND);

            let req = TestRequest::patch()
                .uri(&format!("/place-comments/{}", pending.id))
                .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
                .insert_header(ContentType::json())
                .set_payload(r#"{"deleted_at":null}"#.as_bytes())
                .to_request();
            let res = test::call_service(&app, req).await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND);

            let req = TestRequest::patch()
                .uri(&format!("/place-comments/{}", pending.id))
                .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
                .insert_header(ContentType::json())
                .set_payload(r#"{"anonymous":false}"#.as_bytes())
                .to_request();
            let res = test::call_service(&app, req).await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND);

            let req = TestRequest::delete()
                .uri(&format!("/place-comments/{}", pending.id))
                .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
                .to_request();
            let res = test::call_service(&app, req).await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND);
        }

        let stored = db::main::element_comment::queries::select_by_id(pending.id, &pool).await?;
        assert!(stored.pending_payment);
        assert!(stored.deleted_at.is_some());
        assert!(stored.anonymous);
        Ok(())
    }

    #[test]
    async fn owner_can_restore_published_deleted_comment_via_both_routes() -> crate::Result<()> {
        let pool = db::main::test::pool();
        let owner_id = seed_user_with_token(&pool, "alice", "owner-secret").await?;
        let element = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let comment = db::main::element_comment::queries::insert(
            element.id,
            "published",
            Some(owner_id),
            true,
            &pool,
        )
        .await?;
        db::main::element_comment::queries::set_deleted_at(
            comment.id,
            Some(OffsetDateTime::now_utc()),
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new().app_data(Data::new(pool.clone())).service(
                scope("/place-comments")
                    .service(super::restore)
                    .service(super::patch),
            ),
        )
        .await;

        let req = TestRequest::post()
            .uri(&format!("/place-comments/{}/restore", comment.id))
            .insert_header((header::AUTHORIZATION, "Bearer owner-secret"))
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert!(res.get("deleted_at").is_none());
        let stored = db::main::element_comment::queries::select_by_id(comment.id, &pool).await?;
        assert!(!stored.pending_payment);
        assert!(stored.deleted_at.is_none());

        db::main::element_comment::queries::set_deleted_at(
            comment.id,
            Some(OffsetDateTime::now_utc()),
            &pool,
        )
        .await?;
        let req = TestRequest::patch()
            .uri(&format!("/place-comments/{}", comment.id))
            .insert_header((header::AUTHORIZATION, "Bearer owner-secret"))
            .insert_header(ContentType::json())
            .set_payload(r#"{"deleted_at":null}"#.as_bytes())
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert!(res.get("deleted_at").is_none());
        let stored = db::main::element_comment::queries::select_by_id(comment.id, &pool).await?;
        assert!(!stored.pending_payment);
        assert!(stored.deleted_at.is_none());
        Ok(())
    }

    #[derive(serde::Deserialize)]
    pub struct PostArgs {
        pub comment: String,
    }

    #[post("")]
    async fn post(args: Json<PostArgs>) -> RestResult<String> {
        if args.comment.trim().is_empty() {
            return Err(RestApiError::invalid_input("Comment cannot be empty"));
        }
        Ok(Json("ok".to_string()))
    }

    #[test]
    async fn post_args_anonymous_is_optional() {
        let args: super::PostArgs =
            serde_json::from_str(r#"{"place_id":"1","comment":"hi"}"#).unwrap();
        assert_eq!(args.anonymous, None);
        assert!(args.anonymous.unwrap_or(true));

        let args: super::PostArgs =
            serde_json::from_str(r#"{"place_id":"1","comment":"hi","anonymous":false}"#).unwrap();
        assert_eq!(args.anonymous, Some(false));
    }

    #[test]
    async fn empty_comment_returns_400() {
        let app = test::init_service(App::new().service(scope("/comments").service(post))).await;
        let req = TestRequest::post()
            .uri("/comments")
            .set_payload(r#"{"comment": ""}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 400);
    }

    #[test]
    async fn whitespace_only_comment_returns_400() {
        let app = test::init_service(App::new().service(scope("/comments").service(post))).await;
        let req = TestRequest::post()
            .uri("/comments")
            .set_payload(r#"{"comment": "   "}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 400);
    }
}
