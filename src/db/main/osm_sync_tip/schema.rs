use rusqlite::Row;
use std::sync::OnceLock;
use time::OffsetDateTime;

pub const TABLE_NAME: &str = "osm_sync_tip";

#[derive(strum::AsRefStr, strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum Columns {
    Id,
    Feed,
    Sequence,
    StateTime,
    UpdatedAt,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OsmSyncTip {
    pub id: i64,
    pub feed: String,
    pub sequence: i64,
    pub state_time: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

impl OsmSyncTip {
    pub fn projection() -> &'static str {
        static PROJECTION: OnceLock<String> = OnceLock::new();
        PROJECTION.get_or_init(|| {
            [
                Columns::Id,
                Columns::Feed,
                Columns::Sequence,
                Columns::StateTime,
                Columns::UpdatedAt,
            ]
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>()
            .join(", ")
        })
    }

    pub const fn mapper() -> fn(&Row) -> rusqlite::Result<Self> {
        |row| {
            Ok(OsmSyncTip {
                id: row.get(Columns::Id.as_ref())?,
                feed: row.get(Columns::Feed.as_ref())?,
                sequence: row.get(Columns::Sequence.as_ref())?,
                state_time: row.get(Columns::StateTime.as_ref())?,
                updated_at: row.get(Columns::UpdatedAt.as_ref())?,
            })
        }
    }
}
