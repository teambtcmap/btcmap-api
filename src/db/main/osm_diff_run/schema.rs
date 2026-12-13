use rusqlite::Row;
use std::sync::OnceLock;
use time::OffsetDateTime;

pub const TABLE_NAME: &str = "osm_diff_run";

#[derive(strum::AsRefStr, strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum Columns {
    Id,
    Feed,
    Sequence,
    StateTime,
    FetchedAt,
    AppliedAt,
    Bytes,
    Versions,
    Created,
    Modified,
    Deleted,
    DurationMs,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OsmDiffRun {
    pub id: i64,
    pub feed: String,
    pub sequence: i64,
    pub state_time: Option<OffsetDateTime>,
    pub fetched_at: OffsetDateTime,
    pub applied_at: OffsetDateTime,
    pub bytes: Option<i64>,
    pub versions: i64,
    pub created: i64,
    pub modified: i64,
    pub deleted: i64,
    pub duration_ms: Option<i64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OsmDiffRunInput {
    pub feed: String,
    pub sequence: i64,
    pub state_time: Option<OffsetDateTime>,
    pub fetched_at: OffsetDateTime,
    pub applied_at: OffsetDateTime,
    pub bytes: Option<i64>,
    pub versions: i64,
    pub created: i64,
    pub modified: i64,
    pub deleted: i64,
    pub duration_ms: Option<i64>,
    pub error: Option<String>,
}

impl OsmDiffRun {
    pub fn projection() -> &'static str {
        static PROJECTION: OnceLock<String> = OnceLock::new();
        PROJECTION.get_or_init(|| {
            [
                Columns::Id,
                Columns::Feed,
                Columns::Sequence,
                Columns::StateTime,
                Columns::FetchedAt,
                Columns::AppliedAt,
                Columns::Bytes,
                Columns::Versions,
                Columns::Created,
                Columns::Modified,
                Columns::Deleted,
                Columns::DurationMs,
                Columns::Error,
            ]
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>()
            .join(", ")
        })
    }

    pub const fn mapper() -> fn(&Row) -> rusqlite::Result<Self> {
        |row| {
            Ok(OsmDiffRun {
                id: row.get(Columns::Id.as_ref())?,
                feed: row.get(Columns::Feed.as_ref())?,
                sequence: row.get(Columns::Sequence.as_ref())?,
                state_time: row.get(Columns::StateTime.as_ref())?,
                fetched_at: row.get(Columns::FetchedAt.as_ref())?,
                applied_at: row.get(Columns::AppliedAt.as_ref())?,
                bytes: row.get(Columns::Bytes.as_ref())?,
                versions: row.get(Columns::Versions.as_ref())?,
                created: row.get(Columns::Created.as_ref())?,
                modified: row.get(Columns::Modified.as_ref())?,
                deleted: row.get(Columns::Deleted.as_ref())?,
                duration_ms: row.get(Columns::DurationMs.as_ref())?,
                error: row.get(Columns::Error.as_ref())?,
            })
        }
    }
}
