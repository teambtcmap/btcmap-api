use crate::db;
use crate::db::image::ImagePool;
use crate::db::main::element::schema::Element;
use crate::db::main::MainPool;
use crate::Result;
use actix_web::{
    get,
    web::{Data, Path},
    HttpResponse, Responder,
};

/// Serve a place's OpenGraph card, rendering and caching it on a cache miss.
pub async fn respond(element: &Element, image_pool: &ImagePool) -> Result<HttpResponse> {
    super::respond(
        format!("place:{}", element.id),
        element.lat(),
        element.lon(),
        image_pool,
    )
    .await
}

#[get("/og/element/{id}")]
pub async fn get_element(
    id: Path<String>,
    pool: Data<MainPool>,
    image_pool: Data<ImagePool>,
) -> Result<impl Responder> {
    let Ok(element) =
        db::main::element::queries::select_by_id_or_osm_id(id.into_inner(), &pool).await
    else {
        return Err("Element not found".into());
    };
    respond(&element, &image_pool).await
}
