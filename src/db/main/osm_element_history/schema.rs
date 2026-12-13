use rusqlite::Row;
use serde_json::{Map, Value};
use std::sync::OnceLock;
use time::OffsetDateTime;

pub const TABLE_NAME: &str = "osm_element_history";

#[derive(strum::AsRefStr, strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum Columns {
    Id,
    OsmType,
    OsmId,
    Version,
    Sequence,
    Visible,
    Tags,
    Lat,
    Lon,
    Members,
    ChangesetId,
    Uid,
    User,
    EditedAt,
    RecordedAt,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OsmElementHistory {
    pub id: i64,
    pub osm_type: String,
    pub osm_id: i64,
    pub version: i64,
    pub sequence: i64,
    pub visible: bool,
    pub tags: Map<String, Value>,
    pub lat: f64,
    pub lon: f64,
    pub members: Option<Value>,
    pub changeset_id: Option<i64>,
    pub uid: Option<i64>,
    pub user: Option<String>,
    pub edited_at: OffsetDateTime,
    pub recorded_at: OffsetDateTime,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OsmElementHistoryInput {
    pub osm_type: String,
    pub osm_id: i64,
    pub version: i64,
    pub sequence: i64,
    pub visible: bool,
    pub tags: Map<String, Value>,
    pub lat: f64,
    pub lon: f64,
    pub members: Option<Value>,
    pub changeset_id: Option<i64>,
    pub uid: Option<i64>,
    pub user: Option<String>,
    pub edited_at: OffsetDateTime,
}

impl OsmElementHistory {
    pub fn projection() -> &'static str {
        static PROJECTION: OnceLock<String> = OnceLock::new();
        PROJECTION.get_or_init(|| {
            [
                Columns::Id,
                Columns::OsmType,
                Columns::OsmId,
                Columns::Version,
                Columns::Sequence,
                Columns::Visible,
                Columns::Tags,
                Columns::Lat,
                Columns::Lon,
                Columns::Members,
                Columns::ChangesetId,
                Columns::Uid,
                Columns::User,
                Columns::EditedAt,
                Columns::RecordedAt,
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
                    6,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;

            let members: Option<String> = row.get(Columns::Members.as_ref())?;
            let members = members
                .map(|it| serde_json::from_str(&it))
                .transpose()
                .map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        9,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })?;

            Ok(OsmElementHistory {
                id: row.get(Columns::Id.as_ref())?,
                osm_type: row.get(Columns::OsmType.as_ref())?,
                osm_id: row.get(Columns::OsmId.as_ref())?,
                version: row.get(Columns::Version.as_ref())?,
                sequence: row.get(Columns::Sequence.as_ref())?,
                visible: row.get(Columns::Visible.as_ref())?,
                tags,
                lat: row.get(Columns::Lat.as_ref())?,
                lon: row.get(Columns::Lon.as_ref())?,
                members,
                changeset_id: row.get(Columns::ChangesetId.as_ref())?,
                uid: row.get(Columns::Uid.as_ref())?,
                user: row.get(Columns::User.as_ref())?,
                edited_at: row.get(Columns::EditedAt.as_ref())?,
                recorded_at: row.get(Columns::RecordedAt.as_ref())?,
            })
        }
    }
}
