use rusqlite::Row;
use std::sync::OnceLock;
use time::OffsetDateTime;

pub const TABLE_NAME: &str = "place_submission_comment";

#[derive(strum::AsRefStr, strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum Columns {
    Id,
    PlaceSubmissionId,
    UserId,
    Comment,
    CreatedAt,
    UpdatedAt,
    DeletedAt,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlaceSubmissionComment {
    pub id: i64,
    pub place_submission_id: i64,
    pub user_id: i64,
    pub comment: String,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub deleted_at: Option<OffsetDateTime>,
}

impl PlaceSubmissionComment {
    pub fn projection() -> &'static str {
        static PROJECTION: OnceLock<String> = OnceLock::new();
        PROJECTION.get_or_init(|| {
            [
                Columns::Id,
                Columns::PlaceSubmissionId,
                Columns::UserId,
                Columns::Comment,
                Columns::CreatedAt,
                Columns::UpdatedAt,
                Columns::DeletedAt,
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
                place_submission_id: row.get(Columns::PlaceSubmissionId.as_ref())?,
                user_id: row.get(Columns::UserId.as_ref())?,
                comment: row.get(Columns::Comment.as_ref())?,
                created_at: row.get(Columns::CreatedAt.as_ref())?,
                updated_at: row.get(Columns::UpdatedAt.as_ref())?,
                deleted_at: row.get(Columns::DeletedAt.as_ref())?,
            })
        }
    }
}
