use crate::db;
use crate::db::image::user::schema::UserAvatar as StoredAvatar;
use crate::db::image::ImagePool;
use crate::db::main::MainPool;
use crate::rest::auth::Auth;
use crate::rest::error::RestApiError;
use crate::rest::error::RestResult as Res;
use crate::service;
use crate::Error;
use actix_web::delete;
use actix_web::get;
use actix_web::put;
use actix_web::web::Data;
use actix_web::web::Json;
use actix_web::web::Path;
use actix_web::web::Query;
use actix_web::HttpResponse;
use serde::Deserialize;
use serde::Serialize;
use time::OffsetDateTime;

#[derive(Deserialize)]
pub struct GetAvatarArgs {
    pub w: Option<u32>,
    pub h: Option<u32>,
}

#[derive(Deserialize, ts_rs::TS)]
#[ts(export, rename = "PutUserAvatarArgs")]
pub struct PutArgs {
    pub data_base64: String,
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export, rename = "UserAvatar")]
pub struct UserAvatar {
    #[ts(type = "number")]
    pub user_id: i64,
    #[ts(type = "number")]
    pub width: i64,
    #[ts(type = "number")]
    pub height: i64,
    #[ts(type = "number")]
    pub size_bytes: i64,
    #[serde(with = "time::serde::rfc3339")]
    #[ts(type = "string")]
    pub created_at: OffsetDateTime,
}

impl From<StoredAvatar> for UserAvatar {
    fn from(val: StoredAvatar) -> Self {
        UserAvatar {
            user_id: val.user_id,
            width: val.width,
            height: val.height,
            size_bytes: val.size_bytes,
            created_at: val.created_at,
        }
    }
}

/// `GET /v4/users/{id}/avatar`
///
/// Publicly serves a user's profile picture as raw image bytes. Returns 404
/// when the user does not exist, is deleted, or has not uploaded a picture.
/// Supports on-the-fly resizing with `w`/`h`, like place and area images.
#[get("/{id}/avatar")]
pub async fn get_by_user_id(
    path: Path<i64>,
    args: Query<GetAvatarArgs>,
    pool: Data<MainPool>,
    image_pool: Data<ImagePool>,
) -> Result<HttpResponse, RestApiError> {
    if let Some(0) = args.w {
        return Err(RestApiError::invalid_input("w must be greater than 0"));
    }
    if let Some(0) = args.h {
        return Err(RestApiError::invalid_input("h must be greater than 0"));
    }

    let user = db::main::user::queries::select_by_id(*path, &pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;
    if user.deleted_at.is_some() {
        return Err(RestApiError::not_found());
    }

    let avatar = db::image::user::queries::select_by_user_id(user.id, &image_pool)
        .await
        .map_err(|_| RestApiError::database())?
        .ok_or_else(RestApiError::not_found)?;

    let (bytes, content_type) = service::image::render(avatar.image_data, args.w, args.h)
        .await
        .map_err(|_| RestApiError::database())?;
    Ok(HttpResponse::Ok().content_type(content_type).body(bytes))
}

/// `PUT /v4/users/me/avatar`
///
/// Replaces the authenticated user's profile picture. The upload is validated
/// with the same constraints as place photos: base64-encoded PNG, JPEG or
/// WebP, at most 10 MB decoded and 20,000 px per side. SVG is rejected.
#[put("/me/avatar")]
pub async fn put(auth: Auth, args: Json<PutArgs>, image_pool: Data<ImagePool>) -> Res<UserAvatar> {
    let user = auth.user.ok_or_else(RestApiError::unauthorized)?;

    let data_base64 = args.into_inner().data_base64;
    let decoded = actix_web::web::block(move || service::image::decode_upload_base64(&data_base64))
        .await
        .map_err(|_| RestApiError::database())?
        .map_err(RestApiError::invalid_input)?;

    let size_bytes = decoded.bytes.len() as i64;
    let avatar = db::image::user::queries::upsert(
        user.id,
        decoded.bytes,
        decoded.width as i64,
        decoded.height as i64,
        size_bytes,
        &image_pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;

    Ok(Json(avatar.into()))
}

/// `DELETE /v4/users/me/avatar`
///
/// Removes the authenticated user's profile picture and returns its metadata.
/// Returns 404 when no picture is set.
#[delete("/me/avatar")]
pub async fn delete(auth: Auth, image_pool: Data<ImagePool>) -> Res<UserAvatar> {
    let user = auth.user.ok_or_else(RestApiError::unauthorized)?;
    let avatar = db::image::user::queries::select_by_user_id(user.id, &image_pool)
        .await
        .map_err(|_| RestApiError::database())?
        .ok_or_else(RestApiError::not_found)?;
    db::image::user::queries::delete_by_user_id(user.id, &image_pool)
        .await
        .map_err(|_| RestApiError::database())?;
    Ok(Json(avatar.into()))
}

#[cfg(test)]
mod test {
    use crate::db::main::test::pool;
    use crate::db::main::user::schema::Role;
    use crate::{db, Result};
    use actix_web::http::header;
    use actix_web::http::header::ContentType;
    use actix_web::http::StatusCode;
    use actix_web::test::TestRequest;
    use actix_web::web::{scope, Data};
    use actix_web::{test, App};
    use base64::prelude::*;

    fn encode_png(width: u32, height: u32) -> Vec<u8> {
        use image::{ImageBuffer, Rgb};
        let img: ImageBuffer<Rgb<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(width, height, Rgb([255, 0, 0]));
        let mut out: Vec<u8> = Vec::new();
        let encoder = image::codecs::png::PngEncoder::new(&mut out);
        img.write_with_encoder(encoder).unwrap();
        out
    }

    async fn seed_user_with_token(pool: &crate::db::main::MainPool) -> Result<(i64, String)> {
        let user = db::main::user::queries::insert("tester", "", pool).await?;
        let secret = "test-secret".to_string();
        db::main::access_token::queries::insert(
            user.id,
            String::new(),
            secret.clone(),
            vec![Role::User],
            pool,
        )
        .await?;
        Ok((user.id, secret))
    }

    #[test]
    async fn get_returns_404_for_unknown_user() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .app_data(Data::new(crate::db::image::test::pool()))
                .service(scope("/users").service(super::get_by_user_id)),
        )
        .await;

        let req = TestRequest::get().uri("/users/9999/avatar").to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        Ok(())
    }

    #[test]
    async fn get_returns_404_when_no_avatar() -> Result<()> {
        let main_pool = pool();
        let user = db::main::user::queries::insert("tester", "", &main_pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(crate::db::image::test::pool()))
                .service(scope("/users").service(super::get_by_user_id)),
        )
        .await;

        let req = TestRequest::get()
            .uri(&format!("/users/{}/avatar", user.id))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        Ok(())
    }

    #[test]
    async fn get_serves_bytes_and_resizes() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let user = db::main::user::queries::insert("tester", "", &main_pool).await?;
        let bytes = encode_png(100, 100);
        db::image::user::queries::upsert(
            user.id,
            bytes.clone(),
            100,
            100,
            bytes.len() as i64,
            &image_pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/users").service(super::get_by_user_id)),
        )
        .await;

        let req = TestRequest::get()
            .uri(&format!("/users/{}/avatar", user.id))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok()),
            Some("image/png")
        );
        assert_eq!(test::read_body(res).await.to_vec(), bytes);

        let req = TestRequest::get()
            .uri(&format!("/users/{}/avatar?w=50&h=50", user.id))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::OK);
        let body = test::read_body(res).await.to_vec();
        let decoded = image::load_from_memory(&body).unwrap();
        assert_eq!(decoded.width(), 50);
        assert_eq!(decoded.height(), 50);
        Ok(())
    }

    #[test]
    async fn get_rejects_zero_dimensions() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .app_data(Data::new(crate::db::image::test::pool()))
                .service(scope("/users").service(super::get_by_user_id)),
        )
        .await;

        for uri in ["/users/1/avatar?w=0", "/users/1/avatar?h=0"] {
            let req = TestRequest::get().uri(uri).to_request();
            let res = test::call_service(&app, req).await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        }
        Ok(())
    }

    #[test]
    async fn put_requires_auth() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .app_data(Data::new(crate::db::image::test::pool()))
                .service(scope("/users").service(super::put)),
        )
        .await;

        let payload =
            serde_json::json!({ "data_base64": BASE64_STANDARD.encode(encode_png(4, 2)) })
                .to_string();
        let req = TestRequest::put()
            .uri("/users/me/avatar")
            .insert_header(ContentType::json())
            .set_payload(payload)
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        Ok(())
    }

    #[test]
    async fn put_stores_and_replaces_avatar() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let (user_id, secret) = seed_user_with_token(&main_pool).await?;
        let first = encode_png(4, 2);
        let second = encode_png(8, 6);

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool.clone()))
                .service(scope("/users").service(super::put)),
        )
        .await;

        let payload =
            serde_json::json!({ "data_base64": BASE64_STANDARD.encode(&first) }).to_string();
        let req = TestRequest::put()
            .uri("/users/me/avatar")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .insert_header(ContentType::json())
            .set_payload(payload)
            .to_request();
        let res: super::UserAvatar = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.user_id, user_id);
        assert_eq!(res.width, 4);
        assert_eq!(res.height, 2);
        assert_eq!(res.size_bytes, first.len() as i64);

        let stored = db::image::user::queries::select_by_user_id(user_id, &image_pool)
            .await?
            .unwrap();
        assert_eq!(stored.image_data, first);

        let payload =
            serde_json::json!({ "data_base64": BASE64_STANDARD.encode(&second) }).to_string();
        let req = TestRequest::put()
            .uri("/users/me/avatar")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .insert_header(ContentType::json())
            .set_payload(payload)
            .to_request();
        let res: super::UserAvatar = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.width, 8);
        assert_eq!(res.height, 6);

        let stored = db::image::user::queries::select_by_user_id(user_id, &image_pool)
            .await?
            .unwrap();
        assert_eq!(stored.image_data, second);
        Ok(())
    }

    #[test]
    async fn put_rejects_invalid_image() -> Result<()> {
        let main_pool = pool();
        let (_, secret) = seed_user_with_token(&main_pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(crate::db::image::test::pool()))
                .service(scope("/users").service(super::put)),
        )
        .await;

        let payload = serde_json::json!({
            "data_base64": BASE64_STANDARD.encode(b"not an image"),
        })
        .to_string();
        let req = TestRequest::put()
            .uri("/users/me/avatar")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .insert_header(ContentType::json())
            .set_payload(payload)
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[test]
    async fn delete_requires_auth() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .app_data(Data::new(crate::db::image::test::pool()))
                .service(scope("/users").service(super::delete)),
        )
        .await;

        let req = TestRequest::delete().uri("/users/me/avatar").to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        Ok(())
    }

    #[test]
    async fn delete_removes_avatar_and_returns_metadata() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let (user_id, secret) = seed_user_with_token(&main_pool).await?;
        let bytes = encode_png(4, 2);
        db::image::user::queries::upsert(
            user_id,
            bytes.clone(),
            4,
            2,
            bytes.len() as i64,
            &image_pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool.clone()))
                .service(scope("/users").service(super::delete)),
        )
        .await;

        let req = TestRequest::delete()
            .uri("/users/me/avatar")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .to_request();
        let res: super::UserAvatar = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.user_id, user_id);
        assert_eq!(res.width, 4);
        assert_eq!(res.height, 2);

        assert!(
            db::image::user::queries::select_by_user_id(user_id, &image_pool)
                .await?
                .is_none()
        );
        Ok(())
    }

    #[test]
    async fn delete_returns_404_when_no_avatar() -> Result<()> {
        let main_pool = pool();
        let (_, secret) = seed_user_with_token(&main_pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(crate::db::image::test::pool()))
                .service(scope("/users").service(super::delete)),
        )
        .await;

        let req = TestRequest::delete()
            .uri("/users/me/avatar")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        Ok(())
    }
}
