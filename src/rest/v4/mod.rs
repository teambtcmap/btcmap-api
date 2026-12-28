use geo::Contains;
use geo::LineString;
use geo::MultiPolygon;
use geo::Polygon;
use geojson::Geometry as GeoJsonGeometry;
use serde::Deserialize;

pub mod activity;
pub mod area_activity;
pub mod area_reports;
pub mod areas;
pub mod auth;
pub mod communities;
pub mod countries;
pub mod dashboard;
pub mod events;
pub mod invoices;
pub mod nostr;
pub mod notes;
pub mod osm;
pub mod osm_auth;
pub mod place_boosts;
pub mod place_comments;
pub mod place_history;
pub mod place_images;
pub mod place_issues;
pub mod place_reports;
pub mod place_submission_comments;
pub mod place_submissions;
pub mod places;
pub mod search;
pub mod top_editors;
#[cfg(test)]
mod ts_bindings;
pub mod user_avatars;
pub mod users;

/// Returns `true` when `(lon, lat)` is contained by at least one of the
/// supplied GeoJSON geometries. Callers are expected to do a cheap bbox
/// pre-filter first so this only runs on plausible candidates.
pub(crate) fn point_in_geometries(lon: f64, lat: f64, geometries: &[GeoJsonGeometry]) -> bool {
    if geometries.is_empty() {
        return false;
    }
    let coord = geo::coord!(x: lon, y: lat);
    for geometry in geometries {
        match &geometry.value {
            geojson::GeometryValue::MultiPolygon { .. } => {
                let multi_poly: MultiPolygon = (&geometry.value).try_into().unwrap();
                if multi_poly.contains(&coord) {
                    return true;
                }
            }
            geojson::GeometryValue::Polygon { .. } => {
                let poly: Polygon = (&geometry.value).try_into().unwrap();
                if poly.contains(&coord) {
                    return true;
                }
            }
            geojson::GeometryValue::LineString { .. } => {
                let line_string: LineString = (&geometry.value).try_into().unwrap();
                if line_string.contains(&coord) {
                    return true;
                }
            }
            _ => continue,
        }
    }
    false
}

/// Tri-state JSON field for `PATCH` bodies: absent (`None`), explicit `null`
/// (`Some(None)`) or a value (`Some(Some(_))`). A plain `Option<Option<T>>`
/// would need a `serde(deserialize_with)` helper, which `ts-rs` cannot parse;
/// implementing `Deserialize` here keeps the exported binding warning-free.
pub struct Nullable<T>(Option<Option<T>>);

impl<T> Default for Nullable<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<'de, T> Deserialize<'de> for Nullable<T>
where
    T: Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Ok(Nullable(Some(Option::<T>::deserialize(deserializer)?)))
    }
}
