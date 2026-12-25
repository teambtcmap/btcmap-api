use crate::db;
use crate::db::main::place_submission::schema::PlaceSubmission;
use crate::db::main::place_submission_comment::schema::PlaceSubmissionComment;
use crate::db::main::user::schema::Role;
use crate::db::main::MainPool;
use crate::rest::auth::Auth;
use crate::rest::error::RestApiError;
use crate::rest::error::RestResult;
use crate::service;
use crate::Error;
use actix_web::delete;
use actix_web::get;
use actix_web::patch;
use actix_web::post;
use actix_web::web::Data;
use actix_web::web::Json;
use actix_web::web::Path;
use serde::Deserialize;
use serde::Serialize;
use time::OffsetDateTime;

const MAX_COMMENT_LEN: usize = 2000;

#[derive(Serialize, ts_rs::TS)]
#[ts(export, rename = "PlaceSubmissionComment")]
pub struct Item {
    #[ts(type = "number")]
    pub id: i64,
    #[ts(type = "number")]
    pub place_submission_id: i64,
    #[ts(type = "number")]
    pub user_id: i64,
    pub text: String,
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

impl From<PlaceSubmissionComment> for Item {
    fn from(val: PlaceSubmissionComment) -> Self {
        Item {
            id: val.id,
            place_submission_id: val.place_submission_id,
            user_id: val.user_id,
            text: val.comment,
            created_at: val.created_at,
            updated_at: val.updated_at,
            deleted_at: val.deleted_at,
        }
    }
}

#[derive(Deserialize, ts_rs::TS)]
#[ts(export, rename = "PostPlaceSubmissionCommentArgs")]
pub struct PostArgs {
    pub comment: String,
}

#[derive(Deserialize, ts_rs::TS)]
#[ts(export, rename = "PatchPlaceSubmissionCommentArgs")]
pub struct PatchArgs {
    pub comment: String,
}

fn not_found_from(err: Error) -> RestApiError {
    match err {
        Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
        _ => RestApiError::database(),
    }
}

fn is_moderator(auth: &Auth) -> bool {
    auth.effective_roles()
        .iter()
        .any(|role| matches!(role, Role::Admin | Role::Root | Role::AreaManager))
}

fn validate_comment(raw: &str) -> Result<String, RestApiError> {
    let comment = raw.trim();
    if comment.is_empty() {
        return Err(RestApiError::invalid_input("Comment cannot be empty"));
    }
    if comment.chars().count() > MAX_COMMENT_LEN {
        return Err(RestApiError::invalid_input(format!(
            "Comment cannot exceed {MAX_COMMENT_LEN} characters"
        )));
    }
    Ok(comment.to_string())
}

async fn fetch_submission(id: i64, pool: &MainPool) -> Result<PlaceSubmission, RestApiError> {
    db::main::place_submission::queries::select_by_id(id, pool)
        .await
        .map_err(not_found_from)
}

async fn fetch_comment(id: i64, pool: &MainPool) -> Result<PlaceSubmissionComment, RestApiError> {
    db::main::place_submission_comment::queries::select_by_id(id, pool)
        .await
        .map_err(not_found_from)
}

/// `GET /v4/place-submissions/{id}/comments`
///
/// Returns all non-deleted comments for a place submission, oldest first.
/// Public endpoint; soft-deleted comments are omitted.
#[get("{id}/comments")]
pub async fn get(id: Path<i64>, pool: Data<MainPool>) -> RestResult<Vec<Item>> {
    let id = id.into_inner();
    fetch_submission(id, &pool).await?;
    let comments = db::main::place_submission_comment::queries::select_by_place_submission_id(
        id, false, &pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;
    Ok(Json(comments.into_iter().map(Item::from).collect()))
}

/// `POST /v4/place-submissions/{id}/comments`
///
/// Adds a comment to a place submission. Requires a Bearer token; any
/// authenticated user may comment.
#[post("{id}/comments")]
pub async fn post(
    auth: Auth,
    id: Path<i64>,
    args: Json<PostArgs>,
    pool: Data<MainPool>,
) -> RestResult<Item> {
    let user = auth.user.ok_or_else(RestApiError::unauthorized)?;
    let id = id.into_inner();
    let comment = validate_comment(&args.comment)?;
    fetch_submission(id, &pool).await?;
    let comment = db::main::place_submission_comment::queries::insert(id, user.id, comment, &pool)
        .await
        .map_err(|_| RestApiError::database())?;
    Ok(Json(comment.into()))
}

/// `PATCH /v4/place-submissions/{id}/comments/{comment_id}`
///
/// Edits the caller's own comment. Requires a Bearer token.
#[patch("{id}/comments/{comment_id}")]
pub async fn patch(
    auth: Auth,
    path: Path<(i64, i64)>,
    args: Json<PatchArgs>,
    pool: Data<MainPool>,
) -> RestResult<Item> {
    let user = auth.user.ok_or_else(RestApiError::unauthorized)?;
    let (submission_id, comment_id) = path.into_inner();
    let comment = validate_comment(&args.comment)?;
    fetch_submission(submission_id, &pool).await?;
    let existing = fetch_comment(comment_id, &pool).await?;
    if existing.place_submission_id != submission_id
        || existing.deleted_at.is_some()
        || existing.user_id != user.id
    {
        return Err(RestApiError::not_found());
    }
    let updated = db::main::place_submission_comment::queries::update(comment_id, comment, &pool)
        .await
        .map_err(|_| RestApiError::database())?;
    Ok(Json(updated.into()))
}

/// `DELETE /v4/place-submissions/{id}/comments/{comment_id}`
///
/// Soft-deletes a comment. The author may delete their own comment; admins,
/// roots and area managers may moderate comments by others, constrained by
/// their geofence when set.
#[delete("{id}/comments/{comment_id}")]
pub async fn delete(auth: Auth, path: Path<(i64, i64)>, pool: Data<MainPool>) -> RestResult<Item> {
    let user = auth.user.as_ref().ok_or_else(RestApiError::unauthorized)?;
    let (submission_id, comment_id) = path.into_inner();
    let submission = fetch_submission(submission_id, &pool).await?;
    let existing = fetch_comment(comment_id, &pool).await?;
    if existing.place_submission_id != submission_id || existing.deleted_at.is_some() {
        return Err(RestApiError::not_found());
    }
    let is_owner = existing.user_id == user.id;
    if !is_owner {
        if !is_moderator(&auth) {
            return Err(RestApiError::not_found());
        }
        service::geofence::check(user, submission.lat, submission.lon, &pool)
            .await
            .map_err(|_| RestApiError::forbidden())?;
    }
    let deleted = db::main::place_submission_comment::queries::set_deleted_at(
        comment_id,
        Some(OffsetDateTime::now_utc()),
        &pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;
    Ok(Json(deleted.into()))
}

#[cfg(test)]
mod test {
    use crate::db::main::place_submission::blocking_queries::InsertArgs;
    use crate::db::main::test::pool;
    use crate::db::main::user::schema::Role;
    use crate::{db, Result};
    use actix_web::http::header;
    use actix_web::http::header::ContentType;
    use actix_web::http::StatusCode;
    use actix_web::test::TestRequest;
    use actix_web::web::{scope, Data};
    use actix_web::{test, App};
    use serde_json::Map;

    async fn seed_user_with_roles(
        pool: &crate::db::main::MainPool,
        name: &str,
        secret: &str,
        roles: &[Role],
    ) -> Result<i64> {
        let user = db::main::user::queries::insert(name, "", pool).await?;
        db::main::user::queries::set_roles(user.id, roles, pool).await?;
        db::main::access_token::queries::insert(
            user.id,
            String::new(),
            secret.to_string(),
            roles.to_vec(),
            pool,
        )
        .await?;
        Ok(user.id)
    }

    async fn seed_submission(pool: &crate::db::main::MainPool) -> Result<i64> {
        let submission = db::main::place_submission::queries::insert(
            InsertArgs {
                origin: "user".to_string(),
                external_id: "1".to_string(),
                lat: 7.98,
                lon: 98.33,
                category: "cafe".to_string(),
                name: "Cafe".to_string(),
                extra_fields: Map::new(),
                submitted_by: None,
            },
            pool,
        )
        .await?;
        Ok(submission.id)
    }

    macro_rules! app {
        ($pool:expr) => {
            test::init_service(
                App::new().app_data(Data::new($pool)).service(
                    scope("/place-submissions")
                        .service(super::get)
                        .service(super::post)
                        .service(super::patch)
                        .service(super::delete),
                ),
            )
            .await
        };
    }

    #[test]
    async fn get_returns_not_found_for_missing_submission() -> Result<()> {
        let app = app!(pool());
        let req = TestRequest::get()
            .uri("/place-submissions/999/comments")
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        Ok(())
    }

    #[test]
    async fn get_empty_array_for_submission_without_comments() -> Result<()> {
        let pool = pool();
        let submission_id = seed_submission(&pool).await?;
        let app = app!(pool);
        let req = TestRequest::get()
            .uri(&format!("/place-submissions/{submission_id}/comments"))
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert!(res.is_empty());
        Ok(())
    }

    #[test]
    async fn post_requires_auth() -> Result<()> {
        let pool = pool();
        let submission_id = seed_submission(&pool).await?;
        let app = app!(pool);
        let req = TestRequest::post()
            .uri(&format!("/place-submissions/{submission_id}/comments"))
            .insert_header(ContentType::json())
            .set_payload(r#"{"comment":"hi"}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        Ok(())
    }

    #[test]
    async fn any_user_can_post_and_list_comments() -> Result<()> {
        let pool = pool();
        let user_id = seed_user_with_roles(&pool, "alice", "alice-secret", &[Role::User]).await?;
        let other_id = seed_user_with_roles(&pool, "bob", "bob-secret", &[Role::User]).await?;
        let submission_id = seed_submission(&pool).await?;
        let app = app!(pool.clone());

        let req = TestRequest::post()
            .uri(&format!("/place-submissions/{submission_id}/comments"))
            .insert_header((header::AUTHORIZATION, "Bearer alice-secret"))
            .insert_header(ContentType::json())
            .set_payload(r#"{"comment":"  first  "}"#.as_bytes())
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        let first_id = res["id"].as_i64().unwrap();
        assert_eq!(res["place_submission_id"].as_i64(), Some(submission_id));
        assert_eq!(res["user_id"].as_i64(), Some(user_id));
        assert_eq!(res["text"], "first");

        let req = TestRequest::post()
            .uri(&format!("/place-submissions/{submission_id}/comments"))
            .insert_header((header::AUTHORIZATION, "Bearer bob-secret"))
            .insert_header(ContentType::json())
            .set_payload(r#"{"comment":"second"}"#.as_bytes())
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        let second_id = res["id"].as_i64().unwrap();
        assert_eq!(res["user_id"].as_i64(), Some(other_id));
        assert_eq!(res["text"], "second");

        let req = TestRequest::get()
            .uri(&format!("/place-submissions/{submission_id}/comments"))
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        let ids: Vec<i64> = res.iter().map(|it| it["id"].as_i64().unwrap()).collect();
        assert_eq!(ids, vec![first_id, second_id]);
        Ok(())
    }

    #[test]
    async fn post_rejects_invalid_comment_and_missing_submission() -> Result<()> {
        let pool = pool();
        seed_user_with_roles(&pool, "alice", "alice-secret", &[Role::User]).await?;
        let submission_id = seed_submission(&pool).await?;
        let app = app!(pool);

        for (uri, body) in [
            (
                format!("/place-submissions/{submission_id}/comments"),
                r#"{"comment":"   "}"#,
            ),
            (
                "/place-submissions/999/comments".to_string(),
                r#"{"comment":"hi"}"#,
            ),
        ] {
            let req = TestRequest::post()
                .uri(&uri)
                .insert_header((header::AUTHORIZATION, "Bearer alice-secret"))
                .insert_header(ContentType::json())
                .set_payload(body.as_bytes())
                .to_request();
            let res = test::call_service(&app, req).await;
            let expected = if uri.contains("/999/") {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::BAD_REQUEST
            };
            assert_eq!(res.status(), expected, "uri {uri}");
        }
        Ok(())
    }

    #[test]
    async fn patch_allows_only_author() -> Result<()> {
        let pool = pool();
        let user_id = seed_user_with_roles(&pool, "alice", "alice-secret", &[Role::User]).await?;
        seed_user_with_roles(&pool, "bob", "bob-secret", &[Role::User]).await?;
        let submission_id = seed_submission(&pool).await?;
        let comment = db::main::place_submission_comment::queries::insert(
            submission_id,
            user_id,
            "hello",
            &pool,
        )
        .await?;
        let app = app!(pool);

        let req = TestRequest::patch()
            .uri(&format!(
                "/place-submissions/{submission_id}/comments/{}",
                comment.id
            ))
            .insert_header((header::AUTHORIZATION, "Bearer bob-secret"))
            .insert_header(ContentType::json())
            .set_payload(r#"{"comment":"hacked"}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);

        let req = TestRequest::patch()
            .uri(&format!(
                "/place-submissions/{submission_id}/comments/{}",
                comment.id
            ))
            .insert_header((header::AUTHORIZATION, "Bearer alice-secret"))
            .insert_header(ContentType::json())
            .set_payload(r#"{"comment":"edited"}"#.as_bytes())
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res["text"], "edited");
        Ok(())
    }

    #[test]
    async fn delete_allows_author_and_moderator() -> Result<()> {
        let pool = pool();
        let user_id = seed_user_with_roles(&pool, "alice", "alice-secret", &[Role::User]).await?;
        seed_user_with_roles(&pool, "admin", "admin-secret", &[Role::Admin]).await?;
        let submission_id = seed_submission(&pool).await?;
        let first = db::main::place_submission_comment::queries::insert(
            submission_id,
            user_id,
            "first",
            &pool,
        )
        .await?;
        let second = db::main::place_submission_comment::queries::insert(
            submission_id,
            user_id,
            "second",
            &pool,
        )
        .await?;
        let app = app!(pool.clone());

        let req = TestRequest::delete()
            .uri(&format!(
                "/place-submissions/{submission_id}/comments/{}",
                first.id
            ))
            .insert_header((header::AUTHORIZATION, "Bearer alice-secret"))
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert!(res["deleted_at"].is_string());

        let req = TestRequest::delete()
            .uri(&format!(
                "/place-submissions/{submission_id}/comments/{}",
                second.id
            ))
            .insert_header((header::AUTHORIZATION, "Bearer admin-secret"))
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert!(res["deleted_at"].is_string());

        let req = TestRequest::get()
            .uri(&format!("/place-submissions/{submission_id}/comments"))
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert!(res.is_empty());
        Ok(())
    }
}
