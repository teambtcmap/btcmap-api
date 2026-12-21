use rusqlite::Row;
use serde_json::{Map, Value};
use std::sync::OnceLock;
use time::{
    format_description::well_known::Iso8601, macros::format_description, Date, OffsetDateTime,
};

pub const TABLE_NAME: &str = "osm_element";

#[derive(strum::AsRefStr, strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum Columns {
    Id,
    Type,
    OsmId,
    Version,
    Visible,
    InScope,
    Tags,
    Lat,
    Lon,
    Members,
    ChangesetId,
    Uid,
    User,
    EditedAt,
    FirstSeenAt,
    LastSeenAt,
    RemovedAt,
    RemovalReason,
    LastSequence,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OsmElement {
    pub id: i64,
    pub r#type: String,
    pub osm_id: i64,
    pub version: i64,
    pub visible: bool,
    pub in_scope: bool,
    pub tags: Map<String, Value>,
    pub lat: f64,
    pub lon: f64,
    pub members: Option<Value>,
    pub changeset_id: Option<i64>,
    pub uid: Option<i64>,
    pub user: Option<String>,
    pub edited_at: OffsetDateTime,
    pub first_seen_at: OffsetDateTime,
    pub last_seen_at: OffsetDateTime,
    pub removed_at: Option<OffsetDateTime>,
    pub removal_reason: Option<String>,
    pub last_sequence: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OsmElementInput {
    pub r#type: String,
    pub osm_id: i64,
    pub version: i64,
    pub visible: bool,
    pub in_scope: bool,
    pub tags: Map<String, Value>,
    pub lat: f64,
    pub lon: f64,
    pub members: Option<Value>,
    pub changeset_id: Option<i64>,
    pub uid: Option<i64>,
    pub user: Option<String>,
    pub edited_at: OffsetDateTime,
    pub removed_at: Option<OffsetDateTime>,
    pub removal_reason: Option<String>,
    pub last_sequence: i64,
}

impl OsmElement {
    pub fn projection() -> &'static str {
        static PROJECTION: OnceLock<String> = OnceLock::new();
        PROJECTION.get_or_init(|| {
            [
                Columns::Id,
                Columns::Type,
                Columns::OsmId,
                Columns::Version,
                Columns::Visible,
                Columns::InScope,
                Columns::Tags,
                Columns::Lat,
                Columns::Lon,
                Columns::Members,
                Columns::ChangesetId,
                Columns::Uid,
                Columns::User,
                Columns::EditedAt,
                Columns::FirstSeenAt,
                Columns::LastSeenAt,
                Columns::RemovedAt,
                Columns::RemovalReason,
                Columns::LastSequence,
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

            Ok(OsmElement {
                id: row.get(Columns::Id.as_ref())?,
                r#type: row.get(Columns::Type.as_ref())?,
                osm_id: row.get(Columns::OsmId.as_ref())?,
                version: row.get(Columns::Version.as_ref())?,
                visible: row.get(Columns::Visible.as_ref())?,
                in_scope: row.get(Columns::InScope.as_ref())?,
                tags,
                lat: row.get(Columns::Lat.as_ref())?,
                lon: row.get(Columns::Lon.as_ref())?,
                members,
                changeset_id: row.get(Columns::ChangesetId.as_ref())?,
                uid: row.get(Columns::Uid.as_ref())?,
                user: row.get(Columns::User.as_ref())?,
                edited_at: row.get(Columns::EditedAt.as_ref())?,
                first_seen_at: row.get(Columns::FirstSeenAt.as_ref())?,
                last_seen_at: row.get(Columns::LastSeenAt.as_ref())?,
                removed_at: row.get(Columns::RemovedAt.as_ref())?,
                removal_reason: row.get(Columns::RemovalReason.as_ref())?,
                last_sequence: row.get(Columns::LastSequence.as_ref())?,
            })
        }
    }

    pub fn tag(&self, name: &str) -> &Value {
        self.tags.get(name).unwrap_or(&Value::Null)
    }

    pub fn tag_str(&self, name: &str) -> &str {
        self.tags
            .get(name)
            .and_then(|it| it.as_str())
            .unwrap_or_default()
    }

    pub fn up_to_date(&self) -> bool {
        match self.days_since_verified() {
            Some(days) => days < 365,
            None => false,
        }
    }

    pub fn days_since_verified(&self) -> Option<i64> {
        self.verification_date()
            .map(|it| (OffsetDateTime::now_utc() - it).whole_days())
    }

    pub fn verification_date(&self) -> Option<OffsetDateTime> {
        let mut most_recent_date = "";

        for tag in [
            "survey:date",
            "check_date",
            "check_date:currency:XBT",
            "source:date",
        ] {
            let value = self.tag_str(tag);
            if Date::parse(value, format_description!("[year]-[month]-[day]")).is_ok()
                && value > most_recent_date
            {
                most_recent_date = value;
            }
        }

        OffsetDateTime::parse(
            &format!("{}T00:00:00Z", most_recent_date),
            &Iso8601::DEFAULT,
        )
        .ok()
    }

    pub fn is_merchant(&self) -> bool {
        !matches!(self.tag_str("amenity"), "atm" | "bureau_de_change",)
    }

    pub fn is_exchange(&self) -> bool {
        matches!(self.tag_str("amenity"), "atm" | "bureau_de_change")
    }
}
