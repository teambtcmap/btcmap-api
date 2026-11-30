use crate::db;
use crate::db::image::ImagePool;
use crate::service::og;
use crate::Result;
use actix_web::HttpResponse;

pub mod element;

/// Serve the OpenGraph card cached under `id`, rendering and caching a new one
/// centred on `(lat, lon)` on a miss.
pub async fn respond(
    id: String,
    lat: f64,
    lon: f64,
    image_pool: &ImagePool,
) -> Result<HttpResponse> {
    if let Some(cached) = db::image::og::queries::select_by_id(&id, image_pool).await? {
        return Ok(HttpResponse::Ok()
            .content_type(format!("image/{}", cached.format))
            .body(cached.image_data));
    }

    let payload = og::render(lat, lon).await?;
    let size = payload.data.len() as i64;
    db::image::og::queries::upsert(
        id,
        payload.data.clone(),
        payload.width,
        payload.height,
        payload.format.to_owned(),
        size,
        image_pool,
    )
    .await?;

    Ok(HttpResponse::Ok()
        .content_type(format!("image/{}", payload.format))
        .body(payload.data))
}
