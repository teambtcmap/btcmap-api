use rusqlite::Row;
use std::sync::OnceLock;

pub const TABLE_NAME: &str = "og";

#[derive(strum::AsRefStr, strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum Columns {
    Id,
    ImageData,
    Width,
    Height,
    Format,
    Size,
    CreatedAt,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct OgImage {
    pub id: String,
    pub image_data: Vec<u8>,
    pub width: i64,
    pub height: i64,
    pub format: String,
    pub size: i64,
    pub created_at: time::OffsetDateTime,
}

impl OgImage {
    pub fn projection() -> &'static str {
        static PROJECTION: OnceLock<String> = OnceLock::new();
        PROJECTION.get_or_init(|| {
            [
                Columns::Id,
                Columns::ImageData,
                Columns::Width,
                Columns::Height,
                Columns::Format,
                Columns::Size,
                Columns::CreatedAt,
            ]
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>()
            .join(", ")
        })
    }

    pub const fn mapper() -> fn(&Row) -> rusqlite::Result<Self> {
        |row| {
            Ok(Self {
                id: row.get(Columns::Id.as_ref())?,
                image_data: row.get(Columns::ImageData.as_ref())?,
                width: row.get(Columns::Width.as_ref())?,
                height: row.get(Columns::Height.as_ref())?,
                format: row.get(Columns::Format.as_ref())?,
                size: row.get(Columns::Size.as_ref())?,
                created_at: row.get(Columns::CreatedAt.as_ref())?,
            })
        }
    }
}
