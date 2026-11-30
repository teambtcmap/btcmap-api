use crate::Result;
use image::imageops::overlay;
use image::RgbaImage;
use include_dir::include_dir;
use include_dir::Dir;

static ICONS_DIR: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/icons");

pub const OG_WIDTH: i64 = 600;
pub const OG_HEIGHT: i64 = 315;

/// Zoom the static map is rendered at.
const ZOOM: f64 = 17.0;
/// OpenFreeMap style used for the map. The names are the ones hosted by
/// OpenFreeMap: `liberty`, `bright`, `positron`, `dark`, `fiord`.
const STYLE: &str = "liberty";
/// JPEG quality of the rendered card.
const JPEG_QUALITY: u8 = 80;
/// Offset from the marker sprite's top-left corner to its tip. The tip is
/// anchored on the element's coordinate.
const MARKER_TIP_OFFSET: (i64, i64) = (20, 53);

#[derive(Debug)]
pub struct OgImagePayload {
    pub width: i64,
    pub height: i64,
    pub format: &'static str,
    pub data: Vec<u8>,
}

/// Render a 600x315 map card centred on the given coordinate.
pub async fn render(lat: f64, lon: f64) -> Result<OgImagePayload> {
    let width = OG_WIDTH as u32;
    let height = OG_HEIGHT as u32;

    // Rasterize the OpenFreeMap vector style centred on the element. Rendering
    // is heavy, so the crate runs it on a blocking thread and serializes
    // concurrent renders behind its own renderer.
    let image = rustaticmap::render_image(rustaticmap::Request {
        lat: Some(lat),
        lon: Some(lon),
        zoom: Some(ZOOM),
        width: Some(width),
        height: Some(height),
        style: STYLE.to_owned(),
        format: "jpeg".to_owned(),
        quality: Some(JPEG_QUALITY),
        ..Default::default()
    })
    .await?;

    let marker = ICONS_DIR
        .get_file("marker.png")
        .map(|file| file.contents().to_vec());

    actix_web::web::block(move || compose(image, marker)).await?
}

fn compose(mut canvas: RgbaImage, marker: Option<Vec<u8>>) -> Result<OgImagePayload> {
    if let Some(marker) = marker {
        if let Ok(marker) = image::load_from_memory(&marker) {
            let marker = marker.to_rgba8();
            let x = canvas.width() as i64 / 2 - MARKER_TIP_OFFSET.0;
            let y = canvas.height() as i64 / 2 - MARKER_TIP_OFFSET.1;
            overlay(&mut canvas, &marker, x, y);
        }
    }

    let width = canvas.width() as i64;
    let height = canvas.height() as i64;
    let data = rustaticmap::encode(
        canvas,
        rustaticmap::OutputFormat::Jpeg {
            quality: JPEG_QUALITY,
        },
    )?;

    Ok(OgImagePayload {
        width,
        height,
        format: "jpeg",
        data,
    })
}
