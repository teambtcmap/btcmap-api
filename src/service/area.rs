use crate::db::main::element_event::schema::ElementEvent;
use crate::db::main::user::schema::User;
use crate::service;
use crate::{
    db::{
        self, main::area::schema::Area, main::element::schema::Element,
        main::element_comment::schema::ElementComment,
    },
    Result,
};
use deadpool_sqlite::Pool;
use geo::Contains;
use geo::LineString;
use geo::MultiPolygon;
use geo::Polygon;
use geojson::{Feature, FeatureCollection, GeoJson, Geometry};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use time::OffsetDateTime;

#[derive(Debug, PartialEq)]
pub struct Bbox {
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
}

// it can take a long time to find area_elements
// let's say it takes 10 minutes
// on 7th minute a new element was added by osm sync
// this new area will be mapped to that place by the sync
// so we can't assume that insert_bulk will always append to an empty dataset
// but confilct seems unlikely since the place was added after get_elements_within_geometries queried elements snapshot
// and if an element was deleted, that's not an issue since we never fully delete elements
// but wat if an element was moved? It could change its area set... TODO
pub async fn insert(tags: Map<String, Value>, pool: &Pool) -> Result<Area> {
    let area = db::main::area::queries::insert(tags, pool).await?;
    let area = sync_bbox(&area, pool).await?;
    let area_elements =
        service::area_element::get_elements_within_geometries(area.geo_json_geometries()?, pool)
            .await?;
    for element in area_elements {
        db::main::area_element::queries::insert(area.id, element.id, pool).await?;
    }
    Ok(area)
}

/// Whether an alias is already taken. Soft-deleted areas keep their alias
/// reserved, so historical links cannot silently point at a different area.
///
/// Aliases are not `UNIQUE` in the database: production already holds live and
/// soft-deleted areas that share an alias (an artifact of the RPC path, which
/// had no uniqueness check). Uniqueness is therefore enforced in application
/// code, and the check is best-effort: a concurrent create can still slip
/// through, matching the tolerant historical data.
pub async fn is_alias_taken(alias: &str, pool: &Pool) -> Result<bool> {
    match db::main::area::queries::select_by_alias(alias, pool).await {
        Ok(_) => Ok(true),
        Err(crate::Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows)) => Ok(false),
        Err(e) => Err(e),
    }
}

pub async fn patch_tags(
    area_id_or_alias: &str,
    tags: Map<String, Value>,
    pool: &Pool,
) -> Result<Area> {
    if tags.contains_key("url_alias") {
        return Err("url_alias can't be changed".into());
    }
    let area = db::main::area::queries::select_by_id_or_alias(area_id_or_alias, pool).await?;
    if tags.contains_key("geo_json") {
        serde_json::to_string(&tags["geo_json"])?
            .parse::<GeoJson>()
            .map_err(|_| "invalid geo_json")?;
        let mut affected_element_ids: HashSet<i64> = HashSet::new();
        for area_element in
            db::main::area_element::queries::select_by_area_id(area.id, true, pool).await?
        {
            let element =
                db::main::element::queries::select_by_id(area_element.element_id, pool).await?;
            affected_element_ids.insert(element.id);
        }
        let area = db::main::area::queries::patch_tags(area.id, tags, pool).await?;
        let area = sync_bbox(&area, pool).await?;
        let elements_in_new_bounds = service::area_element::get_elements_within_geometries(
            area.geo_json_geometries()?,
            pool,
        )
        .await?;
        for element in elements_in_new_bounds {
            affected_element_ids.insert(element.id);
        }
        let mut affected_elements: Vec<Element> = vec![];
        for id in affected_element_ids {
            affected_elements.push(db::main::element::queries::select_by_id(id, pool).await?);
        }
        service::area_element::generate_mapping(&affected_elements, pool).await?;
        Ok(area)
    } else {
        db::main::area::queries::patch_tags(area.id, tags, pool).await
    }
}

async fn sync_bbox(area: &Area, pool: &Pool) -> Result<Area> {
    let bbox = area.geo_json()?.bbox().unwrap_or(Bbox {
        west: -180.0,
        south: -90.0,
        east: 180.0,
        north: 90.0,
    });
    db::main::area::queries::set_bbox(area.id, bbox.west, bbox.south, bbox.east, bbox.north, pool)
        .await
}

pub async fn remove_tag_async(
    area_id_or_alias: impl Into<String>,
    tag_name: impl Into<String>,
    pool: &Pool,
) -> Result<Area> {
    let area_id_or_alias = area_id_or_alias.into();
    let tag_name = tag_name.into();

    if tag_name == "url_alias" {
        return Err("url_alias can't be removed".into());
    }
    if tag_name == "geo_json" {
        return Err("geo_json can't be removed".into());
    }
    let area = db::main::area::queries::select_by_id_or_alias(area_id_or_alias, pool).await?;
    db::main::area::queries::remove_tag(area.id, tag_name, pool).await
}

pub async fn soft_delete_async(area_id_or_alias: impl Into<String>, pool: &Pool) -> Result<Area> {
    let area_id_or_alias = area_id_or_alias.into();
    let area = db::main::area::queries::select_by_id_or_alias(area_id_or_alias, pool).await?;
    db::main::area::queries::set_deleted_at(area.id, Some(OffsetDateTime::now_utc()), pool).await
}

pub(crate) async fn check_geofence(user: &User, area_id_or_alias: &str, pool: &Pool) -> Result<()> {
    if user.geofence.is_empty() {
        return Ok(());
    }
    let area = db::main::area::queries::select_by_id_or_alias(area_id_or_alias, pool).await?;
    if user.geofence.contains(&area.id) {
        Ok(())
    } else {
        Err(format!(
            "Area {} is outside your geofence (allowed areas: {:?})",
            area.id, user.geofence
        )
        .into())
    }
}

pub async fn find_areas_by_lat_lon(lat: f64, lon: f64, pool: &Pool) -> Result<Vec<Area>> {
    let bbox_expansion = 0.1;
    let rough_matches = db::main::area::queries::select_by_bbox(
        lon - bbox_expansion,
        lat - bbox_expansion,
        lon + bbox_expansion,
        lat + bbox_expansion,
        pool,
    )
    .await?;

    let coord = geo::coord!(x: lon, y: lat);

    let mut result = Vec::new();
    let mut seen_ids: HashSet<i64> = HashSet::new();

    for area in rough_matches {
        if area.tags.get("url_alias") == Some(&Value::String("earth".into())) {
            continue;
        }

        if seen_ids.contains(&area.id) {
            continue;
        }

        let geometries = area.geo_json_geometries()?;

        for geometry in &geometries {
            match &geometry.value {
                geojson::GeometryValue::MultiPolygon { coordinates: _ } => {
                    let multi_poly: MultiPolygon = (&geometry.value).try_into().unwrap();

                    if multi_poly.contains(&coord) {
                        seen_ids.insert(area.id);
                        result.push(area);
                        break;
                    }
                }
                geojson::GeometryValue::Polygon { coordinates: _ } => {
                    let poly: Polygon = (&geometry.value).try_into().unwrap();

                    if poly.contains(&coord) {
                        seen_ids.insert(area.id);
                        result.push(area);
                        break;
                    }
                }
                geojson::GeometryValue::LineString { coordinates: _ } => {
                    let line_string: LineString = (&geometry.value).try_into().unwrap();

                    if line_string.contains(&coord) {
                        seen_ids.insert(area.id);
                        result.push(area);
                        break;
                    }
                }
                _ => continue,
            }
        }
    }

    Ok(result)
}

#[derive(Serialize)]
pub struct TrendingArea {
    pub id: i64,
    pub name: String,
    pub url: String,
    pub events: i64,
    pub created: i64,
    pub updated: i64,
    pub deleted: i64,
    pub comments: i64,
}

pub async fn get_trending_areas_async(
    r#type: impl Into<String>,
    period_start: &OffsetDateTime,
    period_end: &OffsetDateTime,
    pool: &Pool,
) -> Result<Vec<TrendingArea>> {
    let r#type = r#type.into();
    let period_start = *period_start;
    let period_end = *period_end;
    get_trending_areas(&r#type, period_start, period_end, pool).await
}

pub async fn get_trending_areas(
    r#type: &str,
    period_start: OffsetDateTime,
    period_end: OffsetDateTime,
    pool: &Pool,
) -> Result<Vec<TrendingArea>> {
    let events =
        db::main::element_event::queries::select_created_between(period_start, period_end, pool)
            .await?;
    let mut areas_to_events: HashMap<i64, Vec<&ElementEvent>> = HashMap::new();
    for event in &events {
        let element = db::main::element::queries::select_by_id(event.element_id, pool).await?;
        let element_area_ids: Vec<i64> =
            db::main::area_element::queries::select_by_element_id(element.id, false, pool)
                .await?
                .into_iter()
                .map(|it| it.area_id)
                .collect();
        for element_area_id in element_area_ids {
            areas_to_events.entry(element_area_id).or_default();
            let area_events = areas_to_events.get_mut(&element_area_id).unwrap();
            area_events.push(event);
        }
    }
    let comments =
        db::main::element_comment::queries::select_created_between(period_start, period_end, pool)
            .await?;
    let comments: Vec<ElementComment> = comments
        .into_iter()
        .filter(|it| it.deleted_at.is_none())
        .collect();
    let mut areas_to_comments: HashMap<i64, Vec<&ElementComment>> = HashMap::new();
    for comment in &comments {
        let element = db::main::element::queries::select_by_id(comment.element_id, pool).await?;
        let element_area_ids: Vec<i64> =
            db::main::area_element::queries::select_by_element_id(element.id, false, pool)
                .await?
                .into_iter()
                .map(|it| it.area_id)
                .collect();
        for element_area_id in element_area_ids {
            areas_to_comments.entry(element_area_id).or_default();
            let area_comments = areas_to_comments.get_mut(&element_area_id).unwrap();
            area_comments.push(comment);
        }
    }
    let mut area_ids: HashSet<i64> = HashSet::new();
    for area_id in areas_to_events.keys() {
        area_ids.insert(*area_id);
    }
    for area_id in areas_to_comments.keys() {
        area_ids.insert(*area_id);
    }
    let mut areas: Vec<Area> = vec![];
    for id in area_ids {
        areas.push(db::main::area::queries::select_by_id(id, pool).await?);
    }
    let mut res: Vec<TrendingArea> = areas
        .into_iter()
        .filter(|it| {
            it.deleted_at.is_none()
                && it.tags.contains_key("type")
                && it.tags["type"].as_str() == Some(r#type)
        })
        .map(|it| {
            areas_to_events.entry(it.id).or_default();
            let events = areas_to_events.get(&it.id).unwrap();
            let mut created: Vec<&ElementEvent> = vec![];
            let mut updated: Vec<&ElementEvent> = vec![];
            let mut deleted: Vec<&ElementEvent> = vec![];
            for event in events {
                match event.r#type.as_str() {
                    "create" => created.push(event),
                    "update" => updated.push(event),
                    "delete" => deleted.push(event),
                    _ => {}
                }
            }
            areas_to_comments.entry(it.id).or_default();
            let comments = areas_to_comments.get(&it.id).unwrap();
            TrendingArea {
                id: it.id,
                name: it.name(),
                url: format!("https://btcmap.org/{}/{}", r#type, it.alias()),
                events: events.len() as i64,
                created: created.len() as i64,
                updated: updated.len() as i64,
                deleted: deleted.len() as i64,
                comments: comments.len() as i64,
            }
        })
        .filter(|it| it.events + it.comments != 0)
        .collect();
    res.sort_by(|a, b| {
        (b.created + b.updated + b.deleted + b.comments)
            .cmp(&(a.created + a.updated + a.deleted + a.comments))
    });
    Ok(res.into_iter().take(10).collect())
}

pub async fn get_comments(
    area: &Area,
    include_deleted: bool,
    pool: &Pool,
) -> Result<Vec<ElementComment>> {
    let area_elements =
        db::main::area_element::queries::select_by_area_id(area.id, false, pool).await?;
    let mut comments: Vec<ElementComment> = vec![];
    for area_element in area_elements {
        for comment in db::main::element_comment::queries::select_by_element_id(
            area_element.element_id,
            include_deleted,
            i64::MAX,
            pool,
        )
        .await?
        {
            comments.push(comment);
        }
    }
    Ok(comments)
}

pub trait BboxGenerator {
    fn bbox(&self) -> Option<Bbox>;
}

impl BboxGenerator for GeoJson {
    fn bbox(&self) -> Option<Bbox> {
        match self {
            GeoJson::Feature(feature) => feature.bbox(),
            GeoJson::FeatureCollection(collection) => collection.bbox(),
            GeoJson::Geometry(geometry) => geometry.bbox(),
        }
    }
}

impl BboxGenerator for Feature {
    fn bbox(&self) -> Option<Bbox> {
        self.geometry.as_ref().and_then(|geom| geom.bbox())
    }
}

impl BboxGenerator for FeatureCollection {
    fn bbox(&self) -> Option<Bbox> {
        self.features
            .iter()
            .filter_map(|feature| feature.bbox())
            .reduce(|acc, bbox| Bbox {
                west: acc.west.min(bbox.west),
                south: acc.south.min(bbox.south),
                east: acc.east.max(bbox.east),
                north: acc.north.max(bbox.north),
            })
    }
}

impl BboxGenerator for Geometry {
    fn bbox(&self) -> Option<Bbox> {
        match &self.value {
            geojson::GeometryValue::Point { coordinates } => Some(Bbox {
                west: coordinates[0],
                south: coordinates[1],
                east: coordinates[0],
                north: coordinates[1],
            }),
            geojson::GeometryValue::MultiPoint { coordinates } => {
                coordinates_bbox(coordinates.iter().flat_map(|p| p.as_slice()).copied())
            }
            geojson::GeometryValue::LineString { coordinates } => {
                coordinates_bbox(coordinates.iter().flat_map(|p| p.as_slice()).copied())
            }
            geojson::GeometryValue::MultiLineString { coordinates } => coordinates_bbox(
                coordinates
                    .iter()
                    .flat_map(|line| line.iter())
                    .flat_map(|p| p.as_slice())
                    .copied(),
            ),
            geojson::GeometryValue::Polygon { coordinates } => coordinates_bbox(
                coordinates
                    .iter()
                    .flat_map(|ring| ring.iter())
                    .flat_map(|p| p.as_slice())
                    .copied(),
            ),
            geojson::GeometryValue::MultiPolygon { coordinates } => coordinates_bbox(
                coordinates
                    .iter()
                    .flat_map(|poly| poly.iter())
                    .flat_map(|ring| ring.iter())
                    .flat_map(|p| p.as_slice())
                    .copied(),
            ),
            geojson::GeometryValue::GeometryCollection { geometries } => geometries
                .iter()
                .filter_map(|geom| geom.bbox())
                .reduce(|acc, bbox| Bbox {
                    west: acc.west.min(bbox.west),
                    south: acc.south.min(bbox.south),
                    east: acc.east.max(bbox.east),
                    north: acc.north.max(bbox.north),
                }),
        }
    }
}

fn coordinates_bbox<I>(coords: I) -> Option<Bbox>
where
    I: Iterator<Item = f64>,
{
    let (min_x, min_y, max_x, max_y) = coords
        .collect::<Vec<f64>>()
        .chunks(2)
        .filter(|chunk| chunk.len() == 2)
        .fold(
            (
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ),
            |(min_x, min_y, max_x, max_y), chunk| {
                let x = chunk[0];
                let y = chunk[1];
                (min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y))
            },
        );

    if min_x.is_finite() {
        Some(Bbox {
            west: min_x,
            south: min_y,
            east: max_x,
            north: max_y,
        })
    } else {
        None
    }
}

#[cfg(test)]
mod test {
    use crate::db::main::area::schema::Area;
    use crate::db::main::test::pool;
    use crate::db::main::user::schema::{Role, User};
    use crate::service::overpass::OverpassElement;
    use crate::{db, Result};
    use actix_web::test;
    use serde_json::{json, Map};
    use time::OffsetDateTime;

    #[test]
    async fn insert() -> Result<()> {
        let pool = pool();
        let area = super::insert(Area::mock_tags(), &pool).await?;
        assert_eq!(
            area.id,
            db::main::area::queries::select_by_id(1, &pool).await?.id
        );
        Ok(())
    }

    #[test]
    async fn insert_should_create_area_mappings() -> Result<()> {
        let pool = pool();
        let element_1 = OverpassElement {
            lat: Some(7.979623499157051),
            lon: Some(98.33448362485439),
            ..OverpassElement::mock(1)
        };
        db::main::element::queries::insert(element_1, &pool).await?;
        let element_2 = OverpassElement {
            lat: Some(50.0),
            lon: Some(1.0),
            ..OverpassElement::mock(2)
        };
        db::main::element::queries::insert(element_2, &pool).await?;
        let mut tags = Area::mock_tags();
        // Phuket
        tags.insert(
            "geo_json".into(),
            json!(
                {
                    "type": "FeatureCollection",
                    "features": [
                      {
                        "type": "Feature",
                        "properties": {},
                        "geometry": {
                          "coordinates": [
                            [
                              [98.2181205776469, 8.20412838698085],
                              [98.2181205776469, 7.74024270965898],
                              [98.4806081271079, 7.74024270965898],
                              [98.4806081271079, 8.20412838698085],
                              [98.2181205776469, 8.20412838698085]
                            ]
                          ],
                          "type": "Polygon"
                        }
                      }
                    ]
                  }
            ),
        );
        super::insert(tags, &pool).await?;
        assert_eq!(
            1,
            db::main::area_element::queries::select_by_area_id(1, false, &pool)
                .await?
                .len()
        );
        Ok(())
    }

    #[test]
    async fn patch_tags() -> Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        let mut patch_set = Map::new();
        let new_tag_name = "foo";
        let new_tag_value = json!("bar");
        patch_set.insert(new_tag_name.into(), new_tag_value.clone());
        let area = super::patch_tags(&area.id.to_string(), patch_set, &pool).await?;
        let db_area = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert_eq!(area.id, db_area.id);
        assert_eq!(new_tag_value, db_area.tags[new_tag_name]);
        Ok(())
    }

    #[test]
    async fn patch_tags_should_update_area_mappings() -> Result<()> {
        let pool = pool();
        let element_in_phuket = OverpassElement {
            lat: Some(7.979623499157051),
            lon: Some(98.33448362485439),
            ..OverpassElement::mock(1)
        };
        db::main::element::queries::insert(element_in_phuket.clone(), &pool).await?;
        let element_in_london = OverpassElement {
            lat: Some(50.0),
            lon: Some(1.0),
            ..OverpassElement::mock(2)
        };
        db::main::element::queries::insert(element_in_london.clone(), &pool).await?;
        let mut tags = Area::mock_tags();
        // Earth
        tags.insert(
            "geo_json".into(),
            json!(
                {
                    "type": "FeatureCollection",
                    "features": [
                      {
                        "type": "Feature",
                        "properties": {},
                        "geometry": {
                          "coordinates": [
                            [
                              [-180,-90],
                              [-180,90],
                              [180,90],
                              [180,-90],
                              [-180,-90]
                            ]
                          ],
                          "type": "Polygon"
                        }
                      }
                    ]
                  }
            ),
        );
        let area = db::main::area::queries::insert(tags.clone(), &pool).await?;
        let area_element_phuket =
            db::main::area_element::queries::insert(area.id, element_in_phuket.id, &pool).await?;
        let area_element_london =
            db::main::area_element::queries::insert(area.id, element_in_london.id, &pool).await?;
        // Phuket
        tags.insert(
            "geo_json".into(),
            json!(
                {
                    "type": "FeatureCollection",
                    "features": [
                      {
                        "type": "Feature",
                        "properties": {},
                        "geometry": {
                          "coordinates": [
                            [
                              [98.2181205776469, 8.20412838698085],
                              [98.2181205776469, 7.74024270965898],
                              [98.4806081271079, 7.74024270965898],
                              [98.4806081271079, 8.20412838698085],
                              [98.2181205776469, 8.20412838698085]
                            ]
                          ],
                          "type": "Polygon"
                        }
                      }
                    ]
                  }
            ),
        );
        tags.remove("url_alias");
        let area = super::patch_tags(&area.id.to_string(), tags.clone(), &pool).await?;
        let db_area = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert_eq!(area.id, db_area.id);
        assert!(
            db::main::area_element::queries::select_by_id(area_element_phuket.id, &pool)
                .await?
                .deleted_at
                .is_none()
        );
        assert!(
            db::main::area_element::queries::select_by_id(area_element_london.id, &pool)
                .await?
                .deleted_at
                .is_some()
        );
        assert_eq!(
            2,
            db::main::area_element::queries::select_by_area_id(area.id, true, &pool)
                .await?
                .len()
        );
        // Earth
        tags.insert(
            "geo_json".into(),
            json!(
                {
                    "type": "FeatureCollection",
                    "features": [
                      {
                        "type": "Feature",
                        "properties": {},
                        "geometry": {
                          "coordinates": [
                            [
                              [-180,-90],
                              [-180,90],
                              [180,90],
                              [180,-90],
                              [-180,-90]
                            ]
                          ],
                          "type": "Polygon"
                        }
                      }
                    ]
                  }
            ),
        );
        let area = super::patch_tags(&area.id.to_string(), tags, &pool).await?;
        assert_eq!(
            2,
            db::main::area_element::queries::select_by_area_id(area.id, false, &pool)
                .await?
                .len()
        );
        assert!(
            db::main::area_element::queries::select_by_id(area_element_phuket.id, &pool)
                .await?
                .deleted_at
                .is_none()
        );
        assert!(
            db::main::area_element::queries::select_by_id(area_element_london.id, &pool)
                .await?
                .deleted_at
                .is_none()
        );
        Ok(())
    }

    #[test]
    async fn insert_should_set_bbox_from_geojson() -> Result<()> {
        let pool = pool();
        let mut tags = Area::mock_tags();
        tags.insert(
            "geo_json".into(),
            json!({
                "type": "Feature",
                "properties": {},
                "geometry": {
                    "type": "Polygon",
                    "coordinates": [[
                        [98.2181205776469, 8.20412838698085],
                        [98.2181205776469, 7.74024270965898],
                        [98.4806081271079, 7.74024270965898],
                        [98.4806081271079, 8.20412838698085],
                        [98.2181205776469, 8.20412838698085]
                    ]]
                }
            }),
        );
        let area = super::insert(tags, &pool).await?;
        let db_area = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert_eq!(db_area.bbox_west, 98.2181205776469);
        assert_eq!(db_area.bbox_south, 7.74024270965898);
        assert_eq!(db_area.bbox_east, 98.4806081271079);
        assert_eq!(db_area.bbox_north, 8.20412838698085);
        Ok(())
    }

    #[test]
    async fn insert_should_fall_back_to_world_bbox_when_geojson_has_no_geometry() -> Result<()> {
        let pool = pool();
        let area = super::insert(Area::mock_tags(), &pool).await?;
        let db_area = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert_eq!(db_area.bbox_west, -180.0);
        assert_eq!(db_area.bbox_south, -90.0);
        assert_eq!(db_area.bbox_east, 180.0);
        assert_eq!(db_area.bbox_north, 90.0);
        Ok(())
    }

    #[test]
    async fn patch_tags_should_update_bbox_for_new_geojson() -> Result<()> {
        let pool = pool();
        let mut tags = Area::mock_tags();
        tags.insert(
            "geo_json".into(),
            json!({
                "type": "Feature",
                "properties": {},
                "geometry": {
                    "type": "Polygon",
                    "coordinates": [[
                        [0.0, 0.0],
                        [0.0, 1.0],
                        [1.0, 1.0],
                        [1.0, 0.0],
                        [0.0, 0.0]
                    ]]
                }
            }),
        );
        let area = super::insert(tags, &pool).await?;
        let db_area = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert_eq!(db_area.bbox_west, 0.0);
        assert_eq!(db_area.bbox_south, 0.0);
        assert_eq!(db_area.bbox_east, 1.0);
        assert_eq!(db_area.bbox_north, 1.0);
        let mut patch_set = Map::new();
        patch_set.insert(
            "geo_json".into(),
            json!({
                "type": "Feature",
                "properties": {},
                "geometry": {
                    "type": "Polygon",
                    "coordinates": [[
                        [98.2181205776469, 8.20412838698085],
                        [98.2181205776469, 7.74024270965898],
                        [98.4806081271079, 7.74024270965898],
                        [98.4806081271079, 8.20412838698085],
                        [98.2181205776469, 8.20412838698085]
                    ]]
                }
            }),
        );
        super::patch_tags(&area.id.to_string(), patch_set, &pool).await?;
        let db_area = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert_eq!(db_area.bbox_west, 98.2181205776469);
        assert_eq!(db_area.bbox_south, 7.74024270965898);
        assert_eq!(db_area.bbox_east, 98.4806081271079);
        assert_eq!(db_area.bbox_north, 8.20412838698085);
        Ok(())
    }

    #[test]
    async fn patch_tags_should_reject_invalid_geojson_before_writing() -> Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        let original_geo_json = area.tags.get("geo_json").cloned();
        let mut patch_set = Map::new();
        patch_set.insert(
            "geo_json".into(),
            json!({
                "type": "Polygon",
                "coordinates": [[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 0.0]]],
                "geometries": [{
                    "type": "MultiPolygon",
                    "coordinates": [[[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 0.0]]]]
                }]
            }),
        );
        let res = super::patch_tags(&area.id.to_string(), patch_set, &pool).await;
        assert!(
            res.is_err(),
            "expected patch_tags to reject malformed geo_json"
        );
        let db_area = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert_eq!(
            db_area.tags.get("geo_json"),
            original_geo_json.as_ref(),
            "malformed geo_json must not have been written to the database",
        );
        Ok(())
    }

    #[test]
    async fn soft_delete() -> Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        super::soft_delete_async(&area.id.to_string(), &pool).await?;
        let db_area = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert!(db_area.deleted_at.is_some());
        Ok(())
    }

    #[test]
    async fn soft_delete_should_update_areas_tags() -> Result<()> {
        let pool = pool();
        let area_element = OverpassElement {
            lat: Some(7.979623499157051),
            lon: Some(98.33448362485439),
            ..OverpassElement::mock(1)
        };
        let area_element = db::main::element::queries::insert(area_element, &pool).await?;
        db::main::element::queries::set_tag(
            area_element.id,
            "areas",
            &json!("[{id:1},{id:2}]"),
            &pool,
        )
        .await?;
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        super::soft_delete_async(&area.id.to_string(), &pool).await?;
        let db_area = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert!(db_area.deleted_at.is_some());
        assert!(db_area.tags.get("areas").is_none());
        Ok(())
    }

    #[test]
    async fn get_comments() -> Result<()> {
        let pool = pool();
        let element = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let comment =
            db::main::element_comment::queries::insert(element.id, "test", None, true, &pool)
                .await?;
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        let _area_element =
            db::main::area_element::queries::insert(area.id, element.id, &pool).await?;
        assert_eq!(
            Some(&comment),
            super::get_comments(&area, false, &pool).await?.first()
        );
        Ok(())
    }

    #[test]
    async fn get_comments_skips_soft_deleted_area_elements() -> Result<()> {
        let pool = pool();
        let linked = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let unlinked = db::main::element::queries::insert(OverpassElement::mock(2), &pool).await?;
        let linked_comment =
            db::main::element_comment::queries::insert(linked.id, "kept", None, true, &pool)
                .await?;
        let _unlinked_comment =
            db::main::element_comment::queries::insert(unlinked.id, "hidden", None, true, &pool)
                .await?;
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        let linked_ae = db::main::area_element::queries::insert(area.id, linked.id, &pool).await?;
        let _unlinked_ae =
            db::main::area_element::queries::insert(area.id, unlinked.id, &pool).await?;
        db::main::area_element::queries::set_deleted_at(
            _unlinked_ae.id,
            Some(OffsetDateTime::now_utc()),
            &pool,
        )
        .await?;
        // Silence the unused-variable warning while keeping the binding that
        // documents intent.
        let _ = linked_ae;

        let comments = super::get_comments(&area, false, &pool).await?;
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].id, linked_comment.id);
        Ok(())
    }

    async fn area_with_geometry(
        pool: &deadpool_sqlite::Pool,
        alias: &str,
        geo_json: serde_json::Value,
    ) -> Result<Area> {
        let mut tags = Area::mock_tags();
        tags.insert("geo_json".into(), geo_json);
        tags.insert("url_alias".into(), json!(alias));
        db::main::area::queries::insert(tags, pool).await
    }

    #[test]
    async fn find_areas_by_lat_lon_matches_polygon() -> Result<()> {
        let pool = pool();
        area_with_geometry(
            &pool,
            "phuket",
            json!({
                "type":"Feature",
                "properties":{},
                "geometry":{
                    "type":"Polygon",
                    "coordinates":[[
                        [98.2181205776469, 8.20412838698085],
                        [98.2181205776469, 7.74024270965898],
                        [98.4806081271079, 7.74024270965898],
                        [98.4806081271079, 8.20412838698085],
                        [98.2181205776469, 8.20412838698085]
                    ]]
                }
            }),
        )
        .await?;
        let hits = super::find_areas_by_lat_lon(7.979, 98.334, &pool).await?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].alias, "phuket");
        Ok(())
    }

    #[test]
    async fn find_areas_by_lat_lon_excludes_points_outside_polygon() -> Result<()> {
        let pool = pool();
        area_with_geometry(
            &pool,
            "phuket",
            json!({
                "type":"Feature",
                "properties":{},
                "geometry":{
                    "type":"Polygon",
                    "coordinates":[[
                        [98.2181205776469, 8.20412838698085],
                        [98.2181205776469, 7.74024270965898],
                        [98.4806081271079, 7.74024270965898],
                        [98.4806081271079, 8.20412838698085],
                        [98.2181205776469, 8.20412838698085]
                    ]]
                }
            }),
        )
        .await?;
        let hits = super::find_areas_by_lat_lon(50.0, 1.0, &pool).await?;
        assert!(hits.is_empty());
        Ok(())
    }

    #[test]
    async fn find_areas_by_lat_lon_matches_multi_polygon() -> Result<()> {
        let pool = pool();
        area_with_geometry(
            &pool,
            "two_polys",
            json!({
                "type":"Feature",
                "properties":{},
                "geometry":{
                    "type":"MultiPolygon",
                    "coordinates":[
                        [[[-1.0,-1.0],[-1.0,1.0],[1.0,1.0],[1.0,-1.0],[-1.0,-1.0]]],
                        [[[9.0,9.0],[9.0,11.0],[11.0,11.0],[11.0,9.0],[9.0,9.0]]]
                    ]
                }
            }),
        )
        .await?;
        let hits = super::find_areas_by_lat_lon(10.0, 10.0, &pool).await?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].alias, "two_polys");
        Ok(())
    }

    #[test]
    async fn find_areas_by_lat_lon_matches_line_string() -> Result<()> {
        let pool = pool();
        area_with_geometry(
            &pool,
            "diag",
            json!({
                "type":"Feature",
                "properties":{},
                "geometry":{
                    "type":"LineString",
                    "coordinates":[[0.0,0.0],[5.0,5.0]]
                }
            }),
        )
        .await?;
        let hits = super::find_areas_by_lat_lon(2.5, 2.5, &pool).await?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].alias, "diag");
        Ok(())
    }

    #[test]
    async fn find_areas_by_lat_lon_skips_earth() -> Result<()> {
        let pool = pool();
        area_with_geometry(
            &pool,
            "earth",
            json!({
                "type":"Feature",
                "properties":{},
                "geometry":{
                    "type":"Polygon",
                    "coordinates":[[
                        [-180.0,-90.0],[-180.0,90.0],[180.0,90.0],
                        [180.0,-90.0],[-180.0,-90.0]
                    ]]
                }
            }),
        )
        .await?;
        let hits = super::find_areas_by_lat_lon(0.0, 0.0, &pool).await?;
        assert!(hits.is_empty());
        Ok(())
    }

    const PHUKET: &str = r#"{
        "type":"Feature",
        "properties":{},
        "geometry":{
            "type":"Polygon",
            "coordinates":[[
                [98.2181205776469, 8.20412838698085],
                [98.2181205776469, 7.74024270965898],
                [98.4806081271079, 7.74024270965898],
                [98.4806081271079, 8.20412838698085],
                [98.2181205776469, 8.20412838698085]
            ]]
        }
    }"#;

    const LONDON: &str = r#"{
        "type":"Feature",
        "properties":{},
        "geometry":{
            "type":"Polygon",
            "coordinates":[[
                [-0.2, 51.45],
                [-0.2, 51.55],
                [ 0.0, 51.55],
                [ 0.0, 51.45],
                [-0.2, 51.45]
            ]]
        }
    }"#;

    async fn insert_area(
        name: &str,
        geo_json: serde_json::Value,
        pool: &deadpool_sqlite::Pool,
    ) -> Result<Area> {
        let mut tags = Map::new();
        tags.insert("name".into(), json!(name));
        tags.insert("geo_json".into(), geo_json);
        tags.insert("url_alias".into(), json!(name));
        db::main::area::queries::insert(tags, pool).await
    }

    fn area_manager(geofence: Vec<i64>) -> User {
        User {
            id: 1,
            name: "am".into(),
            display_name: None,
            password: String::new(),
            roles: vec![Role::AreaManager],
            saved_places: vec![],
            saved_areas: vec![],
            npub: None,
            osm_id: None,
            osm_username: None,
            geofence,
            created_at: String::new(),
            updated_at: String::new(),
            deleted_at: None,
        }
    }

    #[test]
    async fn check_geofence_with_empty_geofence_allows_any_area() -> Result<()> {
        let pool = pool();
        let user = area_manager(vec![]);
        super::check_geofence(&user, "9999", &pool).await?;
        Ok(())
    }

    #[test]
    async fn check_geofence_with_geofence_allows_listed_area() -> Result<()> {
        let pool = pool();
        let phuket = insert_area("phuket", serde_json::from_str(PHUKET).unwrap(), &pool).await?;
        let user = area_manager(vec![phuket.id]);
        super::check_geofence(&user, "phuket", &pool).await?;
        super::check_geofence(&user, &phuket.id.to_string(), &pool).await?;
        Ok(())
    }

    #[test]
    async fn check_geofence_with_geofence_rejects_unlisted_area() -> Result<()> {
        let pool = pool();
        let phuket = insert_area("phuket", serde_json::from_str(PHUKET).unwrap(), &pool).await?;
        let london = insert_area("london", serde_json::from_str(LONDON).unwrap(), &pool).await?;
        let user = area_manager(vec![phuket.id]);
        let err = match super::check_geofence(&user, "london", &pool).await {
            Ok(_) => panic!("expected geofence violation"),
            Err(e) => e,
        };
        assert!(err.to_string().contains("outside your geofence"));
        assert!(london.id != phuket.id);
        Ok(())
    }

    #[test]
    async fn get_trending_areas_excludes_deleted_areas() -> Result<()> {
        use time::format_description::well_known::Rfc3339;

        let pool = pool();
        let user = db::main::osm_user::queries::insert(
            1,
            crate::service::osm::EditingApiUser::mock(),
            &pool,
        )
        .await?;
        let element = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let mut tags = Area::mock_tags();
        tags.insert("type".into(), json!("community"));
        let area = db::main::area::queries::insert(tags, &pool).await?;
        db::main::area_element::queries::insert(area.id, element.id, &pool).await?;
        let event =
            db::main::element_event::queries::insert(user.id, element.id, "create", &pool).await?;

        // the event has to fall inside the reporting window to be counted
        pool.get()
            .await?
            .interact(move |conn| {
                conn.execute(
                    "UPDATE element_event SET created_at = '2026-09-15T12:00:00Z' WHERE id = ?1",
                    rusqlite::params![event.id],
                )
            })
            .await??;

        let period_start =
            OffsetDateTime::parse("2026-09-01T00:00:00Z", &Rfc3339).expect("valid date");
        let period_end =
            OffsetDateTime::parse("2026-09-30T00:00:00Z", &Rfc3339).expect("valid date");

        let trending =
            super::get_trending_areas("community", period_start, period_end, &pool).await?;
        assert_eq!(1, trending.len());
        assert_eq!(area.id, trending[0].id);

        db::main::area::queries::set_deleted_at(area.id, Some(OffsetDateTime::now_utc()), &pool)
            .await?;

        let trending =
            super::get_trending_areas("community", period_start, period_end, &pool).await?;
        assert!(
            trending.is_empty(),
            "a retired area must not appear in the trending list"
        );
        Ok(())
    }
}

#[cfg(test)]
mod bbox_test {
    use super::Bbox;
    use super::BboxGenerator;
    use geojson::{Feature, FeatureCollection, GeoJson};

    fn parse(input: &str) -> GeoJson {
        input.parse().expect("test fixture must parse as GeoJSON")
    }

    #[test]
    fn point() {
        let geo: GeoJson = parse(r#"{"type":"Point","coordinates":[10.0,20.0]}"#);
        assert_eq!(
            geo.bbox(),
            Some(Bbox {
                west: 10.0,
                south: 20.0,
                east: 10.0,
                north: 20.0,
            })
        );
    }

    #[test]
    fn multi_point() {
        let geo: GeoJson =
            parse(r#"{"type":"MultiPoint","coordinates":[[1.0,2.0],[3.0,4.0],[5.0,6.0]]}"#);
        assert_eq!(
            geo.bbox(),
            Some(Bbox {
                west: 1.0,
                south: 2.0,
                east: 5.0,
                north: 6.0,
            })
        );
    }

    #[test]
    fn line_string() {
        let geo: GeoJson =
            parse(r#"{"type":"LineString","coordinates":[[1.0,2.0],[3.0,4.0],[-5.0,8.0]]}"#);
        assert_eq!(
            geo.bbox(),
            Some(Bbox {
                west: -5.0,
                south: 2.0,
                east: 3.0,
                north: 8.0,
            })
        );
    }

    #[test]
    fn multi_line_string() {
        let geo: GeoJson = parse(
            r#"{"type":"MultiLineString","coordinates":[
                [[1.0,2.0],[3.0,4.0]],
                [[-10.0,-20.0],[30.0,40.0]]
            ]}"#,
        );
        assert_eq!(
            geo.bbox(),
            Some(Bbox {
                west: -10.0,
                south: -20.0,
                east: 30.0,
                north: 40.0,
            })
        );
    }

    #[test]
    fn polygon() {
        let geo: GeoJson = parse(
            r#"{"type":"Polygon","coordinates":[[
                [1.0,2.0],[1.0,10.0],[5.0,10.0],[5.0,2.0],[1.0,2.0]
            ]]}"#,
        );
        assert_eq!(
            geo.bbox(),
            Some(Bbox {
                west: 1.0,
                south: 2.0,
                east: 5.0,
                north: 10.0,
            })
        );
    }

    #[test]
    fn multi_polygon() {
        let geo: GeoJson = parse(
            r#"{"type":"MultiPolygon","coordinates":[
                [[[1.0,2.0],[1.0,3.0],[4.0,3.0],[4.0,2.0],[1.0,2.0]]],
                [[[10.0,20.0],[10.0,30.0],[40.0,30.0],[40.0,20.0],[10.0,20.0]]]
            ]}"#,
        );
        assert_eq!(
            geo.bbox(),
            Some(Bbox {
                west: 1.0,
                south: 2.0,
                east: 40.0,
                north: 30.0,
            })
        );
    }

    #[test]
    fn geometry_collection() {
        let geo: GeoJson = parse(
            r#"{"type":"GeometryCollection","geometries":[
                {"type":"Point","coordinates":[-3.0,-4.0]},
                {"type":"LineString","coordinates":[[1.0,2.0],[7.0,8.0]]}
            ]}"#,
        );
        assert_eq!(
            geo.bbox(),
            Some(Bbox {
                west: -3.0,
                south: -4.0,
                east: 7.0,
                north: 8.0,
            })
        );
    }

    #[test]
    fn feature_with_geometry() {
        let geo: GeoJson = parse(
            r#"{"type":"Feature","properties":{},"geometry":{
                "type":"Point","coordinates":[1.5,2.5]
            }}"#,
        );
        assert_eq!(
            geo.bbox(),
            Some(Bbox {
                west: 1.5,
                south: 2.5,
                east: 1.5,
                north: 2.5,
            })
        );
    }

    #[test]
    fn feature_without_geometry_has_no_bbox() {
        let feature: Feature =
            serde_json::from_str(r#"{"type":"Feature","properties":{},"geometry":null}"#).unwrap();
        assert_eq!(feature.bbox(), None);
    }

    #[test]
    fn feature_collection_aggregates_features() {
        let geo: GeoJson = parse(
            r#"{"type":"FeatureCollection","features":[
                {"type":"Feature","properties":{},"geometry":{"type":"Point","coordinates":[1.0,2.0]}},
                {"type":"Feature","properties":{},"geometry":{"type":"Point","coordinates":[3.0,-4.0]}}
            ]}"#,
        );
        assert_eq!(
            geo.bbox(),
            Some(Bbox {
                west: 1.0,
                south: -4.0,
                east: 3.0,
                north: 2.0,
            })
        );
    }

    #[test]
    fn feature_collection_with_no_geometries_has_no_bbox() {
        let collection: FeatureCollection = serde_json::from_str(
            r#"{"type":"FeatureCollection","features":[
                {"type":"Feature","properties":{},"geometry":null}
            ]}"#,
        )
        .unwrap();
        assert_eq!(collection.bbox(), None);
    }
}
