use rusqlite::Row;
use serde_json::{json, Map, Value};
use std::sync::OnceLock;
use time::{format_description::well_known::Rfc3339, OffsetDateTime};
use url::Url;

use crate::service::overpass::OverpassElement;

pub const TABLE_NAME: &str = "element";

#[derive(strum::AsRefStr, strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum Columns {
    Id,
    OverpassData,
    OsmType,
    OsmId,
    Tags,
    Lat,
    Lon,
    CreatedAt,
    UpdatedAt,
    DeletedAt,
    Icon,
    Category,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub id: i64,
    pub overpass_data: OverpassElement,
    pub osm_type: String,
    pub osm_id: i64,
    pub tags: Map<String, Value>,
    pub icon: Option<String>,
    pub category: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub deleted_at: Option<OffsetDateTime>,
}

impl Element {
    pub fn projection() -> &'static str {
        static PROJECTION: OnceLock<String> = OnceLock::new();
        PROJECTION.get_or_init(|| {
            [
                Columns::Id,
                Columns::OverpassData,
                Columns::OsmType,
                Columns::OsmId,
                Columns::Tags,
                Columns::Lat,
                Columns::Lon,
                Columns::CreatedAt,
                Columns::UpdatedAt,
                Columns::DeletedAt,
                Columns::Icon,
                Columns::Category,
            ]
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>()
            .join(", ")
        })
    }

    pub const fn mapper() -> fn(&Row) -> rusqlite::Result<Element> {
        |row| {
            let overpass_data: String = row.get(Columns::OverpassData.as_ref())?;
            let overpass_data = serde_json::from_str(&overpass_data).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;

            let tags: String = row.get(Columns::Tags.as_ref())?;
            let tags = serde_json::from_str(&tags).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    2,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;

            Ok(Element {
                id: row.get(Columns::Id.as_ref())?,
                overpass_data,
                osm_type: row.get(Columns::OsmType.as_ref())?,
                osm_id: row.get(Columns::OsmId.as_ref())?,
                tags,
                icon: row.get(Columns::Icon.as_ref())?,
                category: row.get(Columns::Category.as_ref())?,
                lat: row.get(Columns::Lat.as_ref())?,
                lon: row.get(Columns::Lon.as_ref())?,
                created_at: row.get(Columns::CreatedAt.as_ref())?,
                updated_at: row.get(Columns::UpdatedAt.as_ref())?,
                deleted_at: row.get(Columns::DeletedAt.as_ref())?,
            })
        }
    }

    pub fn tag(&self, name: &str) -> &Value {
        self.tags.get(name).unwrap_or(&Value::Null)
    }

    pub fn name(&self, lang: Option<&str>) -> String {
        match lang {
            Some(lang) => {
                let mut name = self.overpass_data.tag(&format!("name:{}", lang));
                if name.is_empty() && lang != "en" {
                    name = self.overpass_data.tag("name:en");
                }
                if name.is_empty() {
                    name = self.overpass_data.tag("name");
                }
                if name.is_empty() {
                    "Unnamed".to_string()
                } else {
                    name.to_string()
                }
            }
            None => self.overpass_data.tag("name").to_string(),
        }
    }

    pub fn osm_url(&self) -> String {
        format!(
            "https://www.openstreetmap.org/{}/{}",
            self.osm_type, self.osm_id,
        )
    }

    pub fn osm_edit_url(&self) -> String {
        format!(
            "https://www.openstreetmap.org/edit?{}={}",
            self.osm_type, self.osm_id,
        )
    }

    pub fn lat(&self) -> f64 {
        self.overpass_data.coord().y
    }

    pub fn lon(&self) -> f64 {
        self.overpass_data.coord().x
    }

    pub fn supports_payment_provider(&self, provider: &str) -> bool {
        match &self.overpass_data.tags {
            Some(tags) => match tags.get(&format!("payment:{}", provider)) {
                Some(tag) => tag.is_string() && tag.as_str() == Some("yes"),
                None => false,
            },
            None => false,
        }
    }

    pub fn address(&self) -> Option<String> {
        let mut addr = String::new();
        let housenumber = self.overpass_data.tag("addr:housenumber");
        if !housenumber.is_empty() {
            addr.push_str(housenumber);
            addr.push(' ');
        }
        let street = self.overpass_data.tag("addr:street");
        if !street.is_empty() {
            addr.push_str(street);
            addr.push(' ');
        }
        let city = self.overpass_data.tag("addr:city");
        if !city.is_empty() {
            addr.push_str(city);
            addr.push(' ');
        }
        let postcode = self.overpass_data.tag("addr:postcode");
        if !postcode.is_empty() {
            addr.push_str(postcode);
            addr.push(' ');
        }
        let addr = addr.trim();
        if addr.is_empty() {
            None
        } else {
            Some(addr.to_string())
        }
    }

    pub fn opening_hours(&self) -> Option<String> {
        let res = self.overpass_data.tag("opening_hours");

        if res.is_empty() {
            None
        } else {
            Some(res.to_string())
        }
    }

    pub fn comment_count(&self) -> i64 {
        if self.tags.contains_key("comments") {
            self.tags["comments"].as_i64().unwrap_or(0)
        } else {
            0
        }
    }

    pub fn icon(&self, default: &str) -> String {
        self.icon.as_deref().unwrap_or(default).to_string()
    }

    /// Tags in the legacy shape where the Android icon and category live under
    /// the `icon:android` and `category` keys. Used by the v2/v3 sync endpoints
    /// now that they live in their own columns.
    pub fn legacy_tags(&self) -> Map<String, Value> {
        let mut tags = self.tags.clone();
        if let Some(icon) = &self.icon {
            tags.insert("icon:android".into(), Value::String(icon.clone()));
        }
        if let Some(category) = &self.category {
            tags.insert("category".into(), Value::String(category.clone()));
        }
        tags
    }

    pub fn verified_at(&self) -> Option<OffsetDateTime> {
        self.overpass_data.verification_date()
    }

    pub fn osm_id(&self) -> String {
        format!("{}:{}", self.osm_type, self.osm_id)
    }

    pub fn boosted_until(&self) -> Option<OffsetDateTime> {
        let boost_expires = self.tags.get("boost:expires")?.as_str()?;
        OffsetDateTime::parse(boost_expires, &Rfc3339).ok()
    }

    pub fn phone(&self) -> Option<String> {
        let Some(osm_tags) = &self.overpass_data.tags else {
            return None;
        };

        let variants = vec!["phone", "contact:phone"];

        for variant in variants {
            if osm_tags.contains_key(variant) && osm_tags[variant].is_string() {
                return Some(osm_tags[variant].as_str().unwrap_or("").to_string());
            }
        }

        None
    }

    pub fn email(&self) -> Option<String> {
        let Some(osm_tags) = &self.overpass_data.tags else {
            return None;
        };

        let variants = vec!["email", "contact:email"];

        for variant in variants {
            if osm_tags.contains_key(variant) && osm_tags[variant].is_string() {
                return Some(osm_tags[variant].as_str().unwrap_or("").to_string());
            }
        }

        None
    }

    pub fn website(&self) -> Option<String> {
        let Some(osm_tags) = &self.overpass_data.tags else {
            return None;
        };

        let variants = vec!["website", "contact:website"];

        for variant in variants {
            if osm_tags.contains_key(variant) && osm_tags[variant].is_string() {
                return Some(osm_tags[variant].as_str().unwrap_or("").to_string());
            }
        }

        None
    }

    pub fn twitter(&self) -> Option<String> {
        let Some(osm_tags) = &self.overpass_data.tags else {
            return None;
        };

        let key = "contact:twitter";

        if osm_tags.contains_key(key) && osm_tags[key].is_string() {
            let result = osm_tags[key].as_str().unwrap_or("");

            return if is_valid_url(result) {
                Some(result.to_string())
            } else {
                None
            };
        }

        None
    }

    pub fn facebook(&self) -> Option<String> {
        let Some(osm_tags) = &self.overpass_data.tags else {
            return None;
        };

        let key = "contact:facebook";

        if osm_tags.contains_key(key) && osm_tags[key].is_string() {
            let result = osm_tags[key].as_str().unwrap_or("");

            return if is_valid_url(result) {
                Some(result.to_string())
            } else {
                None
            };
        }

        None
    }

    pub fn telegram(&self) -> Option<String> {
        let Some(osm_tags) = &self.overpass_data.tags else {
            return None;
        };

        let key = "contact:telegram";

        if osm_tags.contains_key(key) && osm_tags[key].is_string() {
            let result = osm_tags[key].as_str().unwrap_or("");

            return if is_valid_url(result) {
                Some(result.to_string())
            } else {
                None
            };
        }

        None
    }

    pub fn instagram(&self) -> Option<String> {
        let Some(osm_tags) = &self.overpass_data.tags else {
            return None;
        };

        let key = "contact:instagram";

        if osm_tags.contains_key(key) && osm_tags[key].is_string() {
            let result = osm_tags[key].as_str().unwrap_or("");

            return if is_valid_url(result) {
                Some(result.to_string())
            } else {
                None
            };
        }

        None
    }

    pub fn line(&self) -> Option<String> {
        let Some(osm_tags) = &self.overpass_data.tags else {
            return None;
        };

        let key = "contact:line";

        if osm_tags.contains_key(key) && osm_tags[key].is_string() {
            let result = osm_tags[key].as_str().unwrap_or("");

            return if is_valid_url(result) {
                Some(result.to_string())
            } else {
                None
            };
        }

        None
    }

    pub fn required_app_url(&self) -> Option<String> {
        match &self.overpass_data.tags {
            Some(osm_tags) => match osm_tags.get("payment:lightning:companion_app_url") {
                Some(url) => url.as_str().map(Into::into),
                None => None,
            },
            None => None,
        }
    }

    pub fn description(&self) -> Option<String> {
        match &self.overpass_data.tags {
            Some(osm_tags) => match osm_tags.get("description") {
                Some(url) => url.as_str().map(Into::into),
                None => None,
            },
            None => None,
        }
    }

    pub fn image(&self) -> Option<String> {
        match &self.overpass_data.tags {
            Some(osm_tags) => match osm_tags.get("image") {
                Some(url) => url.as_str().map(Into::into),
                None => None,
            },
            None => None,
        }
    }

    pub fn payment_provider(&self) -> Option<String> {
        if let Some(osm_tags) = &self.overpass_data.tags {
            if osm_tags.get("payment:coinos") == Some(&json!("yes")) {
                return Some("coinos".to_string());
            }

            if osm_tags.get("payment:lightning:operator") == Some(&json!("square")) {
                return Some("square".to_string());
            }
        }

        None
    }

    pub fn is_merchant(&self) -> bool {
        let Some(osm_tags) = &self.overpass_data.tags else {
            return true;
        };

        !matches!(
            osm_tags.get("amenity").and_then(|v| v.as_str()),
            Some("atm") | Some("bureau_de_change"),
        )
    }

    pub fn is_exchange(&self) -> bool {
        let Some(osm_tags) = &self.overpass_data.tags else {
            return false;
        };

        matches!(
            osm_tags.get("amenity").and_then(|v| v.as_str()),
            Some("atm") | Some("bureau_de_change"),
        )
    }
}

fn is_valid_url(url: &str) -> bool {
    match Url::parse(url) {
        Ok(url) => url.scheme() == "http" || url.scheme() == "https",
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::overpass::OverpassElement;
    use serde_json::json;

    #[test]
    fn test_boosted_until_no_tag() {
        let element = Element {
            id: 1,
            overpass_data: OverpassElement::mock(1),
            osm_type: "node".into(),
            osm_id: 1,
            tags: Map::new(),
            icon: None,
            category: None,
            lat: None,
            lon: None,
            created_at: OffsetDateTime::now_utc(),
            updated_at: OffsetDateTime::now_utc(),
            deleted_at: None,
        };
        assert_eq!(element.boosted_until(), None);
    }

    #[test]
    fn test_boosted_until_valid_tag() {
        let mut tags = Map::new();
        tags.insert("boost:expires".to_string(), json!("2025-12-31T23:59:59Z"));
        let element = Element {
            id: 1,
            overpass_data: OverpassElement::mock(1),
            osm_type: "node".into(),
            osm_id: 1,
            tags,
            icon: None,
            category: None,
            lat: None,
            lon: None,
            created_at: OffsetDateTime::now_utc(),
            updated_at: OffsetDateTime::now_utc(),
            deleted_at: None,
        };
        let result = element.boosted_until();
        assert!(result.is_some());
        assert_eq!(
            result.unwrap(),
            OffsetDateTime::parse("2025-12-31T23:59:59Z", &Rfc3339).unwrap()
        );
    }

    #[test]
    fn test_boosted_until_malformed_tag() {
        let mut tags = Map::new();
        tags.insert("boost:expires".to_string(), json!("not-a-date"));
        let element = Element {
            id: 1,
            overpass_data: OverpassElement::mock(1),
            osm_type: "node".into(),
            osm_id: 1,
            tags,
            icon: None,
            category: None,
            lat: None,
            lon: None,
            created_at: OffsetDateTime::now_utc(),
            updated_at: OffsetDateTime::now_utc(),
            deleted_at: None,
        };
        assert_eq!(element.boosted_until(), None);
    }
}
