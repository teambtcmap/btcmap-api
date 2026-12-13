use rusqlite::Row;
use serde_json::{Map, Value};
use std::sync::OnceLock;
use time::OffsetDateTime;

pub const TABLE_NAME: &str = "osm_changeset";

#[derive(strum::AsRefStr, strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum Columns {
    Id,
    Uid,
    User,
    OpenedAt,
    ClosedAt,
    NumChanges,
    Comment,
    Tags,
    BboxWest,
    BboxSouth,
    BboxEast,
    BboxNorth,
    SyncedAt,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OsmChangeset {
    pub id: i64,
    pub uid: Option<i64>,
    pub user: Option<String>,
    pub opened_at: Option<OffsetDateTime>,
    pub closed_at: Option<OffsetDateTime>,
    pub num_changes: Option<i64>,
    pub comment: Option<String>,
    pub tags: Map<String, Value>,
    pub bbox_west: Option<f64>,
    pub bbox_south: Option<f64>,
    pub bbox_east: Option<f64>,
    pub bbox_north: Option<f64>,
    pub synced_at: OffsetDateTime,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OsmChangesetInput {
    pub id: i64,
    pub uid: Option<i64>,
    pub user: Option<String>,
    pub opened_at: Option<OffsetDateTime>,
    pub closed_at: Option<OffsetDateTime>,
    pub num_changes: Option<i64>,
    pub comment: Option<String>,
    pub tags: Map<String, Value>,
    pub bbox_west: Option<f64>,
    pub bbox_south: Option<f64>,
    pub bbox_east: Option<f64>,
    pub bbox_north: Option<f64>,
}

impl OsmChangeset {
    pub fn projection() -> &'static str {
        static PROJECTION: OnceLock<String> = OnceLock::new();
        PROJECTION.get_or_init(|| {
            [
                Columns::Id,
                Columns::Uid,
                Columns::User,
                Columns::OpenedAt,
                Columns::ClosedAt,
                Columns::NumChanges,
                Columns::Comment,
                Columns::Tags,
                Columns::BboxWest,
                Columns::BboxSouth,
                Columns::BboxEast,
                Columns::BboxNorth,
                Columns::SyncedAt,
            ]
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>()
            .join(", ")
        })
    }

    pub const fn mapper() -> fn(&Row) -> rusqlite::Result<Self> {
        |row| {
            let tags: String = row.get(Columns::Tags.as_ref())?;
            let tags = serde_json::from_str(&tags).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    7,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;

            Ok(OsmChangeset {
                id: row.get(Columns::Id.as_ref())?,
                uid: row.get(Columns::Uid.as_ref())?,
                user: row.get(Columns::User.as_ref())?,
                opened_at: row.get(Columns::OpenedAt.as_ref())?,
                closed_at: row.get(Columns::ClosedAt.as_ref())?,
                num_changes: row.get(Columns::NumChanges.as_ref())?,
                comment: row.get(Columns::Comment.as_ref())?,
                tags,
                bbox_west: row.get(Columns::BboxWest.as_ref())?,
                bbox_south: row.get(Columns::BboxSouth.as_ref())?,
                bbox_east: row.get(Columns::BboxEast.as_ref())?,
                bbox_north: row.get(Columns::BboxNorth.as_ref())?,
                synced_at: row.get(Columns::SyncedAt.as_ref())?,
            })
        }
    }
}
