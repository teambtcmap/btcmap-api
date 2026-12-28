use crate::db;
use crate::db::main::place_submission::blocking_queries::{InsertArgs, UpdateArgs};
use crate::db::main::place_submission::schema::PlaceSubmission;
use crate::db::main::MainPool;
use crate::rest::auth::Auth;
use crate::rest::error::RestApiError;
use crate::rest::error::RestApiErrorCode;
use crate::rest::error::RestResult;
use crate::rest::v4::point_in_geometries;
use crate::rest::v4::Nullable;
use actix_web::get;
use actix_web::patch;
use actix_web::post;
use actix_web::web::Data;
use actix_web::web::Json;
use actix_web::web::Path;
use actix_web::web::Query;
use geojson::Geometry as GeoJsonGeometry;
use geojson::JsonObject;
use serde::Deserialize;
use serde::Serialize;
use serde_json::{Map, Value};
use time::format_description::well_known::Rfc3339;
use time::Duration;
use time::OffsetDateTime;
use uuid::Uuid;

const ORIGIN: &str = "user";
const MAX_DAYS: i64 = 3650;

#[derive(Deserialize)]
pub struct Args {
    pub source: Option<String>,
    pub days: Option<i64>,
    pub revoked: Option<bool>,
    pub area: Option<String>,
    #[serde(alias = "area_ids")]
    pub areas: Option<String>,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export, rename = "PlaceSubmission")]
pub struct Item {
    #[ts(type = "number")]
    pub id: i64,
    pub origin: String,
    pub external_id: String,
    pub lat: f64,
    pub lon: f64,
    pub category: String,
    pub name: String,
    #[ts(type = "Record<string, unknown>")]
    pub extra_fields: Map<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ticket_url: Option<String>,
    pub revoked: bool,
    pub revocation_processed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub osm_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub submitted_by: Option<i64>,
    #[serde(with = "time::serde::rfc3339")]
    #[ts(type = "string")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[ts(type = "string")]
    pub updated_at: OffsetDateTime,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(with = "time::serde::rfc3339::option")]
    #[ts(optional, type = "string")]
    pub closed_at: Option<OffsetDateTime>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(with = "time::serde::rfc3339::option")]
    #[ts(optional, type = "string")]
    pub deleted_at: Option<OffsetDateTime>,
}

impl From<PlaceSubmission> for Item {
    fn from(val: PlaceSubmission) -> Self {
        Item {
            id: val.id,
            origin: val.origin,
            external_id: val.external_id,
            lat: val.lat,
            lon: val.lon,
            category: val.category,
            name: val.name,
            extra_fields: val.extra_fields,
            ticket_url: val.ticket_url.map(humanize_ticket_url),
            revoked: val.revoked,
            revocation_processed: val.revocation_processed,
            osm_id: val.osm_id,
            submitted_by: val.submitted_by,
            created_at: val.created_at,
            updated_at: val.updated_at,
            closed_at: val.closed_at,
            deleted_at: val.deleted_at,
        }
    }
}

fn humanize_ticket_url(url: String) -> String {
    url.replacen("/api/v1/repos", "", 1)
}

impl From<PlaceSubmission> for Json<Item> {
    fn from(val: PlaceSubmission) -> Self {
        Json(val.into())
    }
}

#[get("")]
pub async fn get(args: Query<Args>, pool: Data<MainPool>) -> RestResult<Vec<Item>> {
    let created_since = match args.days {
        Some(days) => {
            if !(1..=MAX_DAYS).contains(&days) {
                return Err(RestApiError::invalid_input(format!(
                    "days must be between 1 and {MAX_DAYS}"
                )));
            }
            Some(OffsetDateTime::now_utc().saturating_sub(Duration::days(days)))
        }
        None => None,
    };

    let area_selectors: Vec<&str> = match (&args.areas, &args.area) {
        (Some(areas), _) => areas.split(',').collect(),
        (None, Some(area)) => vec![area.as_str()],
        (None, None) => vec![],
    };
    let mut area_filters: Vec<(crate::db::main::area::schema::Area, Vec<GeoJsonGeometry>)> = vec![];
    for selector in area_selectors {
        let selector = selector.trim();
        if selector.is_empty() {
            continue;
        }
        let area = db::main::area::queries::select_by_id_or_alias(selector.to_string(), &pool)
            .await
            .map_err(|e| match e {
                crate::Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => {
                    RestApiError::not_found()
                }
                _ => RestApiError::database(),
            })?;
        let geometries = area.geo_json_geometries().unwrap_or_default();
        area_filters.push((area, geometries));
    }

    let mut items = db::main::place_submission::queries::select_all(
        args.source.clone(),
        created_since,
        args.revoked,
        &pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;

    if !area_filters.is_empty() {
        items.retain(|item| {
            area_filters.iter().any(|(area, geometries)| {
                item.lat >= area.bbox_south
                    && item.lat <= area.bbox_north
                    && item.lon >= area.bbox_west
                    && item.lon <= area.bbox_east
                    && point_in_geometries(item.lon, item.lat, geometries)
            })
        });
    }

    Ok(Json(items.into_iter().map(Into::into).collect()))
}
/// `GET /v4/users/me/place-submissions`
///
/// Lists every non-deleted place submission created by the authenticated
/// user, newest first, across all review states (open, closed and revoked),
/// so they can track review status. Requires a Bearer token.
#[get("/me/place-submissions")]
pub async fn get_me(auth: Auth, pool: Data<MainPool>) -> RestResult<Vec<Item>> {
    let user = auth.user.ok_or_else(RestApiError::unauthorized)?;
    let items = db::main::place_submission::queries::select_by_submitted_by(user.id, &pool)
        .await
        .map_err(|_| RestApiError::database())?;
    Ok(Json(items.into_iter().map(Into::into).collect()))
}

#[derive(Deserialize, ts_rs::TS)]
#[ts(export, rename = "PostPlaceSubmissionArgs")]
pub struct PostArgs {
    pub lat: f64,
    pub lon: f64,
    pub category: String,
    pub name: String,
    #[ts(type = "Record<string, unknown>")]
    pub extra_fields: Option<JsonObject>,
}

#[derive(Deserialize, ts_rs::TS)]
#[ts(export, rename = "PatchPlaceSubmissionArgs")]
pub struct PatchArgs {
    #[serde(default)]
    #[ts(optional, type = "number")]
    pub lat: Option<f64>,
    #[serde(default)]
    #[ts(optional, type = "number")]
    pub lon: Option<f64>,
    #[serde(default)]
    #[ts(optional)]
    pub category: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub name: Option<String>,
    #[serde(default)]
    #[ts(optional, type = "Record<string, unknown>")]
    pub extra_fields: Option<Map<String, Value>>,
    #[serde(default)]
    #[ts(optional, type = "string | null")]
    pub ticket_url: Nullable<String>,
    #[serde(default)]
    #[ts(optional)]
    pub revoked: Option<bool>,
    #[serde(default)]
    #[ts(optional)]
    pub revocation_processed: Option<bool>,
    #[serde(default)]
    #[ts(optional, type = "string | null")]
    pub osm_id: Nullable<String>,
    #[serde(default)]
    #[ts(optional, type = "string | null")]
    pub closed_at: Nullable<String>,
    #[serde(default)]
    #[ts(optional, type = "string | null")]
    pub deleted_at: Nullable<String>,
}

impl PatchArgs {
    fn is_empty(&self) -> bool {
        self.lat.is_none()
            && self.lon.is_none()
            && self.category.is_none()
            && self.name.is_none()
            && self.extra_fields.is_none()
            && self.ticket_url.0.is_none()
            && self.revoked.is_none()
            && self.revocation_processed.is_none()
            && self.osm_id.0.is_none()
            && self.closed_at.0.is_none()
            && self.deleted_at.0.is_none()
    }
}

fn validate_osm_id(value: &str) -> Result<(), RestApiError> {
    let Some((osm_type, id)) = value.split_once(':') else {
        return Err(RestApiError::invalid_input(
            "osm_id must use the <type>:<id> format, e.g. node:333",
        ));
    };
    if !matches!(osm_type, "node" | "way" | "relation") {
        return Err(RestApiError::invalid_input(
            "osm_id type must be node, way or relation",
        ));
    }
    if id.is_empty()
        || !id.bytes().all(|b| b.is_ascii_digit())
        || id.parse::<u64>().ok().filter(|id| *id > 0).is_none()
    {
        return Err(RestApiError::invalid_input(
            "osm_id must use the <type>:<id> format, e.g. node:333",
        ));
    }
    Ok(())
}

fn parse_nullable_datetime(
    value: &Nullable<String>,
    field: &str,
) -> Result<Option<Option<OffsetDateTime>>, RestApiError> {
    match &value.0 {
        None => Ok(None),
        Some(None) => Ok(Some(None)),
        Some(Some(raw)) => OffsetDateTime::parse(raw.trim(), &Rfc3339)
            .map(|it| Some(Some(it)))
            .map_err(|_| {
                RestApiError::invalid_input(format!("{field} must be an RFC 3339 datetime"))
            }),
    }
}

/// `PATCH /v4/place-submissions/{id}`
///
/// Partially updates a place submission. Restricted to admins and roots.
#[patch("{id}")]
pub async fn patch(
    auth: Auth,
    id: Path<i64>,
    args: Json<PatchArgs>,
    pool: Data<MainPool>,
) -> RestResult<Item> {
    if auth.user.is_none() {
        return Err(RestApiError::unauthorized());
    }
    if !auth.is_admin() {
        return Err(RestApiError::forbidden());
    }
    let args = args.into_inner();
    if args.is_empty() {
        return Err(RestApiError::invalid_input(
            "Provide at least one field to update",
        ));
    }

    let id = id.into_inner();
    let existing = db::main::place_submission::queries::select_by_id(id, &pool)
        .await
        .map_err(|e| match e {
            crate::Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => {
                RestApiError::not_found()
            }
            _ => RestApiError::database(),
        })?;

    let lat = args.lat.unwrap_or(existing.lat);
    let lon = args.lon.unwrap_or(existing.lon);
    if !lat.is_finite() || !(-90.0..=90.0).contains(&lat) {
        return Err(RestApiError::invalid_input(
            "Latitude must be between -90 and 90",
        ));
    }
    if !lon.is_finite() || !(-180.0..=180.0).contains(&lon) {
        return Err(RestApiError::invalid_input(
            "Longitude must be between -180 and 180",
        ));
    }

    let category = match args.category {
        Some(category) => {
            let category = category.trim();
            if category.is_empty() {
                return Err(RestApiError::invalid_input("category cannot be empty"));
            }
            category.to_string()
        }
        None => existing.category.clone(),
    };
    let name = match args.name {
        Some(name) => {
            let name = name.trim();
            if name.is_empty() {
                return Err(RestApiError::invalid_input("name cannot be empty"));
            }
            name.to_string()
        }
        None => existing.name.clone(),
    };
    let ticket_url = match &args.ticket_url.0 {
        None => existing.ticket_url.clone(),
        Some(None) => None,
        Some(Some(url)) => {
            let url = url.trim();
            if url.is_empty() {
                return Err(RestApiError::invalid_input(
                    "ticket_url cannot be empty; use null to clear it",
                ));
            }
            Some(url.to_string())
        }
    };
    let osm_id = match &args.osm_id.0 {
        None => existing.osm_id.clone(),
        Some(None) => None,
        Some(Some(value)) => {
            let value = value.trim();
            validate_osm_id(value)?;
            Some(value.to_string())
        }
    };
    let closed_at = match parse_nullable_datetime(&args.closed_at, "closed_at")? {
        Some(value) => value,
        None => existing.closed_at,
    };
    let deleted_at = match parse_nullable_datetime(&args.deleted_at, "deleted_at")? {
        Some(value) => value,
        None => existing.deleted_at,
    };

    let submission = db::main::place_submission::queries::update(
        id,
        UpdateArgs {
            lat,
            lon,
            category,
            name,
            extra_fields: args.extra_fields.unwrap_or(existing.extra_fields),
            ticket_url,
            revoked: args.revoked.unwrap_or(existing.revoked),
            revocation_processed: args
                .revocation_processed
                .unwrap_or(existing.revocation_processed),
            osm_id,
            closed_at,
            deleted_at,
        },
        &pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;

    Ok(Json(submission.into()))
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export, rename = "PostPlaceSubmissionResponse")]
pub struct PostResponse {
    #[ts(type = "number")]
    pub id: i64,
    pub origin: String,
}

#[post("")]
pub async fn post(
    auth: Auth,
    args: Json<PostArgs>,
    pool: Data<MainPool>,
) -> RestResult<PostResponse> {
    let user = auth.user.ok_or(RestApiError::unauthorized())?;

    if !(-90.0..=90.0).contains(&args.lat) {
        return Err(RestApiError::new(
            RestApiErrorCode::InvalidInput,
            "Latitude must be between -90 and 90",
        ));
    }

    if !(-180.0..=180.0).contains(&args.lon) {
        return Err(RestApiError::new(
            RestApiErrorCode::InvalidInput,
            "Longitude must be between -180 and 180",
        ));
    }

    if args.category.trim().is_empty() {
        return Err(RestApiError::invalid_input("category cannot be empty"));
    }

    if args.name.trim().is_empty() {
        return Err(RestApiError::invalid_input("name cannot be empty"));
    }

    let extra_fields = args.extra_fields.clone().unwrap_or_default();

    let insert_args = InsertArgs {
        origin: ORIGIN.to_string(),
        external_id: Uuid::new_v4().to_string(),
        lat: args.lat,
        lon: args.lon,
        category: args.category.clone(),
        name: args.name.clone(),
        extra_fields,
        submitted_by: Some(user.id),
    };
    let submission = db::main::place_submission::queries::insert(insert_args, &pool)
        .await
        .map_err(|_| RestApiError::database())?;

    Ok(Json(PostResponse {
        id: submission.id,
        origin: submission.origin,
    }))
}

#[cfg(test)]
mod test {
    use crate::db::main::place_submission::blocking_queries::InsertArgs;
    use crate::db::main::test::pool;
    use crate::db::main::user::schema::Role;
    use crate::{db, Result};
    use actix_web::http::header;
    use actix_web::http::header::ContentType;
    use actix_web::http::StatusCode;
    use actix_web::test::TestRequest;
    use actix_web::web::{scope, Data};
    use actix_web::{test, App};
    use serde_json::Map;

    #[test]
    async fn get_empty_array() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get().uri("/").to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert!(res.is_empty());
        Ok(())
    }

    #[test]
    async fn get_returns_all_submissions() -> Result<()> {
        let pool = pool();

        let open_args = InsertArgs {
            origin: "coinos".to_string(),
            external_id: "1".to_string(),
            lat: 1.23,
            lon: 4.56,
            category: "cafe".to_string(),
            name: "Open Place".to_string(),
            extra_fields: Map::new(),
            submitted_by: None,
        };
        let open = db::main::place_submission::queries::insert(open_args, &pool).await?;

        let revoked_args = InsertArgs {
            origin: "coinos".to_string(),
            external_id: "2".to_string(),
            lat: 1.23,
            lon: 4.56,
            category: "cafe".to_string(),
            name: "Revoked Place".to_string(),
            extra_fields: Map::new(),
            submitted_by: None,
        };
        let revoked = db::main::place_submission::queries::insert(revoked_args, &pool).await?;
        db::main::place_submission::queries::set_revoked(revoked.id, true, &pool).await?;

        let closed_args = InsertArgs {
            origin: "coinos".to_string(),
            external_id: "3".to_string(),
            lat: 1.23,
            lon: 4.56,
            category: "cafe".to_string(),
            name: "Closed Place".to_string(),
            extra_fields: Map::new(),
            submitted_by: None,
        };
        let closed = db::main::place_submission::queries::insert(closed_args, &pool).await?;
        db::main::place_submission::queries::set_closed_at(
            closed.id,
            Some(time::OffsetDateTime::now_utc()),
            &pool,
        )
        .await?;

        let deleted_args = InsertArgs {
            origin: "coinos".to_string(),
            external_id: "4".to_string(),
            lat: 1.23,
            lon: 4.56,
            category: "cafe".to_string(),
            name: "Deleted Place".to_string(),
            extra_fields: Map::new(),
            submitted_by: None,
        };
        let deleted = db::main::place_submission::queries::insert(deleted_args, &pool).await?;
        db::main::place_submission::queries::set_deleted_at(
            deleted.id,
            Some(time::OffsetDateTime::now_utc()),
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get().uri("/").to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;

        let mut ids: Vec<i64> = res.iter().map(|it| it["id"].as_i64().unwrap()).collect();
        ids.sort();
        let mut expected = vec![open.id, revoked.id, closed.id, deleted.id];
        expected.sort();
        assert_eq!(expected, ids);
        assert!(res
            .iter()
            .find(|it| it["id"].as_i64() == Some(revoked.id))
            .is_some_and(|it| it["revoked"].as_bool() == Some(true)));
        assert!(res
            .iter()
            .find(|it| it["id"].as_i64() == Some(closed.id))
            .is_some_and(|it| !it["closed_at"].is_null()));
        assert!(res
            .iter()
            .find(|it| it["id"].as_i64() == Some(deleted.id))
            .is_some_and(|it| !it["deleted_at"].is_null()));
        assert!(res
            .iter()
            .all(|it| it["revocation_processed"].as_bool() == Some(false)));
        assert!(res.iter().all(|it| it["osm_id"].is_null()));

        let req = TestRequest::get().uri("/?revoked=true").to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(1, res.len());
        assert_eq!(revoked.id, res[0]["id"].as_i64().unwrap());

        let req = TestRequest::get().uri("/?revoked=false").to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        let mut ids: Vec<i64> = res.iter().map(|it| it["id"].as_i64().unwrap()).collect();
        ids.sort();
        let mut expected = vec![open.id, closed.id, deleted.id];
        expected.sort();
        assert_eq!(expected, ids);

        Ok(())
    }

    #[test]
    async fn get_filters_by_creation_days() -> Result<()> {
        let pool = pool();
        let insert = |name: &str| {
            let pool = pool.clone();
            let args = InsertArgs {
                origin: "coinos".to_string(),
                external_id: name.to_string(),
                lat: 1.23,
                lon: 4.56,
                category: "cafe".to_string(),
                name: name.to_string(),
                extra_fields: Map::new(),
                submitted_by: None,
            };
            async move { db::main::place_submission::queries::insert(args, &pool).await }
        };
        let recent = insert("recent").await?;
        let old = insert("old").await?;
        db::main::place_submission::queries::set_created_at(
            old.id,
            time::OffsetDateTime::now_utc() - time::Duration::days(10),
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get().uri("/?days=7").to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(1, res.len());
        assert_eq!(recent.id, res[0]["id"].as_i64().unwrap());

        for bad in [0, -1, super::MAX_DAYS + 1] {
            let req = TestRequest::get()
                .uri(&format!("/?days={bad}"))
                .to_request();
            let res = test::call_service(&app, req).await;
            assert_eq!(StatusCode::BAD_REQUEST, res.status());
        }

        Ok(())
    }

    fn phuket_area_tags() -> Map<String, serde_json::Value> {
        let mut tags = db::main::area::schema::Area::mock_tags();
        tags.insert(
            "geo_json".into(),
            serde_json::json!({
                "type": "Feature",
                "properties": {},
                "geometry": {
                    "type": "Polygon",
                    "coordinates": [[
                        [98.21, 7.74],
                        [98.49, 7.74],
                        [98.35, 8.21],
                        [98.21, 7.74]
                    ]]
                }
            }),
        );
        tags
    }

    #[test]
    async fn get_filters_by_areas() -> Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(phuket_area_tags(), &pool).await?;
        let insert = |name: &str, lat: f64, lon: f64| {
            let pool = pool.clone();
            let args = InsertArgs {
                origin: "coinos".to_string(),
                external_id: name.to_string(),
                lat,
                lon,
                category: "cafe".to_string(),
                name: name.to_string(),
                extra_fields: Map::new(),
                submitted_by: None,
            };
            async move { db::main::place_submission::queries::insert(args, &pool).await }
        };
        let inside = insert("inside", 7.97, 98.33).await?;
        insert("outside_bbox", 51.5, -0.1).await?;
        insert("outside_polygon", 8.10, 98.25).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;

        for query in [
            format!("area={}", area.id),
            format!("areas={}", area.id),
            format!("area_ids={}", area.id),
            format!("areas={},{}", area.id, area.id),
            format!("areas={}", area.alias),
        ] {
            let req = TestRequest::get().uri(&format!("/?{query}")).to_request();
            let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
            assert_eq!(1, res.len(), "query {query}");
            assert_eq!(inside.id, res[0]["id"].as_i64().unwrap(), "query {query}");
        }

        let req = TestRequest::get().uri("/?areas=999999").to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(StatusCode::NOT_FOUND, res.status());

        Ok(())
    }

    #[test]
    async fn get_filters_by_source() -> Result<()> {
        let pool = pool();

        for (origin, external_id) in [("square", "1"), ("coinos", "1"), ("coinos", "2")] {
            let args = InsertArgs {
                origin: origin.to_string(),
                external_id: external_id.to_string(),
                lat: 1.23,
                lon: 4.56,
                category: "cafe".to_string(),
                name: format!("{origin} place"),
                extra_fields: Map::new(),
                submitted_by: None,
            };
            db::main::place_submission::queries::insert(args, &pool).await?;
        }

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;

        let req = TestRequest::get().uri("/?source=coinos").to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(2, res.len());
        assert!(res.iter().all(|r| r["origin"] == "coinos"));

        let req = TestRequest::get().uri("/?source=square").to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(1, res.len());
        assert_eq!("square", res[0]["origin"]);

        let req = TestRequest::get()
            .uri("/?source=does_not_exist")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert!(res.is_empty());

        Ok(())
    }

    #[test]
    async fn get_rewrites_ticket_url_to_web_link() -> Result<()> {
        let pool = pool();
        let args = InsertArgs {
            origin: "square".to_string(),
            external_id: "url-rewrite".to_string(),
            lat: 1.23,
            lon: 4.56,
            category: "cafe".to_string(),
            name: "URL rewrite probe".to_string(),
            extra_fields: Map::new(),
            submitted_by: None,
        };
        let submission = db::main::place_submission::queries::insert(args, &pool).await?;
        let api_url = "https://gitea.btcmap.org/api/v1/repos/teambtcmap/btcmap-data/issues/42";
        db::main::place_submission::queries::set_ticket_url(
            submission.id,
            api_url.to_string(),
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get().uri("/").to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;

        assert_eq!(
            "https://gitea.btcmap.org/teambtcmap/btcmap-data/issues/42",
            res[0]["ticket_url"].as_str().unwrap(),
        );
        Ok(())
    }

    #[test]
    async fn humanize_ticket_url_strips_api_prefix() {
        assert_eq!(
            "https://gitea.btcmap.org/teambtcmap/btcmap-data/issues/1",
            super::humanize_ticket_url(
                "https://gitea.btcmap.org/api/v1/repos/teambtcmap/btcmap-data/issues/1".to_string(),
            ),
        );
    }

    #[test]
    async fn humanize_ticket_url_leaves_non_gitea_urls_alone() {
        let url = "https://example.com/issue/123".to_string();
        assert_eq!(url.clone(), super::humanize_ticket_url(url));
    }

    #[test]
    async fn humanize_ticket_url_strips_only_first_occurrence() {
        assert_eq!(
            "https://gitea.btcmap.org/foo/api/v1/repos/bar",
            super::humanize_ticket_url(
                "https://gitea.btcmap.org/api/v1/repos/foo/api/v1/repos/bar".to_string(),
            ),
        );
    }

    async fn seed_user_with_token(pool: &crate::db::main::MainPool) -> Result<(i64, String)> {
        let user = db::main::user::queries::insert("tester", "", pool).await?;
        let secret = "test-secret".to_string();
        db::main::access_token::queries::insert(
            user.id,
            String::new(),
            secret.clone(),
            vec![Role::User],
            pool,
        )
        .await?;
        Ok((user.id, secret))
    }

    async fn seed_user_with_roles(
        pool: &crate::db::main::MainPool,
        name: &str,
        secret: &str,
        roles: &[Role],
    ) -> Result<i64> {
        let user = db::main::user::queries::insert(name, "", pool).await?;
        db::main::user::queries::set_roles(user.id, roles, pool).await?;
        db::main::access_token::queries::insert(
            user.id,
            String::new(),
            secret.to_string(),
            roles.to_vec(),
            pool,
        )
        .await?;
        Ok(user.id)
    }

    #[test]
    async fn get_me_requires_auth() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .service(scope("/users").service(super::get_me)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/users/me/place-submissions")
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        Ok(())
    }

    #[test]
    async fn get_me_returns_only_own_submissions_across_all_states() -> Result<()> {
        let pool = pool();
        let (user_id, secret) = seed_user_with_token(&pool).await?;
        let other = db::main::user::queries::insert("other", "", &pool).await?;

        let insert = |submitted_by: Option<i64>, name: &str| {
            let pool = pool.clone();
            let args = InsertArgs {
                origin: "user".to_string(),
                external_id: name.to_string(),
                lat: 1.0,
                lon: 2.0,
                category: "cafe".to_string(),
                name: name.to_string(),
                extra_fields: Map::new(),
                submitted_by,
            };
            async move { db::main::place_submission::queries::insert(args, &pool).await }
        };

        let open = insert(Some(user_id), "open").await?;
        let closed = insert(Some(user_id), "closed").await?;
        let revoked = insert(Some(user_id), "revoked").await?;
        insert(Some(other.id), "other").await?;
        insert(None, "unattributed").await?;

        db::main::place_submission::queries::set_closed_at(
            closed.id,
            Some(time::OffsetDateTime::now_utc()),
            &pool,
        )
        .await?;
        db::main::place_submission::queries::set_revoked(revoked.id, true, &pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/users").service(super::get_me)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/users/me/place-submissions")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;

        let mut ids: Vec<i64> = res.iter().map(|it| it["id"].as_i64().unwrap()).collect();
        ids.sort();
        let mut expected = vec![open.id, closed.id, revoked.id];
        expected.sort();
        assert_eq!(expected, ids);
        assert!(res
            .iter()
            .all(|it| it["submitted_by"].as_i64() == Some(user_id)));
        assert!(res
            .iter()
            .find(|it| it["id"].as_i64() == Some(closed.id))
            .is_some_and(|it| !it["closed_at"].is_null()));
        assert!(res
            .iter()
            .find(|it| it["id"].as_i64() == Some(revoked.id))
            .is_some_and(|it| it["revoked"].as_bool() == Some(true)));

        Ok(())
    }

    #[test]
    async fn patch_requires_privileged_auth() -> Result<()> {
        let pool = pool();
        let (_, user_secret) = seed_user_with_token(&pool).await?;
        let submission = db::main::place_submission::queries::insert(
            InsertArgs {
                origin: "coinos".to_string(),
                external_id: "1".to_string(),
                lat: 1.0,
                lon: 2.0,
                category: "cafe".to_string(),
                name: "Cafe".to_string(),
                extra_fields: Map::new(),
                submitted_by: None,
            },
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/place-submissions").service(super::patch)),
        )
        .await;

        let req = TestRequest::patch()
            .uri(&format!("/place-submissions/{}", submission.id))
            .insert_header(ContentType::json())
            .set_payload(r#"{"revocation_processed":true}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(StatusCode::UNAUTHORIZED, res.status());

        let req = TestRequest::patch()
            .uri(&format!("/place-submissions/{}", submission.id))
            .insert_header((header::AUTHORIZATION, format!("Bearer {user_secret}")))
            .insert_header(ContentType::json())
            .set_payload(r#"{"revocation_processed":true}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(StatusCode::FORBIDDEN, res.status());

        Ok(())
    }

    #[test]
    async fn patch_admin_and_root_can_edit_submission() -> Result<()> {
        let pool = pool();
        let insert = |name: &str| {
            let pool = pool.clone();
            let args = InsertArgs {
                origin: "coinos".to_string(),
                external_id: name.to_string(),
                lat: 1.0,
                lon: 2.0,
                category: "cafe".to_string(),
                name: name.to_string(),
                extra_fields: Map::new(),
                submitted_by: None,
            };
            async move { db::main::place_submission::queries::insert(args, &pool).await }
        };

        for (name, role, secret) in [
            ("admin", Role::Admin, "admin-secret"),
            ("root", Role::Root, "root-secret"),
        ] {
            seed_user_with_roles(&pool, name, secret, &[role]).await?;
            let submission = insert(name).await?;

            let app = test::init_service(
                App::new()
                    .app_data(Data::new(pool.clone()))
                    .service(scope("/place-submissions").service(super::patch)),
            )
            .await;

            let req = TestRequest::patch()
                .uri(&format!("/place-submissions/{}", submission.id))
                .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
                .insert_header(ContentType::json())
                .set_payload(
                    r#"{
                        "lat": 3.0,
                        "lon": 4.0,
                        "category": "bar",
                        "name": "Updated",
                        "extra_fields": {"website": "https://example.com"},
                        "ticket_url": "https://gitea.btcmap.org/teambtcmap/btcmap-data/issues/1",
                        "revoked": true,
                        "revocation_processed": true,
                        "osm_id": "node:333",
                        "closed_at": "2026-01-02T03:04:05Z"
                    }"#
                    .as_bytes(),
                )
                .to_request();
            let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
            assert_eq!(submission.id, res["id"].as_i64().unwrap());
            assert_eq!(3.0, res["lat"].as_f64().unwrap());
            assert_eq!(4.0, res["lon"].as_f64().unwrap());
            assert_eq!("bar", res["category"]);
            assert_eq!("Updated", res["name"]);
            assert_eq!("https://example.com", res["extra_fields"]["website"]);
            assert_eq!(
                "https://gitea.btcmap.org/teambtcmap/btcmap-data/issues/1",
                res["ticket_url"]
            );
            assert_eq!(Some(true), res["revoked"].as_bool());
            assert_eq!(Some(true), res["revocation_processed"].as_bool());
            assert_eq!("node:333", res["osm_id"]);
            assert_eq!("2026-01-02T03:04:05Z", res["closed_at"]);

            let stored =
                db::main::place_submission::queries::select_by_id(submission.id, &pool).await?;
            assert_eq!(3.0, stored.lat);
            assert_eq!(true, stored.revocation_processed);
            assert_eq!("node:333", stored.osm_id.as_deref().unwrap());

            let req = TestRequest::patch()
                .uri(&format!("/place-submissions/{}", submission.id))
                .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
                .insert_header(ContentType::json())
                .set_payload(r#"{"closed_at":null,"ticket_url":null,"osm_id":null}"#.as_bytes())
                .to_request();
            let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
            assert!(res["closed_at"].is_null());
            assert!(res["ticket_url"].is_null());
            assert!(res["osm_id"].is_null());
        }

        Ok(())
    }

    #[test]
    async fn patch_rejects_invalid_input_and_empty_body() -> Result<()> {
        let pool = pool();
        seed_user_with_roles(&pool, "admin", "admin-secret", &[Role::Admin]).await?;
        let submission = db::main::place_submission::queries::insert(
            InsertArgs {
                origin: "coinos".to_string(),
                external_id: "1".to_string(),
                lat: 1.0,
                lon: 2.0,
                category: "cafe".to_string(),
                name: "Cafe".to_string(),
                extra_fields: Map::new(),
                submitted_by: None,
            },
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/place-submissions").service(super::patch)),
        )
        .await;

        for body in [
            r#"{}"#,
            r#"{"lat":100.0}"#,
            r#"{"name":"  "}"#,
            r#"{"closed_at":"not-a-date"}"#,
            r#"{"osm_id":"node/333"}"#,
            r#"{"osm_id":"node:0"}"#,
            r#"{"osm_id":"place:333"}"#,
        ] {
            let req = TestRequest::patch()
                .uri(&format!("/place-submissions/{}", submission.id))
                .insert_header((header::AUTHORIZATION, "Bearer admin-secret"))
                .insert_header(ContentType::json())
                .set_payload(body.as_bytes())
                .to_request();
            let res = test::call_service(&app, req).await;
            assert_eq!(StatusCode::BAD_REQUEST, res.status(), "body: {body}");
        }

        let req = TestRequest::patch()
            .uri("/place-submissions/999999")
            .insert_header((header::AUTHORIZATION, "Bearer admin-secret"))
            .insert_header(ContentType::json())
            .set_payload(r#"{"revocation_processed":true}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(StatusCode::NOT_FOUND, res.status());

        Ok(())
    }

    #[test]
    async fn post_requires_auth() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .service(scope("/place-submissions").service(super::post)),
        )
        .await;
        let req = TestRequest::post()
            .uri("/place-submissions")
            .insert_header(ContentType::json())
            .set_payload(r#"{"lat":1.0,"lon":2.0,"category":"cafe","name":"Cafe"}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        Ok(())
    }

    #[test]
    async fn post_creates_submission() -> Result<()> {
        let pool = pool();
        let (user_id, secret) = seed_user_with_token(&pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool.clone()))
                .service(scope("/place-submissions").service(super::post)),
        )
        .await;

        let req = TestRequest::post()
            .uri("/place-submissions")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .insert_header(ContentType::json())
            .set_payload(
                r#"{"lat":18.2649,"lon":98.5013,"category":"cafe","name":"Satoshi Cafe","extra_fields":{"website":"https://example.com"}}"#
                    .as_bytes(),
            )
            .to_request();
        let res: super::PostResponse = test::call_and_read_body_json(&app, req).await;

        assert_eq!(res.id, 1);
        assert_eq!(res.origin, "user");

        let stored = db::main::place_submission::queries::select_by_id(res.id, &pool).await?;
        assert_eq!(stored.origin, "user");
        assert_eq!(stored.submitted_by, Some(user_id));
        assert_eq!(stored.lat, 18.2649);
        assert_eq!(stored.lon, 98.5013);
        assert_eq!(stored.category, "cafe");
        assert_eq!(stored.name, "Satoshi Cafe");
        assert_eq!(
            stored.extra_fields.get("website").and_then(|v| v.as_str()),
            Some("https://example.com"),
        );

        Ok(())
    }

    #[test]
    async fn post_assigns_a_uuid_external_id_for_db_compat() -> Result<()> {
        let pool = pool();
        let (_, secret) = seed_user_with_token(&pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool.clone()))
                .service(scope("/place-submissions").service(super::post)),
        )
        .await;

        let req = TestRequest::post()
            .uri("/place-submissions")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .insert_header(ContentType::json())
            .set_payload(
                r#"{"lat":18.2649,"lon":98.5013,"category":"cafe","name":"Satoshi Cafe"}"#
                    .as_bytes(),
            )
            .to_request();
        let res: super::PostResponse = test::call_and_read_body_json(&app, req).await;

        let stored = db::main::place_submission::queries::select_by_id(res.id, &pool).await?;
        assert!(
            uuid::Uuid::parse_str(&stored.external_id).is_ok(),
            "expected stored external_id to be a UUID, got {:?}",
            stored.external_id,
        );

        Ok(())
    }

    #[test]
    async fn post_generates_unique_external_ids_across_calls() -> Result<()> {
        let pool = pool();
        let (_, secret) = seed_user_with_token(&pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool.clone()))
                .service(scope("/place-submissions").service(super::post)),
        )
        .await;

        let req = TestRequest::post()
            .uri("/place-submissions")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .insert_header(ContentType::json())
            .set_payload(r#"{"lat":1.0,"lon":2.0,"category":"cafe","name":"First"}"#.as_bytes())
            .to_request();
        let first: super::PostResponse = test::call_and_read_body_json(&app, req).await;

        let req = TestRequest::post()
            .uri("/place-submissions")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .insert_header(ContentType::json())
            .set_payload(r#"{"lat":3.0,"lon":4.0,"category":"cafe","name":"Second"}"#.as_bytes())
            .to_request();
        let second: super::PostResponse = test::call_and_read_body_json(&app, req).await;

        assert_ne!(first.id, second.id);

        let first_stored =
            db::main::place_submission::queries::select_by_id(first.id, &pool).await?;
        let second_stored =
            db::main::place_submission::queries::select_by_id(second.id, &pool).await?;
        assert_ne!(first_stored.external_id, second_stored.external_id);

        Ok(())
    }

    #[test]
    async fn post_ignores_client_supplied_external_id() -> Result<()> {
        let pool = pool();
        let (_, secret) = seed_user_with_token(&pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool.clone()))
                .service(scope("/place-submissions").service(super::post)),
        )
        .await;

        let req = TestRequest::post()
            .uri("/place-submissions")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .insert_header(ContentType::json())
            .set_payload(
                r#"{"external_id":"client-supplied","lat":1.0,"lon":2.0,"category":"cafe","name":"Cafe"}"#
                    .as_bytes(),
            )
            .to_request();
        let res: super::PostResponse = test::call_and_read_body_json(&app, req).await;

        let stored = db::main::place_submission::queries::select_by_id(res.id, &pool).await?;
        assert_ne!(stored.external_id, "client-supplied");

        Ok(())
    }

    #[test]
    async fn post_rejects_out_of_range_lat() -> Result<()> {
        let pool = pool();
        let (_, secret) = seed_user_with_token(&pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/place-submissions").service(super::post)),
        )
        .await;

        let req = TestRequest::post()
            .uri("/place-submissions")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .insert_header(ContentType::json())
            .set_payload(r#"{"lat":120.0,"lon":0.0,"category":"cafe","name":"Cafe"}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        Ok(())
    }

    #[test]
    async fn post_rejects_out_of_range_lon() -> Result<()> {
        let pool = pool();
        let (_, secret) = seed_user_with_token(&pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/place-submissions").service(super::post)),
        )
        .await;

        let req = TestRequest::post()
            .uri("/place-submissions")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .insert_header(ContentType::json())
            .set_payload(r#"{"lat":0.0,"lon":200.0,"category":"cafe","name":"Cafe"}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        Ok(())
    }

    #[test]
    async fn post_rejects_empty_category() -> Result<()> {
        let pool = pool();
        let (_, secret) = seed_user_with_token(&pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/place-submissions").service(super::post)),
        )
        .await;

        let req = TestRequest::post()
            .uri("/place-submissions")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .insert_header(ContentType::json())
            .set_payload(r#"{"lat":0.0,"lon":0.0,"category":"   ","name":"Cafe"}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        Ok(())
    }

    #[test]
    async fn post_rejects_empty_name() -> Result<()> {
        let pool = pool();
        let (_, secret) = seed_user_with_token(&pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/place-submissions").service(super::post)),
        )
        .await;

        let req = TestRequest::post()
            .uri("/place-submissions")
            .insert_header((header::AUTHORIZATION, format!("Bearer {secret}")))
            .insert_header(ContentType::json())
            .set_payload(r#"{"lat":0.0,"lon":0.0,"category":"cafe","name":"   "}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        Ok(())
    }
}
