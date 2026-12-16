use rusqlite::Row;
use std::sync::OnceLock;
use time::OffsetDateTime;

pub const TABLE_NAME: &str = "element_comment";

#[derive(strum::AsRefStr, strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum Columns {
    Id,
    ElementId,
    UserId,
    Comment,
    Anonymous,
    PendingPayment,
    CreatedAt,
    UpdatedAt,
    DeletedAt,
}

#[derive(Debug, Eq, PartialEq, Hash)]
pub struct ElementComment {
    pub id: i64,
    pub element_id: i64,
    pub user_id: Option<i64>,
    pub comment: String,
    pub anonymous: bool,
    pub pending_payment: bool,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub deleted_at: Option<OffsetDateTime>,
}

impl ElementComment {
    pub fn projection() -> &'static str {
        static PROJECTION: OnceLock<String> = OnceLock::new();
        PROJECTION.get_or_init(|| {
            [
                Columns::Id,
                Columns::ElementId,
                Columns::UserId,
                Columns::Comment,
                Columns::Anonymous,
                Columns::PendingPayment,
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

    pub const fn mapper() -> fn(&Row) -> rusqlite::Result<ElementComment> {
        |row| {
            Ok(ElementComment {
                id: row.get(Columns::Id.as_ref())?,
                element_id: row.get(Columns::ElementId.as_ref())?,
                user_id: row.get(Columns::UserId.as_ref())?,
                comment: row.get(Columns::Comment.as_ref())?,
                anonymous: row.get(Columns::Anonymous.as_ref())?,
                pending_payment: row.get(Columns::PendingPayment.as_ref())?,
                created_at: row.get(Columns::CreatedAt.as_ref())?,
                updated_at: row.get(Columns::UpdatedAt.as_ref())?,
                deleted_at: row.get(Columns::DeletedAt.as_ref())?,
            })
        }
    }
}
