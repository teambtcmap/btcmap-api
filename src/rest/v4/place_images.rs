use crate::db;
use crate::db::image::place::blocking_queries::InsertArgs as ImageInsertArgs;
use crate::db::image::place::schema::PlaceImage;
use crate::db::image::place::schema::PlaceImageMeta;
use crate::db::image::ImagePool;
use crate::db::main::user::schema::Role;
use crate::db::main::MainPool;
use crate::rest::auth::Auth;
use crate::rest::error::RestApiError;
use crate::rest::error::RestResult as Res;
use crate::rest::v4::top_editors::validate_limit;
use crate::service;
use crate::Error;
use actix_web::delete;
use actix_web::get;
use actix_web::http::header;
use actix_web::post;
use actix_web::put;
use actix_web::web::Data;
use actix_web::web::Json;
use actix_web::web::Path;
use actix_web::web::Query;
use actix_web::HttpRequest;
use actix_web::HttpResponse;
use serde::Deserialize;
use serde::Serialize;
use std::collections::HashMap;
use std::collections::HashSet;
use time::OffsetDateTime;
use tracing::info;

/// Image type used for photos uploaded directly by signed-in users (as opposed
/// to `report` evidence, which is tied to a place report).
const IMAGE_TYPE: &str = "user";

/// Primary images are dynamic (a new upload, delete or reorder changes which
/// image wins), but a one-day cache is acceptable while the ETag keeps
/// revalidations cheap after expiry.
const PRIMARY_IMAGE_CACHE_CONTROL: &str = "public, max-age=86400";

#[derive(Deserialize)]
pub struct GetListArgs {
    r#type: Option<String>,
}

#[derive(Deserialize)]
pub struct PutOrderArgs {
    image_ids: Vec<i64>,
}

/// Upper bound on `image_ids` in [`put_order`], far above any real place.
const MAX_ORDER_IDS: usize = 500;

#[derive(Deserialize)]
pub struct GetRecentArgs {
    limit: Option<i64>,
}

/// Uploader of a place image, exposed as a nested `author` object so clients
/// can migrate off the top-level `created_by` id (which is kept for backwards
/// compatibility).
#[derive(Clone, Serialize, Deserialize, ts_rs::TS)]
#[ts(export, rename = "PlaceImageAuthor")]
pub struct Author {
    #[ts(type = "number")]
    pub id: i64,
    pub name: String,
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export, rename = "PlaceImage")]
pub struct ListItem {
    #[ts(type = "number")]
    pub id: i64,
    #[ts(type = "number")]
    pub place_id: i64,
    pub r#type: String,
    #[ts(type = "number")]
    pub width: i64,
    #[ts(type = "number")]
    pub height: i64,
    #[ts(type = "number")]
    pub size_bytes: i64,
    #[serde(with = "time::serde::rfc3339")]
    #[ts(type = "string")]
    pub created_at: OffsetDateTime,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub created_by: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub author: Option<Author>,
    /// Admin-chosen display slot, from 0. Omitted for images never ordered;
    /// lists put those after the ordered ones, newest first.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub position: Option<i64>,
}

fn to_list_item(val: PlaceImageMeta, author: Option<Author>) -> ListItem {
    ListItem {
        id: val.id,
        place_id: val.place_id,
        r#type: val.r#type,
        width: val.width,
        height: val.height,
        size_bytes: val.size_bytes,
        created_at: val.created_at,
        created_by: val.created_by,
        author,
        position: val.position,
    }
}

fn meta_from_image(val: PlaceImage) -> PlaceImageMeta {
    PlaceImageMeta {
        id: val.id,
        place_id: val.place_id,
        r#type: val.r#type,
        width: val.width,
        height: val.height,
        size_bytes: val.size_bytes,
        created_at: val.created_at,
        created_by: val.created_by,
        position: val.position,
    }
}

/// Resolve the uploader user IDs against `main.db` and attach the nested
/// `author` (the `place` images live in `image.db`, so this cannot be a SQL
/// join).
async fn attach_authors(
    images: Vec<PlaceImageMeta>,
    pool: &MainPool,
) -> Result<Vec<ListItem>, RestApiError> {
    let ids = images
        .iter()
        .filter_map(|it| it.created_by)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let authors: HashMap<i64, Author> = db::main::user::queries::select_by_ids(&ids, pool)
        .await
        .map_err(|_| RestApiError::database())?
        .into_iter()
        .map(|user| {
            (
                user.id,
                Author {
                    id: user.id,
                    name: user.name,
                },
            )
        })
        .collect();
    Ok(images
        .into_iter()
        .map(|it| {
            let author = it.created_by.and_then(|id| authors.get(&id).cloned());
            to_list_item(it, author)
        })
        .collect())
}

/// Enrich a single image, used by the write endpoints.
async fn to_enriched_list_item(
    image: PlaceImageMeta,
    pool: &MainPool,
) -> Result<ListItem, RestApiError> {
    attach_authors(vec![image], pool)
        .await?
        .pop()
        .ok_or_else(RestApiError::database)
}

#[derive(Deserialize)]
pub struct GetImageArgs {
    pub w: Option<u32>,
    pub h: Option<u32>,
}

/// List the images attached to a place. Filter with `type`, e.g. `report`.
#[get("{id}/images")]
pub async fn get_by_place_id(
    id: Path<String>,
    args: Query<GetListArgs>,
    pool: Data<MainPool>,
    image_pool: Data<ImagePool>,
) -> Res<Vec<ListItem>> {
    let place_id = resolve_place_id(id.into_inner(), &pool).await?;
    let images = match args.r#type.as_deref() {
        Some(r#type) => {
            db::image::place::queries::select_by_place_id_and_type(place_id, r#type, &image_pool)
                .await
        }
        None => db::image::place::queries::select_by_place_id(place_id, &image_pool).await,
    }
    .map_err(|_| RestApiError::database())?;
    Ok(Json(attach_authors(images, &pool).await?))
}

/// Serve a single place image. Public; optionally resized with `w`/`h`.
#[get("{id}/images/{image_id}")]
pub async fn get_by_place_id_and_image_id(
    path: Path<(String, i64)>,
    args: Query<GetImageArgs>,
    pool: Data<MainPool>,
    image_pool: Data<ImagePool>,
) -> Result<HttpResponse, RestApiError> {
    let (id, image_id) = path.into_inner();
    validate_image_args(&args)?;
    let place_id = resolve_place_id(id, &pool).await?;
    let image = db::image::place::queries::select_by_id(image_id, &image_pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;
    if image.place_id != place_id {
        return Err(RestApiError::not_found());
    }
    let (bytes, content_type) = render_image_bytes(image, args.w, args.h).await?;
    Ok(HttpResponse::Ok().content_type(content_type).body(bytes))
}

/// Serve the place's highest-priority image. Priority follows the list order:
/// admin-ordered images first (`position` `0`, `1`, …), then newest first.
/// Public; optionally resized with `w`/`h`.
#[get("{id}/images/primary")]
pub async fn get_primary_by_place_id(
    req: HttpRequest,
    id: Path<String>,
    args: Query<GetImageArgs>,
    pool: Data<MainPool>,
    image_pool: Data<ImagePool>,
) -> Result<HttpResponse, RestApiError> {
    validate_image_args(&args)?;
    let place_id = resolve_place_id(id.into_inner(), &pool).await?;
    let image = db::image::place::queries::select_primary_meta_by_place_id(place_id, &image_pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;
    let etag = primary_image_etag(image.id, image.created_at, args.w, args.h);
    if if_none_match_matches(&req, &etag) {
        return Ok(HttpResponse::NotModified()
            .insert_header((header::ETAG, etag))
            .insert_header((header::CACHE_CONTROL, PRIMARY_IMAGE_CACHE_CONTROL))
            .finish());
    }
    // Only load the potentially large blob once we know we need to serve it.
    let image = db::image::place::queries::select_by_id(image.id, &image_pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;
    let (bytes, content_type) = render_image_bytes(image, args.w, args.h).await?;
    Ok(HttpResponse::Ok()
        .content_type(content_type)
        .insert_header((header::ETAG, etag))
        .insert_header((header::CACHE_CONTROL, PRIMARY_IMAGE_CACHE_CONTROL))
        .body(bytes))
}

fn primary_image_etag(
    image_id: i64,
    created_at: OffsetDateTime,
    w: Option<u32>,
    h: Option<u32>,
) -> String {
    format!(
        "\"primary-{}-{}-{}-{}\"",
        image_id,
        created_at.unix_timestamp_nanos(),
        w.unwrap_or(0),
        h.unwrap_or(0),
    )
}

fn if_none_match_matches(req: &HttpRequest, etag: &str) -> bool {
    let Some(value) = req.headers().get(header::IF_NONE_MATCH) else {
        return false;
    };
    let Ok(value) = value.to_str() else {
        return false;
    };
    value.split(',').any(|candidate| {
        let candidate = candidate.trim();
        candidate == "*" || candidate.strip_prefix("W/").unwrap_or(candidate) == etag
    })
}

fn validate_image_args(args: &GetImageArgs) -> Result<(), RestApiError> {
    if let Some(0) = args.w {
        return Err(RestApiError::invalid_input("w must be greater than 0"));
    }
    if let Some(0) = args.h {
        return Err(RestApiError::invalid_input("h must be greater than 0"));
    }
    Ok(())
}

async fn render_image_bytes(
    image: PlaceImage,
    w: Option<u32>,
    h: Option<u32>,
) -> Result<(Vec<u8>, String), RestApiError> {
    service::image::render(image.image_data, w, h)
        .await
        .map_err(|_| RestApiError::database())
}

#[derive(Deserialize, ts_rs::TS)]
#[ts(export, rename = "PostPlaceImageArgs")]
pub struct PostArgs {
    pub data_base64: String,
}

/// Add an image to a place. Requires authentication; the uploaded image is
/// stored with `type = "user"` and attributed to the signed-in user.
#[post("{id}/images")]
pub async fn post(
    auth: Auth,
    path: Path<String>,
    args: Json<PostArgs>,
    pool: Data<MainPool>,
    image_pool: Data<ImagePool>,
) -> Res<ListItem> {
    let user = auth.user.ok_or(RestApiError::unauthorized())?;

    let id = path.into_inner();
    let place_id = resolve_place_id(id, &pool).await?;

    let data_base64 = args.into_inner().data_base64;
    let decoded = actix_web::web::block(move || service::image::decode_upload_base64(&data_base64))
        .await
        .map_err(|_| RestApiError::database())?
        .map_err(RestApiError::invalid_input)?;

    let size_bytes = decoded.bytes.len() as i64;
    let insert_args = ImageInsertArgs {
        place_id,
        r#type: IMAGE_TYPE.to_string(),
        image_data: decoded.bytes,
        width: decoded.width as i64,
        height: decoded.height as i64,
        size_bytes,
        created_by: Some(user.id),
    };
    let image = db::image::place::queries::insert(insert_args, &image_pool)
        .await
        .map_err(|_| RestApiError::database())?;

    Ok(Json(
        to_enriched_list_item(meta_from_image(image), &pool).await?,
    ))
}

/// Delete a place image. A regular user may only delete images they uploaded
/// (`created_by` matches); admin and root users may delete any image.
#[delete("{id}/images/{image_id}")]
pub async fn delete_by_place_id_and_image_id(
    auth: Auth,
    path: Path<(String, i64)>,
    pool: Data<MainPool>,
    image_pool: Data<ImagePool>,
) -> Res<ListItem> {
    let user = auth.user.ok_or(RestApiError::unauthorized())?;

    let (id, image_id) = path.into_inner();
    let place_id = resolve_place_id(id, &pool).await?;

    let image = db::image::place::queries::select_meta_by_id(image_id, &image_pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;
    if image.place_id != place_id {
        return Err(RestApiError::not_found());
    }

    let is_privileged = user
        .roles
        .iter()
        .any(|role| matches!(role, Role::Admin | Role::Root));
    if !is_privileged && image.created_by != Some(user.id) {
        return Err(RestApiError::forbidden());
    }

    db::image::place::queries::delete(image_id, &image_pool)
        .await
        .map_err(|_| RestApiError::database())?;

    Ok(Json(to_enriched_list_item(image, &pool).await?))
}

/// Set the display order of a place's `user` images. `image_ids` must list
/// every such image exactly once; a list that misses or adds one (an upload
/// or delete since the caller loaded it) is a conflict. Restricted to admin
/// and root users.
#[put("{id}/images/order")]
pub async fn put_order(
    auth: Auth,
    path: Path<String>,
    args: Json<PutOrderArgs>,
    pool: Data<MainPool>,
    image_pool: Data<ImagePool>,
) -> Res<Vec<ListItem>> {
    let user = auth.user.as_ref().ok_or_else(RestApiError::unauthorized)?;
    if !auth.is_admin() {
        return Err(RestApiError::forbidden());
    }

    let id = path.into_inner();
    let place_id = resolve_place_id(id, &pool).await?;

    let image_ids = args.into_inner().image_ids;
    if image_ids.is_empty() || image_ids.len() > MAX_ORDER_IDS {
        return Err(RestApiError::invalid_input(format!(
            "image_ids must hold 1 to {MAX_ORDER_IDS} ids"
        )));
    }
    let requested: HashSet<i64> = image_ids.iter().copied().collect();
    if requested.len() != image_ids.len() {
        return Err(RestApiError::invalid_input("image_ids has duplicates"));
    }

    let applied =
        db::image::place::queries::set_positions(place_id, IMAGE_TYPE, image_ids, &image_pool)
            .await
            .map_err(|_| RestApiError::database())?;
    if !applied {
        return Err(RestApiError::conflict("image_ids is out of date"));
    }
    info!(user_id = user.id, place_id, "reordered place images");

    let images =
        db::image::place::queries::select_by_place_id_and_type(place_id, IMAGE_TYPE, &image_pool)
            .await
            .map_err(|_| RestApiError::database())?;
    Ok(Json(attach_authors(images, &pool).await?))
}

/// List the images the authenticated user uploaded, newest first.
#[get("/me/place-images")]
pub async fn get_me(
    auth: Auth,
    pool: Data<MainPool>,
    image_pool: Data<ImagePool>,
) -> Res<Vec<ListItem>> {
    let user = auth.user.ok_or(RestApiError::unauthorized())?;
    let images = db::image::place::queries::select_by_created_by(user.id, &image_pool)
        .await
        .map_err(|_| RestApiError::database())?;
    Ok(Json(attach_authors(images, &pool).await?))
}

/// List the most recently added place images across every place, newest first,
/// capped at `limit`. Restricted to admin and root users.
#[get("")]
pub async fn get_recent(
    auth: Auth,
    args: Query<GetRecentArgs>,
    pool: Data<MainPool>,
    image_pool: Data<ImagePool>,
) -> Res<Vec<ListItem>> {
    auth.user.as_ref().ok_or_else(RestApiError::unauthorized)?;
    if !auth.is_admin() {
        return Err(RestApiError::forbidden());
    }

    let limit = validate_limit(args.limit)?;
    let images = db::image::place::queries::select_recent(limit, &image_pool)
        .await
        .map_err(|_| RestApiError::database())?;
    Ok(Json(attach_authors(images, &pool).await?))
}

async fn resolve_place_id(id: String, pool: &MainPool) -> Result<i64, RestApiError> {
    if id.len() > 128 {
        return Err(RestApiError::invalid_input("id too long"));
    }
    db::main::element::queries::select_by_id_or_osm_id(id, pool)
        .await
        .map(|it| it.id)
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })
}

#[cfg(test)]
mod test {
    use super::ImageInsertArgs;
    use crate::db::main::test::pool;
    use crate::db::main::user::schema::Role;
    use crate::service::overpass::OverpassElement;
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

    async fn insert_place(pool: &crate::db::main::MainPool, osm_id: i64) -> Result<i64> {
        let element =
            db::main::element::queries::insert(OverpassElement::mock(osm_id), pool).await?;
        Ok(element.id)
    }

    async fn insert_image(
        image_pool: &crate::db::image::ImagePool,
        place_id: i64,
        r#type: &str,
        bytes: Vec<u8>,
    ) -> Result<i64> {
        let size_bytes = bytes.len() as i64;
        let args = ImageInsertArgs {
            place_id,
            r#type: r#type.to_string(),
            image_data: bytes,
            width: 100,
            height: 50,
            size_bytes,
            created_by: None,
        };
        let image = db::image::place::queries::insert(args, image_pool).await?;
        Ok(image.id)
    }

    #[test]
    async fn list_returns_place_images_and_filters_by_type() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        insert_image(&image_pool, place_id, "report", vec![1, 2, 3]).await?;
        insert_image(&image_pool, place_id, "report", vec![4, 5, 6]).await?;
        insert_image(&image_pool, place_id, "cover", vec![7, 8, 9]).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/places").service(super::get_by_place_id)),
        )
        .await;

        let req = TestRequest::get()
            .uri(&format!("/places/{place_id}/images"))
            .to_request();
        let res: Vec<super::ListItem> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 3);

        let req = TestRequest::get()
            .uri(&format!("/places/{place_id}/images?type=report"))
            .to_request();
        let res: Vec<super::ListItem> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 2);
        assert!(res.iter().all(|it| it.r#type == "report"));

        Ok(())
    }

    #[test]
    async fn place_list_includes_author_and_omits_it_when_unknown() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let (alice_id, _) = seed_user("alice", &[Role::User], &main_pool).await?;
        let (bob_id, _) = seed_user("bob", &[Role::User], &main_pool).await?;
        let alice_image = insert_owned_image(&image_pool, place_id, Some(alice_id)).await?;
        let bob_image = insert_owned_image(&image_pool, place_id, Some(bob_id)).await?;
        let unattributed = insert_owned_image(&image_pool, place_id, None).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/places").service(super::get_by_place_id)),
        )
        .await;

        let req = TestRequest::get()
            .uri(&format!("/places/{place_id}/images"))
            .to_request();
        let res: Vec<super::ListItem> = test::call_and_read_body_json(&app, req).await;
        let by_id = |id: i64| res.iter().find(|it| it.id == id).unwrap();

        // `created_by` is still returned alongside the new `author` object.
        assert_eq!(by_id(alice_image).created_by, Some(alice_id));
        assert_eq!(
            by_id(alice_image)
                .author
                .as_ref()
                .map(|a| (a.id, a.name.as_str())),
            Some((alice_id, "alice"))
        );
        assert_eq!(
            by_id(bob_image)
                .author
                .as_ref()
                .map(|a| (a.id, a.name.as_str())),
            Some((bob_id, "bob"))
        );
        // No known uploader: no id, no author.
        assert_eq!(by_id(unattributed).created_by, None);
        assert!(by_id(unattributed).author.is_none());

        Ok(())
    }

    #[test]
    async fn serves_image_bytes() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let bytes = encode_png(4, 2);
        let image_id = insert_image(&image_pool, place_id, "report", bytes.clone()).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/places").service(super::get_by_place_id_and_image_id)),
        )
        .await;

        let req = TestRequest::get()
            .uri(&format!("/places/{place_id}/images/{image_id}"))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 200);
        assert_eq!(
            res.headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok()),
            Some("image/png"),
        );
        assert_eq!(test::read_body(res).await.to_vec(), bytes);

        Ok(())
    }

    #[test]
    async fn serves_primary_image_by_priority() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let older_bytes = encode_png(4, 2);
        let newer_bytes = encode_png(2, 4);
        let older = insert_image(&image_pool, place_id, "user", older_bytes.clone()).await?;
        let newer = insert_image(&image_pool, place_id, "user", newer_bytes.clone()).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool.clone()))
                .service(
                    scope("/places")
                        .service(super::get_primary_by_place_id)
                        .service(super::get_by_place_id_and_image_id),
                ),
        )
        .await;

        // Newest image wins by default.
        let req = TestRequest::get()
            .uri(&format!("/places/{place_id}/images/primary"))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 200);
        assert_eq!(
            res.headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok()),
            Some("image/png"),
        );
        assert_eq!(
            res.headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok()),
            Some("public, max-age=86400"),
        );
        let etag = res
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .expect("primary image should set an ETag")
            .to_string();
        assert_eq!(test::read_body(res).await.to_vec(), newer_bytes);

        // Revalidation with the same ETag skips the body.
        let req = TestRequest::get()
            .uri(&format!("/places/{place_id}/images/primary"))
            .insert_header((header::IF_NONE_MATCH, etag.clone()))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(
            res.headers().get("etag").and_then(|v| v.to_str().ok()),
            Some(etag.as_str()),
        );
        assert_eq!(
            res.headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok()),
            Some("public, max-age=86400"),
        );
        assert!(test::read_body(res).await.is_empty());

        // Once ordered, position 0 wins even if older.
        assert!(
            db::image::place::queries::set_positions(
                place_id,
                "user",
                vec![older, newer],
                &image_pool
            )
            .await?
        );
        let req = TestRequest::get()
            .uri(&format!("/places/{place_id}/images/primary"))
            .insert_header((header::IF_NONE_MATCH, etag.clone()))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 200);
        let new_etag = res
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .expect("primary image should set an ETag");
        assert_ne!(new_etag, etag);
        assert_eq!(test::read_body(res).await.to_vec(), older_bytes);

        Ok(())
    }

    #[test]
    async fn primary_image_not_found_without_images() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/places").service(super::get_primary_by_place_id)),
        )
        .await;

        let req = TestRequest::get()
            .uri(&format!("/places/{place_id}/images/primary"))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 404);

        let req = TestRequest::get()
            .uri(&format!("/places/{place_id}/images/primary?w=0"))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 400);

        Ok(())
    }

    #[test]
    async fn image_not_found_for_unknown_id() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/places").service(super::get_by_place_id_and_image_id)),
        )
        .await;

        let req = TestRequest::get()
            .uri(&format!("/places/{place_id}/images/9999"))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 404);

        Ok(())
    }

    #[test]
    async fn image_not_found_when_place_does_not_match() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let other_id = insert_place(&main_pool, 2).await?;
        let image_id = insert_image(&image_pool, place_id, "report", encode_png(4, 2)).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/places").service(super::get_by_place_id_and_image_id)),
        )
        .await;

        let req = TestRequest::get()
            .uri(&format!("/places/{other_id}/images/{image_id}"))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 404);

        Ok(())
    }

    #[test]
    async fn image_rejects_zero_dimension() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let image_id = insert_image(&image_pool, place_id, "report", encode_png(4, 2)).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/places").service(super::get_by_place_id_and_image_id)),
        )
        .await;

        let req = TestRequest::get()
            .uri(&format!("/places/{place_id}/images/{image_id}?w=0"))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 400);

        Ok(())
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
    async fn post_requires_auth() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .app_data(Data::new(crate::db::image::test::pool()))
                .service(scope("/places").service(super::post)),
        )
        .await;

        let payload =
            serde_json::json!({ "data_base64": BASE64_STANDARD.encode(encode_png(4, 2)) })
                .to_string();
        let req = TestRequest::post()
            .uri("/places/42/images")
            .insert_header(ContentType::json())
            .set_payload(payload)
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        Ok(())
    }

    #[test]
    async fn post_creates_user_image_with_submitter() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let (user_id, secret) = seed_user_with_token(&main_pool).await?;
        let bytes = encode_png(4, 2);

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool.clone()))
                .service(scope("/places").service(super::post)),
        )
        .await;

        let payload =
            serde_json::json!({ "data_base64": BASE64_STANDARD.encode(&bytes) }).to_string();
        let req = TestRequest::post()
            .uri(&format!("/places/{place_id}/images"))
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .insert_header(ContentType::json())
            .set_payload(payload)
            .to_request();
        let res: super::ListItem = test::call_and_read_body_json(&app, req).await;

        assert_eq!(res.place_id, place_id);
        assert_eq!(res.r#type, "user");
        assert_eq!(res.created_by, Some(user_id));
        assert_eq!(
            res.author.as_ref().map(|a| (a.id, a.name.as_str())),
            Some((user_id, "tester"))
        );
        assert_eq!(res.width, 4);
        assert_eq!(res.height, 2);

        let stored = db::image::place::queries::select_by_id(res.id, &image_pool).await?;
        assert_eq!(stored.image_data, bytes);
        assert_eq!(stored.r#type, "user");
        assert_eq!(stored.created_by, Some(user_id));

        Ok(())
    }

    #[test]
    async fn post_returns_not_found_for_unknown_place() -> Result<()> {
        let main_pool = pool();
        let (_, secret) = seed_user_with_token(&main_pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(crate::db::image::test::pool()))
                .service(scope("/places").service(super::post)),
        )
        .await;

        let payload =
            serde_json::json!({ "data_base64": BASE64_STANDARD.encode(encode_png(4, 2)) })
                .to_string();
        let req = TestRequest::post()
            .uri("/places/9999/images")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .insert_header(ContentType::json())
            .set_payload(payload)
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);

        Ok(())
    }

    #[test]
    async fn post_rejects_invalid_image() -> Result<()> {
        let main_pool = pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let (_, secret) = seed_user_with_token(&main_pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(crate::db::image::test::pool()))
                .service(scope("/places").service(super::post)),
        )
        .await;

        let payload = serde_json::json!({
            "data_base64": BASE64_STANDARD.encode(b"not an image"),
        })
        .to_string();
        let req = TestRequest::post()
            .uri(&format!("/places/{place_id}/images"))
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .insert_header(ContentType::json())
            .set_payload(payload)
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        Ok(())
    }

    async fn seed_user(
        name: &str,
        roles: &[Role],
        pool: &crate::db::main::MainPool,
    ) -> Result<(i64, String)> {
        let user = db::main::user::queries::insert(name, "", pool).await?;
        let user = db::main::user::queries::set_roles(user.id, roles, pool).await?;
        let secret = format!("{name}-secret");
        db::main::access_token::queries::insert(
            user.id,
            String::new(),
            secret.clone(),
            roles.to_vec(),
            pool,
        )
        .await?;
        Ok((user.id, secret))
    }

    /// Insert a `type = "user"` image attributed to `created_by`.
    async fn insert_owned_image(
        image_pool: &crate::db::image::ImagePool,
        place_id: i64,
        created_by: Option<i64>,
    ) -> Result<i64> {
        let bytes = encode_png(4, 2);
        let size_bytes = bytes.len() as i64;
        let args = ImageInsertArgs {
            place_id,
            r#type: "user".to_string(),
            image_data: bytes,
            width: 4,
            height: 2,
            size_bytes,
            created_by,
        };
        let image = db::image::place::queries::insert(args, image_pool).await?;
        Ok(image.id)
    }

    #[test]
    async fn delete_requires_auth() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let image_id = insert_owned_image(&image_pool, place_id, None).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/places").service(super::delete_by_place_id_and_image_id)),
        )
        .await;

        let req = TestRequest::delete()
            .uri(&format!("/places/{place_id}/images/{image_id}"))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        Ok(())
    }

    #[test]
    async fn delete_owner_removes_own_image() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let (user_id, secret) = seed_user("owner", &[Role::User], &main_pool).await?;
        let image_id = insert_owned_image(&image_pool, place_id, Some(user_id)).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool.clone()))
                .service(scope("/places").service(super::delete_by_place_id_and_image_id)),
        )
        .await;

        let req = TestRequest::delete()
            .uri(&format!("/places/{place_id}/images/{image_id}"))
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .to_request();
        let res: super::ListItem = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.id, image_id);
        assert_eq!(res.created_by, Some(user_id));
        assert_eq!(
            res.author.as_ref().map(|a| (a.id, a.name.as_str())),
            Some((user_id, "owner"))
        );

        // Actually gone.
        assert!(
            db::image::place::queries::select_meta_by_id(image_id, &image_pool)
                .await
                .is_err()
        );

        Ok(())
    }

    #[test]
    async fn delete_other_users_image_is_forbidden() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let (owner_id, _) = seed_user("owner", &[Role::User], &main_pool).await?;
        let (_, other_secret) = seed_user("other", &[Role::User], &main_pool).await?;
        let image_id = insert_owned_image(&image_pool, place_id, Some(owner_id)).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool.clone()))
                .service(scope("/places").service(super::delete_by_place_id_and_image_id)),
        )
        .await;

        let req = TestRequest::delete()
            .uri(&format!("/places/{place_id}/images/{image_id}"))
            .insert_header((header::AUTHORIZATION, format!("Bearer {other_secret}")))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        // Still there.
        assert!(
            db::image::place::queries::select_meta_by_id(image_id, &image_pool)
                .await
                .is_ok()
        );

        Ok(())
    }

    #[test]
    async fn delete_admin_can_remove_any_image() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let (owner_id, _) = seed_user("owner", &[Role::User], &main_pool).await?;
        let (_, admin_secret) = seed_user("admin", &[Role::Admin], &main_pool).await?;
        let image_id = insert_owned_image(&image_pool, place_id, Some(owner_id)).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool.clone()))
                .service(scope("/places").service(super::delete_by_place_id_and_image_id)),
        )
        .await;

        let req = TestRequest::delete()
            .uri(&format!("/places/{place_id}/images/{image_id}"))
            .insert_header((header::AUTHORIZATION, format!("Bearer {admin_secret}")))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::OK);

        assert!(
            db::image::place::queries::select_meta_by_id(image_id, &image_pool)
                .await
                .is_err()
        );

        Ok(())
    }

    #[test]
    async fn delete_root_can_remove_any_image() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let (_, root_secret) = seed_user("root", &[Role::Root], &main_pool).await?;
        // Unattributed image: only a privileged role may remove it.
        let image_id = insert_owned_image(&image_pool, place_id, None).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool.clone()))
                .service(scope("/places").service(super::delete_by_place_id_and_image_id)),
        )
        .await;

        let req = TestRequest::delete()
            .uri(&format!("/places/{place_id}/images/{image_id}"))
            .insert_header((header::AUTHORIZATION, format!("Bearer {root_secret}")))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::OK);

        assert!(
            db::image::place::queries::select_meta_by_id(image_id, &image_pool)
                .await
                .is_err()
        );

        Ok(())
    }

    #[test]
    async fn delete_unattributed_image_is_forbidden_for_regular_user() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let (_, secret) = seed_user("user", &[Role::User], &main_pool).await?;
        let image_id = insert_owned_image(&image_pool, place_id, None).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/places").service(super::delete_by_place_id_and_image_id)),
        )
        .await;

        let req = TestRequest::delete()
            .uri(&format!("/places/{place_id}/images/{image_id}"))
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        Ok(())
    }

    #[test]
    async fn delete_unknown_image_returns_not_found() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let (_, secret) = seed_user("user", &[Role::User], &main_pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/places").service(super::delete_by_place_id_and_image_id)),
        )
        .await;

        let req = TestRequest::delete()
            .uri(&format!("/places/{place_id}/images/9999"))
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);

        Ok(())
    }

    #[test]
    async fn delete_image_from_wrong_place_returns_not_found() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let other_place_id = insert_place(&main_pool, 2).await?;
        let (user_id, secret) = seed_user("owner", &[Role::User], &main_pool).await?;
        let image_id = insert_owned_image(&image_pool, place_id, Some(user_id)).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool.clone()))
                .service(scope("/places").service(super::delete_by_place_id_and_image_id)),
        )
        .await;

        let req = TestRequest::delete()
            .uri(&format!("/places/{other_place_id}/images/{image_id}"))
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);

        // Not deleted.
        assert!(
            db::image::place::queries::select_meta_by_id(image_id, &image_pool)
                .await
                .is_ok()
        );

        Ok(())
    }

    #[test]
    async fn list_requires_auth() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .app_data(Data::new(crate::db::image::test::pool()))
                .service(scope("/users").service(super::get_me)),
        )
        .await;

        let req = TestRequest::get()
            .uri("/users/me/place-images")
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        Ok(())
    }

    #[test]
    async fn list_returns_only_own_images_newest_first() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let (user_id, secret) = seed_user("owner", &[Role::User], &main_pool).await?;
        let (other_id, _) = seed_user("other", &[Role::User], &main_pool).await?;

        let first = insert_owned_image(&image_pool, place_id, Some(user_id)).await?;
        insert_owned_image(&image_pool, place_id, Some(other_id)).await?;
        let second = insert_owned_image(&image_pool, place_id, Some(user_id)).await?;
        insert_owned_image(&image_pool, place_id, None).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/users").service(super::get_me)),
        )
        .await;

        let req = TestRequest::get()
            .uri("/users/me/place-images")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .to_request();
        let res: Vec<super::ListItem> = test::call_and_read_body_json(&app, req).await;

        let ids: Vec<i64> = res.iter().map(|it| it.id).collect();
        assert_eq!(vec![second, first], ids);
        assert!(res.iter().all(|it| it.created_by == Some(user_id)));
        assert!(res
            .iter()
            .all(|it| it.author.as_ref().map(|a| a.name.as_str()) == Some("owner")));

        Ok(())
    }

    #[test]
    async fn list_returns_empty_when_user_has_no_images() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let (_, secret) = seed_user("empty", &[Role::User], &main_pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/users").service(super::get_me)),
        )
        .await;

        let req = TestRequest::get()
            .uri("/users/me/place-images")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .to_request();
        let res: Vec<super::ListItem> = test::call_and_read_body_json(&app, req).await;
        assert!(res.is_empty());

        Ok(())
    }

    #[test]
    async fn get_recent_requires_auth() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .app_data(Data::new(crate::db::image::test::pool()))
                .service(scope("/place-images").service(super::get_recent)),
        )
        .await;

        let req = TestRequest::get().uri("/place-images").to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        Ok(())
    }

    #[test]
    async fn get_recent_forbidden_for_regular_user() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let (_, secret) = seed_user("user", &[Role::User], &main_pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/place-images").service(super::get_recent)),
        )
        .await;

        let req = TestRequest::get()
            .uri("/place-images")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        Ok(())
    }

    #[test]
    async fn get_recent_lists_newest_across_places_and_respects_limit() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_a = insert_place(&main_pool, 1).await?;
        let place_b = insert_place(&main_pool, 2).await?;
        let (_, secret) = seed_user("admin", &[Role::Admin], &main_pool).await?;

        let first = insert_owned_image(&image_pool, place_a, None).await?;
        let second = insert_owned_image(&image_pool, place_b, None).await?;
        let third = insert_owned_image(&image_pool, place_a, None).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/place-images").service(super::get_recent)),
        )
        .await;

        let req = TestRequest::get()
            .uri("/place-images")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .to_request();
        let res: Vec<super::ListItem> = test::call_and_read_body_json(&app, req).await;
        let ids: Vec<i64> = res.iter().map(|it| it.id).collect();
        assert_eq!(vec![third, second, first], ids);

        let req = TestRequest::get()
            .uri("/place-images?limit=2")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .to_request();
        let res: Vec<super::ListItem> = test::call_and_read_body_json(&app, req).await;
        let ids: Vec<i64> = res.iter().map(|it| it.id).collect();
        assert_eq!(vec![third, second], ids);

        Ok(())
    }

    #[test]
    async fn get_recent_allowed_for_root() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let (_, secret) = seed_user("root", &[Role::Root], &main_pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/place-images").service(super::get_recent)),
        )
        .await;

        let req = TestRequest::get()
            .uri("/place-images")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::OK);

        Ok(())
    }

    #[test]
    async fn get_recent_rejects_invalid_limit() -> Result<()> {
        let main_pool = pool();
        let (_, secret) = seed_user("admin", &[Role::Admin], &main_pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(crate::db::image::test::pool()))
                .service(scope("/place-images").service(super::get_recent)),
        )
        .await;

        for limit in ["0", "1001"] {
            let req = TestRequest::get()
                .uri(&format!("/place-images?limit={limit}"))
                .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
                .to_request();
            let res = test::call_service(&app, req).await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        }

        Ok(())
    }

    async fn put_order(
        main_pool: crate::db::main::MainPool,
        image_pool: crate::db::image::ImagePool,
        place: &str,
        secret: Option<&str>,
        body: serde_json::Value,
    ) -> actix_web::dev::ServiceResponse {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/places").service(super::put_order)),
        )
        .await;
        let mut req = TestRequest::put()
            .uri(&format!("/places/{place}/images/order"))
            .insert_header(ContentType::json())
            .set_payload(body.to_string());
        if let Some(secret) = secret {
            req = req.insert_header((header::AUTHORIZATION, format!("Bearer {secret}")));
        }
        test::call_service(&app, req.to_request()).await
    }

    async fn positions(
        image_pool: &crate::db::image::ImagePool,
        ids: &[i64],
    ) -> Result<Vec<Option<i64>>> {
        let mut res = vec![];
        for id in ids {
            res.push(
                db::image::place::queries::select_meta_by_id(*id, image_pool)
                    .await?
                    .position,
            );
        }
        Ok(res)
    }

    #[test]
    async fn put_order_requires_auth() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let a = insert_owned_image(&image_pool, place_id, None).await?;

        let res = put_order(
            main_pool,
            image_pool,
            &place_id.to_string(),
            None,
            serde_json::json!({ "image_ids": [a] }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        Ok(())
    }

    #[test]
    async fn put_order_forbidden_for_regular_user() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let (user_id, secret) = seed_user("owner", &[Role::User], &main_pool).await?;
        // Even the uploader of every photo may not reorder them
        let a = insert_owned_image(&image_pool, place_id, Some(user_id)).await?;
        let b = insert_owned_image(&image_pool, place_id, Some(user_id)).await?;

        let res = put_order(
            main_pool,
            image_pool.clone(),
            &place_id.to_string(),
            Some(&secret),
            serde_json::json!({ "image_ids": [a, b] }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert_eq!(vec![None, None], positions(&image_pool, &[a, b]).await?);

        Ok(())
    }

    #[test]
    async fn put_order_admin_reorders_and_list_follows() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let (_, secret) = seed_user("admin", &[Role::Admin], &main_pool).await?;
        let a = insert_owned_image(&image_pool, place_id, None).await?;
        let b = insert_owned_image(&image_pool, place_id, None).await?;
        let c = insert_owned_image(&image_pool, place_id, None).await?;

        let res = put_order(
            main_pool.clone(),
            image_pool.clone(),
            &place_id.to_string(),
            Some(&secret),
            serde_json::json!({ "image_ids": [c, a, b] }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        let res: Vec<super::ListItem> = test::read_body_json(res).await;
        let order: Vec<(i64, Option<i64>)> = res.iter().map(|it| (it.id, it.position)).collect();
        assert_eq!(vec![(c, Some(0)), (a, Some(1)), (b, Some(2))], order);

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/places").service(super::get_by_place_id)),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/places/{place_id}/images?type=user"))
            .to_request();
        let res: Vec<super::ListItem> = test::call_and_read_body_json(&app, req).await;
        let ids: Vec<i64> = res.iter().map(|it| it.id).collect();
        assert_eq!(vec![c, a, b], ids);

        Ok(())
    }

    #[test]
    async fn put_order_allowed_for_root() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let (_, secret) = seed_user("root", &[Role::Root], &main_pool).await?;
        let a = insert_owned_image(&image_pool, place_id, None).await?;
        let b = insert_owned_image(&image_pool, place_id, None).await?;

        let res = put_order(
            main_pool,
            image_pool.clone(),
            &place_id.to_string(),
            Some(&secret),
            serde_json::json!({ "image_ids": [b, a] }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            vec![Some(0), Some(1)],
            positions(&image_pool, &[b, a]).await?
        );

        Ok(())
    }

    #[test]
    async fn put_order_unknown_place_returns_not_found() -> Result<()> {
        let main_pool = pool();
        let (_, secret) = seed_user("admin", &[Role::Admin], &main_pool).await?;

        let res = put_order(
            main_pool,
            crate::db::image::test::pool(),
            "9999",
            Some(&secret),
            serde_json::json!({ "image_ids": [1] }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);

        Ok(())
    }

    #[test]
    async fn put_order_rejects_stale_list() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let (_, secret) = seed_user("admin", &[Role::Admin], &main_pool).await?;
        let a = insert_owned_image(&image_pool, place_id, None).await?;
        let b = insert_owned_image(&image_pool, place_id, None).await?;
        // Uploaded after the admin loaded the list
        let c = insert_owned_image(&image_pool, place_id, None).await?;

        let res = put_order(
            main_pool,
            image_pool.clone(),
            &place_id.to_string(),
            Some(&secret),
            serde_json::json!({ "image_ids": [b, a] }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::CONFLICT);
        assert_eq!(
            vec![None, None, None],
            positions(&image_pool, &[a, b, c]).await?
        );

        Ok(())
    }

    #[test]
    async fn put_order_rejects_foreign_and_report_ids() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let other_place_id = insert_place(&main_pool, 2).await?;
        let (_, secret) = seed_user("admin", &[Role::Admin], &main_pool).await?;
        let a = insert_owned_image(&image_pool, place_id, None).await?;
        let report = insert_image(&image_pool, place_id, "report", encode_png(4, 2)).await?;
        let foreign = insert_owned_image(&image_pool, other_place_id, None).await?;

        for smuggled in [report, foreign] {
            let res = put_order(
                main_pool.clone(),
                image_pool.clone(),
                &place_id.to_string(),
                Some(&secret),
                serde_json::json!({ "image_ids": [a, smuggled] }),
            )
            .await;
            assert_eq!(res.status(), StatusCode::CONFLICT);
        }
        assert_eq!(
            vec![None, None, None],
            positions(&image_pool, &[a, report, foreign]).await?
        );

        Ok(())
    }

    #[test]
    async fn put_order_rejects_duplicates_and_empty_list() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let place_id = insert_place(&main_pool, 1).await?;
        let (_, secret) = seed_user("admin", &[Role::Admin], &main_pool).await?;
        let a = insert_owned_image(&image_pool, place_id, None).await?;
        let b = insert_owned_image(&image_pool, place_id, None).await?;

        for body in [
            serde_json::json!({ "image_ids": [a, a, b] }),
            serde_json::json!({ "image_ids": [] }),
        ] {
            let res = put_order(
                main_pool.clone(),
                image_pool.clone(),
                &place_id.to_string(),
                Some(&secret),
                body,
            )
            .await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        }
        assert_eq!(vec![None, None], positions(&image_pool, &[a, b]).await?);

        Ok(())
    }
}
