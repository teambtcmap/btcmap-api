use rusqlite::Row;
use std::sync::OnceLock;
use time::OffsetDateTime;

pub const TABLE_NAME: &str = "user";

#[derive(strum::AsRefStr, strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum Columns {
    UserId,
    ImageData,
    Width,
    Height,
    SizeBytes,
    CreatedAt,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct UserAvatar {
    pub user_id: i64,
    pub image_data: Vec<u8>,
    pub width: i64,
    pub height: i64,
    pub size_bytes: i64,
    pub created_at: OffsetDateTime,
}

impl UserAvatar {
    pub fn projection() -> &'static str {
        static PROJECTION: OnceLock<String> = OnceLock::new();
        PROJECTION.get_or_init(|| {
            [
                Columns::UserId,
                Columns::ImageData,
                Columns::Width,
                Columns::Height,
                Columns::SizeBytes,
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
                user_id: row.get(Columns::UserId.as_ref())?,
                image_data: row.get(Columns::ImageData.as_ref())?,
                width: row.get(Columns::Width.as_ref())?,
                height: row.get(Columns::Height.as_ref())?,
                size_bytes: row.get(Columns::SizeBytes.as_ref())?,
                created_at: row.get(Columns::CreatedAt.as_ref())?,
            })
        }
    }
}
