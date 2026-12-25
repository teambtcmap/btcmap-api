use crate::db;
use crate::db::image::ImagePool;
use crate::db::main::area::schema::Area;
use crate::db::main::user::schema::Role;
use crate::db::main::MainPool;
use crate::rest::auth::Auth;
use crate::rest::error::RestResult as Res;
use crate::rest::error::{RestApiError, RestApiErrorCode};
use crate::rest::v4::events::{resolve_authors, with_author, Item as EventItem};
use crate::rest::v4::point_in_geometries;
use crate::rest::v4::top_editors::{
    extract_tip_url, far_future, parse_date, validate_limit, TopEditor, EXCLUDED_USER_IDS,
};
use crate::rest::v4::users::PublicUser;
use crate::rest::v4::Nullable;
use crate::service;
use crate::Error;
use actix_web::{
    delete, get, patch, post, put, web::Data, web::Json, web::Path, web::Query, HttpResponse,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use time::macros::format_description;
use time::{Date, OffsetDateTime};

#[derive(Deserialize)]
pub struct SearchArgs {
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub r#type: Option<String>,
    /// Field projection for incremental sync mode. Supplying any of `fields`,
    /// `updated_since`, `limit` or `include_deleted` selects sync mode. Only the
    /// requested fields are returned, plus `id`; an omitted or empty `fields`
    /// returns just `id`.
    pub fields: Option<String>,
    #[serde(default)]
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_since: Option<OffsetDateTime>,
    pub limit: Option<i64>,
    pub include_deleted: Option<bool>,
    pub lang: Option<String>,
}

impl SearchArgs {
    /// Search fields select the pre-existing coordinate search mode.
    fn has_search_fields(&self) -> bool {
        self.lat.is_some() || self.lon.is_some() || self.r#type.is_some()
    }

    /// Sync fields select incremental sync mode.
    fn has_sync_fields(&self) -> bool {
        self.fields.is_some()
            || self.updated_since.is_some()
            || self.limit.is_some()
            || self.include_deleted.is_some()
    }
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct AreaSearchResult {
    #[ts(type = "number")]
    pub id: i64,
    pub name: String,
    pub r#type: String,
    pub url_alias: String,
    pub icon: Option<String>,
    pub website_url: String,
    pub upcoming_events: Vec<EventItem>,
}

/// Delta sync payload. Every field except `id` is optional and omitted unless
/// the caller asked for it in `fields`, so a client only pays for the columns
/// it stores. The raw `tags` blob is never exposed as a whole; each value is
/// instead surfaced through a named field, and geometry is available through
/// `bbox` (compact, for map placement) and `geo_json` (the full polygon, only
/// sent when explicitly requested because it can be large).
#[derive(Default, Serialize, Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct AreaDelta {
    #[ts(type = "number")]
    pub id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub r#type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub url_alias: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub icon_wide: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub website_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub description: Option<String>,
    /// Every `name:<lang>` tag whose language suffix is exactly two characters,
    /// keyed by that code. Lets an offline client pick the right name itself
    /// instead of paying for a round trip per language. The singular `name`
    /// above stays the base tag unless `lang` is passed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "Record<string, string>")]
    pub localized_name: Option<Map<String, Value>>,
    /// Every `description:<lang>` tag whose language suffix is exactly two
    /// characters, keyed by that code. Mirrors `localized_name`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "Record<string, string>")]
    pub localized_description: Option<Map<String, Value>>,
    /// `[west, south, east, north]`. Omitted when the area has no bbox of its
    /// own, i.e. the stored columns still hold the whole-world default.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub bbox: Option<[f64; 4]>,
    /// Full GeoJSON geometry exactly as stored in the area's tags. Only sent
    /// when explicitly requested via `fields` because polygons can be large.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "Record<string, unknown>")]
    pub geo_json: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(with = "time::serde::rfc3339::option", default)]
    #[ts(optional, type = "string")]
    pub created_at: Option<OffsetDateTime>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(with = "time::serde::rfc3339::option", default)]
    #[ts(optional, type = "string")]
    pub updated_at: Option<OffsetDateTime>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(with = "time::serde::rfc3339::option", default)]
    #[ts(optional, type = "string")]
    pub deleted_at: Option<OffsetDateTime>,
    /// Raw `verified:date` tag, a date-only string (`YYYY-MM-DD`) recording the
    /// last time the area was verified. Omitted when the area has never been
    /// verified.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub verified_at: Option<String>,
}

/// Fields accepted by `AreaDelta`. Anything else in `fields` is ignored, and
/// `id` is always present. Deliberately excludes arbitrary raw tags: geometry
/// is exposed through `bbox` and `geo_json` only.
const DELTA_FIELDS: &[&str] = &[
    "name",
    "type",
    "url_alias",
    "icon",
    "icon_wide",
    "website_url",
    "description",
    "localized_name",
    "localized_description",
    "bbox",
    "geo_json",
    "created_at",
    "updated_at",
    "deleted_at",
    "verified_at",
];

/// The `bbox_*` columns default to the whole world, which is indistinguishable
/// from "never set". Reported as `None` rather than inviting a client to treat
/// an area as covering the entire planet.
const WORLD_BBOX: [f64; 4] = [-180.0, -90.0, 180.0, 90.0];

fn area_type(area: &Area) -> String {
    area.tags
        .get("type")
        .and_then(|it| it.as_str())
        .unwrap_or_default()
        .to_string()
}

fn area_tag(area: &Area, tag: &str) -> Option<String> {
    area.tags
        .get(tag)
        .and_then(|it| it.as_str())
        .map(str::to_string)
}

fn area_website_url(area: &Area) -> String {
    let r#type = area_type(area);
    let singular_type = if let Some(stripped) = r#type.strip_suffix("ies") {
        format!("{}y", stripped)
    } else if let Some(stripped) = r#type.strip_suffix('s') {
        stripped.to_string()
    } else {
        r#type
    };
    format!("https://btcmap.org/{}/{}", singular_type, area.alias())
}

fn area_bbox(area: &Area) -> Option<[f64; 4]> {
    let bbox = [
        area.bbox_west,
        area.bbox_south,
        area.bbox_east,
        area.bbox_north,
    ];
    (bbox != WORLD_BBOX).then_some(bbox)
}

fn area_delta(area: &Area, fields: &[&str], lang: Option<&str>) -> AreaDelta {
    let mut delta = AreaDelta {
        id: area.id,
        ..Default::default()
    };
    for field in fields.iter().filter(|it| DELTA_FIELDS.contains(*it)) {
        match *field {
            "name" => delta.name = Some(area.localized_tag("name", lang)),
            "type" => delta.r#type = Some(area_type(area)),
            "url_alias" => delta.url_alias = Some(area.alias()),
            "icon" => delta.icon = area_tag(area, "icon:square"),
            "icon_wide" => delta.icon_wide = area_tag(area, "icon:wide"),
            "website_url" => delta.website_url = Some(area_website_url(area)),
            "description" => delta.description = Some(area.localized_tag("description", lang)),
            "localized_name" => delta.localized_name = area.localized_tags("name"),
            "localized_description" => {
                delta.localized_description = area.localized_tags("description")
            }
            "bbox" => delta.bbox = area_bbox(area),
            "geo_json" => delta.geo_json = area.tags.get("geo_json").cloned(),
            "created_at" => delta.created_at = Some(area.created_at),
            "updated_at" => delta.updated_at = Some(area.updated_at),
            "deleted_at" => delta.deleted_at = area.deleted_at,
            "verified_at" => delta.verified_at = area_tag(area, "verified:date"),
            _ => {}
        }
    }
    delta
}

#[get("")]
pub async fn get(
    args: Query<SearchArgs>,
    pool: Data<MainPool>,
) -> Result<HttpResponse, RestApiError> {
    // The two parameter sets are mutually exclusive. Reject a request that mixes
    // them up front rather than silently picking a winner.
    if args.has_search_fields() && args.has_sync_fields() {
        return Err(RestApiError::invalid_input(
            "search and sync parameters cannot be combined",
        ));
    }
    if args.has_sync_fields() {
        return Ok(HttpResponse::Ok().json(sync(&args, &pool).await?));
    }

    let type_filter = args.r#type.clone();

    let (areas, attach_events) = if let (Some(lat), Some(lon)) = (args.lat, args.lon) {
        if !(-90.0..=90.0).contains(&lat) {
            return Err(RestApiError::new(
                RestApiErrorCode::InvalidInput,
                "Latitude must be between -90 and 90",
            ));
        }

        if !(-180.0..=180.0).contains(&lon) {
            return Err(RestApiError::new(
                RestApiErrorCode::InvalidInput,
                "Longitude must be between -180 and 180",
            ));
        }

        let areas = service::area::find_areas_by_lat_lon(lat, lon, &pool)
            .await
            .map_err(|_| RestApiError::database())?;
        (areas, true)
    } else {
        let areas = db::main::area::queries::select(None, false, None, &pool)
            .await
            .map_err(|_| RestApiError::database())?;
        (areas, false)
    };

    let filtered: Vec<_> = areas
        .into_iter()
        .filter(|area| {
            if let Some(ref filter_type) = type_filter {
                if area_type(area) != *filter_type {
                    return false;
                }
            }
            true
        })
        .collect();

    let events_by_area = if attach_events {
        upcoming_events_by_area(&filtered, &pool)
            .await
            .map_err(|_| RestApiError::database())?
    } else {
        HashMap::new()
    };

    let results: Vec<AreaSearchResult> = filtered
        .into_iter()
        .map(|area| AreaSearchResult {
            id: area.id,
            name: area.name(),
            r#type: area_type(&area),
            url_alias: area.alias(),
            icon: area_tag(&area, "icon:square"),
            website_url: area_website_url(&area),
            upcoming_events: events_by_area.get(&area.id).cloned().unwrap_or_default(),
        })
        .collect();

    Ok(HttpResponse::Ok().json(results))
}

/// Incremental sync path. Returns only the fields requested in `fields` (plus
/// `id`), filtered by `updated_since` and paged by `limit`. Callers never reach
/// here with search fields set: the handler rejects mixed requests, since a
/// `type` filter applied after `limit` would corrupt pages.
async fn sync(args: &SearchArgs, pool: &Data<MainPool>) -> Res<Vec<AreaDelta>> {
    let fields: Vec<&str> = args
        .fields
        .as_deref()
        .unwrap_or("")
        .split(',')
        .filter(|it| !it.is_empty())
        .collect();
    let updated_since = args.updated_since.unwrap_or(OffsetDateTime::UNIX_EPOCH);
    let include_deleted = args.include_deleted.unwrap_or(false) || fields.contains(&"deleted_at");
    let lang = args.lang.as_deref().map(|l| &l[..2.min(l.len())]);

    let areas =
        db::main::area::queries::select(Some(updated_since), include_deleted, args.limit, pool)
            .await
            .map_err(|_| RestApiError::database())?;

    Ok(Json(
        areas
            .iter()
            .map(|area| area_delta(area, &fields, lang))
            .collect(),
    ))
}

async fn upcoming_events_by_area(
    areas: &[crate::db::main::area::schema::Area],
    pool: &MainPool,
) -> crate::Result<HashMap<i64, Vec<EventItem>>> {
    let mut map: HashMap<i64, Vec<EventItem>> = HashMap::new();
    if areas.is_empty() {
        return Ok(map);
    }

    let mut west = f64::INFINITY;
    let mut south = f64::INFINITY;
    let mut east = f64::NEG_INFINITY;
    let mut north = f64::NEG_INFINITY;
    for area in areas {
        west = west.min(area.bbox_west);
        south = south.min(area.bbox_south);
        east = east.max(area.bbox_east);
        north = north.max(area.bbox_north);
    }

    let candidates =
        db::main::event::queries::select_upcoming_by_bbox(west, south, east, north, pool).await?;

    let authors = resolve_authors(candidates.iter().map(|it| it.submitted_by), pool).await?;

    for area in areas {
        let geometries = area.geo_json_geometries().unwrap_or_default();
        let events: Vec<EventItem> = candidates
            .iter()
            .filter(|event| point_in_geometries(event.lon, event.lat, &geometries))
            .map(|event| with_author(event, false, &authors))
            .collect();
        if !events.is_empty() {
            map.insert(area.id, events);
        }
    }

    Ok(map)
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export, rename = "Area")]
pub struct GetByIdRes {
    #[ts(type = "number")]
    pub id: i64,
    pub name: String,
    pub r#type: String,
    pub url_alias: String,
    pub icon: Option<String>,
    pub icon_wide: Option<String>,
    pub website_url: String,
    pub description: String,
    /// Last verification date (`YYYY-MM-DD`), or `null` when never verified.
    pub verified_at: Option<String>,
    /// Non-deleted admins, event managers and area managers whose geofence
    /// includes this area.
    pub maintainers: Vec<PublicUser>,
}

#[derive(Deserialize)]
pub struct GetByIdArgs {
    pub lang: Option<String>,
}

async fn area_maintainers(area_id: i64, pool: &MainPool) -> Result<Vec<PublicUser>, RestApiError> {
    let users = db::main::user::queries::select_admins_by_geofence_area_id(area_id, pool)
        .await
        .map_err(|_| RestApiError::database())?;
    Ok(users
        .into_iter()
        .map(|user| PublicUser {
            id: user.id,
            name: user.name,
            display_name: user.display_name,
        })
        .collect())
}

fn get_by_id_res(area: &Area, lang: Option<&str>, maintainers: Vec<PublicUser>) -> GetByIdRes {
    GetByIdRes {
        id: area.id,
        name: area.localized_tag("name", lang),
        r#type: area_type(area),
        url_alias: area.alias(),
        icon: area_tag(area, "icon:square"),
        icon_wide: area_tag(area, "icon:wide"),
        website_url: area_website_url(area),
        description: area.localized_tag("description", lang),
        verified_at: area_tag(area, "verified:date"),
        maintainers,
    }
}

#[get("{id}")]
pub async fn get_by_id(
    id: Path<String>,
    args: Query<GetByIdArgs>,
    pool: Data<MainPool>,
) -> Res<GetByIdRes> {
    if id.len() > 128 {
        return Err(RestApiError::invalid_input("id too long"));
    }
    let lang = args.lang.as_deref().map(|l| &l[..2.min(l.len())]);
    let area = db::main::area::queries::select_by_id_or_alias(id.into_inner(), &pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;
    let maintainers = area_maintainers(area.id, &pool).await?;
    Ok(Json(get_by_id_res(&area, lang, maintainers)))
}

/// Contact channels a caller may set through [`PostAreaArgs::contact`]. The
/// server prefixes each accepted channel with `contact:` when storing it, so the
/// request body uses bare channel names. Anything outside this allowlist is
/// ignored, so the endpoint can never write arbitrary or server-managed tags.
const SUBMITTABLE_CONTACT_CHANNELS: &[&str] = &[
    "discord",
    "email",
    "eventbrite",
    "facebook",
    "geyser",
    "github",
    "instagram",
    "line",
    "linkedin",
    "luma",
    "matrix",
    "meetup",
    "nostr",
    "phone",
    "reddit",
    "rss",
    "satlantis",
    "signal",
    "simplex",
    "telegram",
    "twitter",
    "website",
    "whatsapp",
    "youtube",
];

/// Request body for `POST /v4/areas`.
///
/// Generic area `tags` are abstracted away behind named fields instead of being
/// accepted verbatim. `contact` is the only free-form part and is filtered
/// through `SUBMITTABLE_CONTACT_CHANNELS`, so a caller can only ever set
/// known, non-sensitive tags.
#[derive(Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct PostAreaArgs {
    pub name: String,
    pub r#type: String,
    pub url_alias: String,
    #[ts(type = "Record<string, unknown>")]
    pub geo_json: Value,
    #[serde(default)]
    #[ts(optional)]
    pub description: Option<String>,
    /// Last verification date as `YYYY-MM-DD`, stored as the `verified:date`
    /// tag. A blank value is ignored.
    #[serde(default)]
    #[ts(optional)]
    pub verified_at: Option<String>,
    /// Well-known contact channels keyed by bare channel name (e.g. `telegram`),
    /// stored as `contact:<name>`. Channels outside
    /// `SUBMITTABLE_CONTACT_CHANNELS` are silently ignored.
    #[serde(default)]
    #[ts(optional, type = "Record<string, unknown>")]
    pub contact: Option<Map<String, Value>>,
}

/// Roles allowed to create areas. Mirrors the RPC `add_area` gate.
fn is_area_privileged(auth: &Auth) -> bool {
    auth.effective_roles()
        .iter()
        .any(|role| matches!(role, Role::AreaManager | Role::Admin | Role::Root))
}

/// Aliases are stored verbatim (production contains spaces, uppercase and
/// accented characters), so this only guards against values that break URLs or
/// storage: control characters and unbounded length.
fn validate_url_alias(alias: &str) -> Result<(), RestApiError> {
    if alias.chars().any(char::is_control) {
        return Err(RestApiError::invalid_input(
            "url_alias must not contain control characters",
        ));
    }
    if alias.len() > 128 {
        return Err(RestApiError::invalid_input("url_alias is too long"));
    }
    Ok(())
}

/// Area verification dates are day-granular (`YYYY-MM-DD`), matching how the
/// tag is stored, so reject anything that does not parse as a plain date.
fn validate_date(value: &str) -> Result<(), RestApiError> {
    let format = format_description!("[year]-[month]-[day]");
    Date::parse(value, &format)
        .map(|_| ())
        .map_err(|_| RestApiError::invalid_input("verified_at must be a YYYY-MM-DD date"))
}

fn build_area_tags(args: &PostAreaArgs) -> Result<Map<String, Value>, RestApiError> {
    let name = args.name.trim();
    let r#type = args.r#type.trim();
    let url_alias = args.url_alias.trim();
    if name.is_empty() {
        return Err(RestApiError::invalid_input("name cannot be empty"));
    }
    if r#type.is_empty() {
        return Err(RestApiError::invalid_input("type cannot be empty"));
    }
    if url_alias.is_empty() {
        return Err(RestApiError::invalid_input("url_alias cannot be empty"));
    }
    validate_url_alias(url_alias)?;
    serde_json::to_string(&args.geo_json)
        .ok()
        .and_then(|it| it.parse::<geojson::GeoJson>().ok())
        .ok_or_else(|| RestApiError::invalid_input("geo_json must be valid GeoJSON"))?;

    let mut tags = Map::new();
    tags.insert("name".into(), Value::String(name.into()));
    tags.insert("type".into(), Value::String(r#type.into()));
    tags.insert("url_alias".into(), Value::String(url_alias.into()));
    tags.insert("geo_json".into(), args.geo_json.clone());
    if let Some(description) = args
        .description
        .as_deref()
        .map(str::trim)
        .filter(|it| !it.is_empty())
    {
        tags.insert("description".into(), Value::String(description.into()));
    }
    if let Some(verified_at) = args
        .verified_at
        .as_deref()
        .map(str::trim)
        .filter(|it| !it.is_empty())
    {
        validate_date(verified_at)?;
        tags.insert("verified:date".into(), Value::String(verified_at.into()));
    }
    if let Some(contact) = &args.contact {
        for (channel, value) in contact {
            if !SUBMITTABLE_CONTACT_CHANNELS.contains(&channel.as_str()) {
                continue;
            }
            // A missing value is a no-op, but a present one has to be a string:
            // the tag schema only ever stores strings, and silently coercing a
            // number or object would surprise the caller.
            if value.is_null() {
                continue;
            }
            let value = value.as_str().ok_or_else(|| {
                RestApiError::invalid_input(format!("contact.{channel} must be a string"))
            })?;
            let value = value.trim();
            if !value.is_empty() {
                tags.insert(format!("contact:{channel}"), Value::String(value.into()));
            }
        }
    }
    Ok(tags)
}

/// `POST /v4/areas`
///
/// Creates a new area. Restricted to area managers, admins and roots. A caller
/// with a non-empty geofence is rejected, since a brand new top-level area
/// would fall outside every area they are allowed to manage; this mirrors the
/// RPC `add_area` rule.
#[post("")]
pub async fn post(auth: Auth, args: Json<PostAreaArgs>, pool: Data<MainPool>) -> Res<GetByIdRes> {
    let user = auth.user.as_ref().ok_or_else(RestApiError::unauthorized)?;
    if !is_area_privileged(&auth) {
        return Err(RestApiError::forbidden());
    }
    if !user.geofence.is_empty() {
        return Err(RestApiError::new(
            RestApiErrorCode::Forbidden,
            "Cannot create areas while your geofence is set; ask an admin to create the area",
        ));
    }

    let tags = build_area_tags(&args)?;
    let alias = tags
        .get("url_alias")
        .and_then(|it| it.as_str())
        .unwrap_or_default()
        .to_string();
    match service::area::is_alias_taken(&alias, &pool).await {
        Ok(true) => {
            return Err(RestApiError::invalid_input(format!(
                "url_alias '{alias}' is already taken"
            )))
        }
        Ok(false) => {}
        Err(_) => return Err(RestApiError::database()),
    }

    // `build_area_tags` has already validated geo_json and the alias, so any
    // remaining failure here is internal (bbox/sync/mapping), not caller input.
    let area = service::area::insert(tags, &pool)
        .await
        .map_err(|_| RestApiError::database())?;
    let maintainers = area_maintainers(area.id, &pool).await?;
    Ok(Json(get_by_id_res(&area, None, maintainers)))
}

/// Request body for `PATCH /v4/areas/{id}`. Every field is optional: omitted
/// fields are left unchanged, and `null` clears an optional field. Mirrors the
/// create body minus `url_alias`, which is immutable.
#[derive(Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct PatchAreaArgs {
    #[serde(default)]
    #[ts(optional)]
    pub name: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub r#type: Option<String>,
    /// A string sets the description; `null` clears it; an omitted or blank
    /// value leaves it unchanged.
    #[serde(default)]
    #[ts(optional, type = "string | null")]
    pub description: Nullable<String>,
    /// A new geometry. `null` is rejected: an area cannot lose its geometry
    /// (and with it its bounding box).
    #[serde(default)]
    #[ts(optional, type = "Record<string, unknown>")]
    pub geo_json: Nullable<Value>,
    /// A `YYYY-MM-DD` string sets the verification date (stored as
    /// `verified:date`); `null` clears it; an omitted or blank value leaves it
    /// unchanged.
    #[serde(default)]
    #[ts(optional, type = "string | null")]
    pub verified_at: Nullable<String>,
    /// Well-known contact channels keyed by bare channel name (e.g. `telegram`),
    /// stored as `contact:<name>`. `null` removes a channel; omitted channels
    /// are left unchanged. Channels outside `SUBMITTABLE_CONTACT_CHANNELS` are
    /// silently ignored.
    #[serde(default)]
    #[ts(optional, type = "Record<string, unknown | null>")]
    pub contact: Option<Map<String, Value>>,
}

/// Translate a `PATCH` body into the tag patch understood by
/// [`service::area::patch_tags`]. A `null` value deletes the tag (JSON merge
/// patch semantics), which is how optional fields are cleared.
fn build_area_patch(args: &PatchAreaArgs) -> Result<Map<String, Value>, RestApiError> {
    // Named `tags` rather than `patch` so it does not shadow the `patch` handler
    // that the `#[patch]` attribute macro defines at module scope.
    let mut tags = Map::new();

    if let Some(name) = &args.name {
        let name = name.trim();
        if name.is_empty() {
            return Err(RestApiError::invalid_input("name cannot be empty"));
        }
        tags.insert("name".into(), Value::String(name.into()));
    }

    if let Some(r#type) = &args.r#type {
        let r#type = r#type.trim();
        if r#type.is_empty() {
            return Err(RestApiError::invalid_input("type cannot be empty"));
        }
        tags.insert("type".into(), Value::String(r#type.into()));
    }

    match &args.description.0 {
        // Omitted: leave the description alone.
        None => {}
        // Explicit null: clear it.
        Some(None) => {
            tags.insert("description".into(), Value::Null);
        }
        // A blank description reads as "no description" on create, so on update
        // it is a no-op rather than a clear.
        Some(Some(description)) => {
            let description = description.trim();
            if !description.is_empty() {
                tags.insert("description".into(), Value::String(description.into()));
            }
        }
    }

    match &args.geo_json.0 {
        // Omitted: leave the geometry alone.
        None => {}
        // Explicit null: an area can't lose its geometry.
        Some(None) => {
            return Err(RestApiError::invalid_input("geo_json cannot be removed"));
        }
        Some(Some(geo_json)) => {
            serde_json::to_string(geo_json)
                .ok()
                .and_then(|it| it.parse::<geojson::GeoJson>().ok())
                .ok_or_else(|| RestApiError::invalid_input("geo_json must be valid GeoJSON"))?;
            tags.insert("geo_json".into(), geo_json.clone());
        }
    }

    match &args.verified_at.0 {
        // Omitted: leave the verification date alone.
        None => {}
        // Explicit null: clear it.
        Some(None) => {
            tags.insert("verified:date".into(), Value::Null);
        }
        // A blank value is a no-op, matching create's handling.
        Some(Some(verified_at)) => {
            let verified_at = verified_at.trim();
            if !verified_at.is_empty() {
                validate_date(verified_at)?;
                tags.insert("verified:date".into(), Value::String(verified_at.into()));
            }
        }
    }

    if let Some(contact) = &args.contact {
        for (channel, value) in contact {
            if !SUBMITTABLE_CONTACT_CHANNELS.contains(&channel.as_str()) {
                continue;
            }
            let key = format!("contact:{channel}");
            if value.is_null() {
                tags.insert(key, Value::Null);
                continue;
            }
            let value = value.as_str().ok_or_else(|| {
                RestApiError::invalid_input(format!("contact.{channel} must be a string or null"))
            })?;
            // A blank value is a no-op, matching create's handling.
            let value = value.trim();
            if !value.is_empty() {
                tags.insert(key, Value::String(value.into()));
            }
        }
    }

    Ok(tags)
}

/// `PATCH /v4/areas/{id}`
///
/// Partially updates an area. Restricted to area managers, admins and roots,
/// like `POST /v4/areas`, but a non-empty geofence is allowed as long as the
/// target area is inside it. `url_alias` is immutable; send the other fields you
/// want to change and omit the rest. A geofenced caller may edit their own
/// area's attributes but never its geometry, since redrawing the boundary would
/// let them escape the geofence that scopes them.
#[patch("{id}")]
pub async fn patch(
    id: Path<String>,
    auth: Auth,
    args: Json<PatchAreaArgs>,
    pool: Data<MainPool>,
) -> Res<GetByIdRes> {
    let user = auth.user.as_ref().ok_or_else(RestApiError::unauthorized)?;
    if !is_area_privileged(&auth) {
        return Err(RestApiError::forbidden());
    }
    if id.len() > 128 {
        return Err(RestApiError::invalid_input("id too long"));
    }
    let area = db::main::area::queries::select_by_id_or_alias(id.into_inner(), &pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;

    service::area::check_geofence(user, &area.id.to_string(), &pool)
        .await
        .map_err(|_| RestApiError::forbidden())?;

    // A geofence is what scopes a caller to a set of areas. Letting a geofenced
    // caller redraw the boundary would let them escape it, so geometry changes
    // are reserved for callers without a geofence, even on their own areas.
    if !user.geofence.is_empty() && args.geo_json.0.is_some() {
        return Err(RestApiError::new(
            RestApiErrorCode::Forbidden,
            "Cannot change area geometry while your geofence is set; ask an admin",
        ));
    }

    let tags = build_area_patch(&args)?;
    let area = service::area::patch_tags(&area.id.to_string(), tags, &pool)
        .await
        .map_err(|_| RestApiError::database())?;
    let maintainers = area_maintainers(area.id, &pool).await?;
    Ok(Json(get_by_id_res(&area, None, maintainers)))
}

#[get("/saved")]
pub async fn get_saved(auth: Auth, pool: Data<MainPool>) -> Res<Vec<AreaSearchResult>> {
    let user = auth.user.ok_or(RestApiError::unauthorized())?;
    let areas = db::main::area::queries::select_by_ids(&user.saved_areas, &pool)
        .await
        .map_err(|_| RestApiError::database())?;
    let results: Vec<AreaSearchResult> = areas
        .into_iter()
        .map(|area| {
            let r#type = area.tags.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let singular_type = if let Some(stripped) = r#type.strip_suffix("ies") {
                format!("{}y", stripped)
            } else if let Some(stripped) = r#type.strip_suffix('s') {
                stripped.to_string()
            } else {
                r#type.to_string()
            };
            let url_alias = area.alias();
            AreaSearchResult {
                id: area.id,
                name: area.name(),
                r#type: r#type.to_string(),
                url_alias: url_alias.clone(),
                icon: area
                    .tags
                    .get("icon:square")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                website_url: format!("https://btcmap.org/{}/{}", singular_type, url_alias),
                upcoming_events: vec![],
            }
        })
        .collect();
    Ok(Json(results))
}

#[put("/saved")]
pub async fn put_saved(auth: Auth, args: Json<Vec<i64>>, pool: Data<MainPool>) -> Res<Vec<i64>> {
    let user = auth.user.ok_or(RestApiError::unauthorized())?;
    db::main::user::queries::set_saved_areas(user.id, &args, &pool)
        .await
        .map_err(|_| RestApiError::database())?;
    Ok(actix_web::web::Json(args.into_inner()))
}

#[post("/saved")]
pub async fn post_saved(auth: Auth, args: Json<i64>, pool: Data<MainPool>) -> Res<Vec<i64>> {
    let user = auth.user.ok_or(RestApiError::unauthorized())?;
    let mut saved_areas = user.saved_areas.clone();
    if !saved_areas.contains(&args) {
        saved_areas.push(args.into_inner());
    }
    db::main::user::queries::set_saved_areas(user.id, &saved_areas, &pool)
        .await
        .map_err(|_| RestApiError::database())?;
    Ok(actix_web::web::Json(saved_areas))
}

#[delete("/saved/{id}")]
pub async fn delete_saved(auth: Auth, path: Path<i64>, pool: Data<MainPool>) -> Res<Vec<i64>> {
    let user = auth.user.ok_or(RestApiError::unauthorized())?;
    let id = path.into_inner();
    let mut saved_areas = user.saved_areas.clone();
    saved_areas.retain(|x| *x != id);
    db::main::user::queries::set_saved_areas(user.id, &saved_areas, &pool)
        .await
        .map_err(|_| RestApiError::database())?;
    Ok(actix_web::web::Json(saved_areas))
}

#[derive(Deserialize)]
pub struct GetTopEditorsForAreaArgs {
    period_start: Option<String>,
    period_end: Option<String>,
    limit: Option<i64>,
}

/// Return the most active editors whose changes fell on places inside the given
/// area. Mirrors the global `/v4/top-editors` response shape and bot-id
/// blocklist; the only difference is the area scope and the date-range params
/// being optional (default to an open range).
#[get("{id}/top-editors")]
pub async fn get_by_id_top_editors(
    id: Path<String>,
    args: Query<GetTopEditorsForAreaArgs>,
    pool: Data<MainPool>,
) -> Res<Vec<TopEditor>> {
    if id.len() > 128 {
        return Err(RestApiError::invalid_input("id too long"));
    }
    let area = db::main::area::queries::select_by_id_or_alias(id.into_inner(), &pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;

    let period_start = match args.period_start.as_deref() {
        Some(s) => parse_date(s, true)?,
        None => OffsetDateTime::UNIX_EPOCH,
    };
    let period_end = match args.period_end.as_deref() {
        Some(s) => parse_date(s, false)?,
        None => far_future(),
    };
    let limit = validate_limit(args.limit)?;

    let editors = db::main::osm_user::queries::select_most_active_for_area(
        area.id,
        period_start,
        period_end,
        limit,
        EXCLUDED_USER_IDS,
        &pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;

    let editors: Vec<TopEditor> = editors
        .into_iter()
        .map(|e| TopEditor {
            id: e.id,
            name: e.name,
            avatar_url: e.image_url,
            total_edits: e.edits,
            places_created: e.created,
            places_updated: e.updated,
            places_deleted: e.deleted,
            tip_url: extract_tip_url(&e.description),
        })
        .collect();

    Ok(Json(editors))
}

#[derive(Deserialize)]
pub struct GetImageArgs {
    pub r#type: String,
    pub w: Option<u32>,
    pub h: Option<u32>,
}

#[get("{id}/image")]
pub async fn get_by_id_image(
    id: Path<String>,
    args: Query<GetImageArgs>,
    pool: Data<MainPool>,
    image_pool: Data<ImagePool>,
) -> Result<HttpResponse, RestApiError> {
    if id.len() > 128 {
        return Err(RestApiError::invalid_input("id too long"));
    }
    if let Some(0) = args.w {
        return Err(RestApiError::invalid_input("w must be greater than 0"));
    }
    if let Some(0) = args.h {
        return Err(RestApiError::invalid_input("h must be greater than 0"));
    }
    let area = db::main::area::queries::select_by_id_or_alias(id.into_inner(), &pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;

    let image =
        db::image::area::queries::select_by_area_id_and_type(area.id, &args.r#type, &image_pool)
            .await
            .map_err(|_| RestApiError::database())?
            .ok_or(RestApiError::not_found())?;

    let bytes = image.image_data;
    let (bytes, content_type) = service::image::render(bytes, args.w, args.h)
        .await
        .map_err(|_| RestApiError::database())?;
    Ok(HttpResponse::Ok().content_type(content_type).body(bytes))
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::db::main::area::schema::Area;
    use crate::db::main::test::pool;
    use crate::{db, Result};
    use actix_web::http::{header, StatusCode};
    use actix_web::test::TestRequest;
    use actix_web::web::{scope, Data};
    use actix_web::{test, App};
    use serde_json::json;
    use time::macros::datetime;

    #[test]
    async fn search_invalid_lat_returns_400() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get().uri("/?lat=91&lon=0").to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 400);
        Ok(())
    }

    #[test]
    async fn search_invalid_lon_returns_400() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get().uri("/?lat=0&lon=181").to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 400);
        Ok(())
    }

    #[test]
    async fn search_returns_results() -> Result<()> {
        let pool = pool();

        let mut tags = Area::mock_tags();
        tags.insert("name".into(), json!("Phuket"));
        tags.insert("type".into(), json!("country"));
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
        db::main::area::queries::insert(tags, &pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;

        let req = TestRequest::get().uri("/?lat=7.9&lon=98.3").to_request();
        let res: Vec<AreaSearchResult> = test::call_and_read_body_json(&app, req).await;

        assert!(!res.is_empty());
        assert_eq!(res[0].name, "Phuket");
        Ok(())
    }

    fn phuket_polygon() -> serde_json::Value {
        json!({
            "type": "Feature",
            "properties": {},
            "geometry": {
                "type": "Polygon",
                "coordinates": [[
                    [98.21, 7.74],
                    [98.49, 7.74],
                    [98.49, 8.21],
                    [98.21, 8.21],
                    [98.21, 7.74]
                ]]
            }
        })
    }

    fn phuket_area_tags(name: &str) -> serde_json::Map<String, serde_json::Value> {
        let mut tags = Area::mock_tags();
        tags.insert("name".into(), json!(name));
        tags.insert("type".into(), json!("country"));
        tags.insert("geo_json".into(), phuket_polygon());
        tags
    }

    #[test]
    async fn search_by_lat_lon_attaches_upcoming_event_inside_polygon() -> Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(phuket_area_tags("Phuket"), &pool).await?;
        let event = db::main::event::queries::insert(
            None,
            7.97,
            98.33,
            "future_event".to_string(),
            "https://example.com".to_string(),
            datetime!(2099-01-01 0:00 UTC),
            None,
            &pool,
        )
        .await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get().uri("/?lat=7.9&lon=98.3").to_request();
        let res: Vec<AreaSearchResult> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].id, area.id);
        assert_eq!(res[0].upcoming_events.len(), 1);
        assert_eq!(res[0].upcoming_events[0].id, event.id);
        Ok(())
    }

    #[test]
    async fn search_by_lat_lon_omits_event_outside_polygon() -> Result<()> {
        let pool = pool();
        db::main::area::queries::insert(phuket_area_tags("Phuket"), &pool).await?;
        db::main::event::queries::insert(
            None,
            51.5,
            -0.1,
            "london".to_string(),
            "https://example.com".to_string(),
            datetime!(2099-01-01 0:00 UTC),
            None,
            &pool,
        )
        .await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get().uri("/?lat=7.9&lon=98.3").to_request();
        let res: Vec<AreaSearchResult> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        assert!(res[0].upcoming_events.is_empty());
        Ok(())
    }

    #[test]
    async fn search_by_lat_lon_omits_past_event() -> Result<()> {
        let pool = pool();
        db::main::area::queries::insert(phuket_area_tags("Phuket"), &pool).await?;
        db::main::event::queries::insert(
            None,
            7.97,
            98.33,
            "past".to_string(),
            "https://example.com".to_string(),
            datetime!(2020-01-01 0:00 UTC),
            None,
            &pool,
        )
        .await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get().uri("/?lat=7.9&lon=98.3").to_request();
        let res: Vec<AreaSearchResult> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        assert!(res[0].upcoming_events.is_empty());
        Ok(())
    }

    #[test]
    async fn search_without_lat_lon_returns_empty_upcoming_events() -> Result<()> {
        let pool = pool();
        db::main::area::queries::insert(phuket_area_tags("Phuket"), &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get().uri("/").to_request();
        let res: Vec<AreaSearchResult> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        assert!(res[0].upcoming_events.is_empty());
        Ok(())
    }

    #[test]
    async fn get_by_id_returns_area() -> Result<()> {
        let pool = pool();
        let mut tags = Area::mock_tags();
        tags.insert("name".into(), json!("Phuket"));
        tags.insert("type".into(), json!("country"));
        tags.insert(
            "description".into(),
            json!("A beautiful island in Thailand"),
        );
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
        let area = db::main::area::queries::insert(tags, &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/areas").service(super::get_by_id)),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/areas/{}", area.id))
            .to_request();
        let res: GetByIdRes = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.name, "Phuket");
        assert_eq!(res.description, "A beautiful island in Thailand");
        Ok(())
    }

    #[test]
    async fn get_by_id_returns_verified_at() -> Result<()> {
        let pool = pool();
        let mut tags = Area::mock_tags();
        tags.insert("name".into(), json!("Phuket"));
        tags.insert("type".into(), json!("country"));
        tags.insert("verified:date".into(), json!("2026-01-06"));
        let area = db::main::area::queries::insert(tags, &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/areas").service(super::get_by_id)),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/areas/{}", area.id))
            .to_request();
        let res: GetByIdRes = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.verified_at.as_deref(), Some("2026-01-06"));
        Ok(())
    }

    #[test]
    async fn get_by_id_localizes_name_and_description() -> Result<()> {
        let pool = pool();
        let mut tags = Area::mock_tags();
        tags.insert("name".into(), json!("Phuket"));
        tags.insert("name:en".into(), json!("Phuket EN"));
        tags.insert("name:ru".into(), json!("Пхукет"));
        tags.insert("type".into(), json!("country"));
        tags.insert("description".into(), json!("A beautiful island"));
        tags.insert("description:en".into(), json!("English description"));
        tags.insert("description:ru".into(), json!("Красивый остров"));
        let area = db::main::area::queries::insert(tags, &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/areas").service(super::get_by_id)),
        )
        .await;

        let req = TestRequest::get()
            .uri(&format!("/areas/{}?lang=ru", area.id))
            .to_request();
        let res: GetByIdRes = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.name, "Пхукет");
        assert_eq!(res.description, "Красивый остров");

        let req = TestRequest::get()
            .uri(&format!("/areas/{}?lang=fr", area.id))
            .to_request();
        let res: GetByIdRes = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.name, "Phuket EN");
        assert_eq!(res.description, "English description");

        let req = TestRequest::get()
            .uri(&format!("/areas/{}", area.id))
            .to_request();
        let res: GetByIdRes = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.name, "Phuket");
        assert_eq!(res.description, "A beautiful island");
        Ok(())
    }

    #[test]
    async fn get_by_id_falls_back_to_base_tag() -> Result<()> {
        let pool = pool();
        let mut tags = Area::mock_tags();
        tags.insert("name".into(), json!("Phuket"));
        tags.insert("type".into(), json!("country"));
        tags.insert("description".into(), json!("A beautiful island"));
        let area = db::main::area::queries::insert(tags, &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/areas").service(super::get_by_id)),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/areas/{}?lang=ru", area.id))
            .to_request();
        let res: GetByIdRes = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.name, "Phuket");
        assert_eq!(res.description, "A beautiful island");
        Ok(())
    }

    #[test]
    async fn get_by_id_returns_current_maintainers() -> Result<()> {
        use crate::db::main::user::schema::Role;

        let pool = pool();
        let mut tags = Area::mock_tags();
        tags.insert("name".into(), json!("Phuket"));
        tags.insert("type".into(), json!("country"));
        let area = db::main::area::queries::insert(tags, &pool).await?;

        let admin = db::main::user::queries::insert("admin_in_area", "", &pool).await?;
        db::main::user::queries::set_roles(admin.id, &[Role::Admin], &pool).await?;
        db::main::user::queries::set_geofence(admin.id, &[area.id], &pool).await?;

        let admin_elsewhere = db::main::user::queries::insert("admin_elsewhere", "", &pool).await?;
        db::main::user::queries::set_roles(admin_elsewhere.id, &[Role::Admin], &pool).await?;
        db::main::user::queries::set_geofence(admin_elsewhere.id, &[area.id + 11], &pool).await?;

        let event_manager =
            db::main::user::queries::insert("event_manager_in_area", "", &pool).await?;
        db::main::user::queries::set_roles(event_manager.id, &[Role::EventManager], &pool).await?;
        db::main::user::queries::set_geofence(event_manager.id, &[area.id], &pool).await?;

        let area_manager =
            db::main::user::queries::insert("area_manager_in_area", "", &pool).await?;
        db::main::user::queries::set_roles(area_manager.id, &[Role::AreaManager], &pool).await?;
        db::main::user::queries::set_geofence(area_manager.id, &[area.id], &pool).await?;

        let non_maintainer = db::main::user::queries::insert("non_maintainer", "", &pool).await?;
        db::main::user::queries::set_roles(non_maintainer.id, &[Role::User], &pool).await?;
        db::main::user::queries::set_geofence(non_maintainer.id, &[area.id], &pool).await?;

        let deleted_admin = db::main::user::queries::insert("deleted_admin", "", &pool).await?;
        db::main::user::queries::set_roles(deleted_admin.id, &[Role::Admin], &pool).await?;
        db::main::user::queries::set_geofence(deleted_admin.id, &[area.id], &pool).await?;
        db::main::user::queries::set_deleted_at(
            deleted_admin.id,
            Some(OffsetDateTime::now_utc()),
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/areas").service(super::get_by_id)),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/areas/{}", area.id))
            .to_request();
        let res: GetByIdRes = test::call_and_read_body_json(&app, req).await;

        assert_eq!(res.maintainers.len(), 3);
        let names: Vec<&str> = res
            .maintainers
            .iter()
            .map(|user| user.name.as_str())
            .collect();
        assert_eq!(
            names,
            vec![
                "admin_in_area",
                "area_manager_in_area",
                "event_manager_in_area"
            ]
        );
        Ok(())
    }

    #[test]
    async fn top_editors_for_unknown_area_returns_404() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .service(super::get_by_id_top_editors),
        )
        .await;
        let req = TestRequest::get().uri("/9999/top-editors").to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 404);
        Ok(())
    }

    #[test]
    async fn top_editors_for_area_scopes_to_area_elements() -> Result<()> {
        use crate::service::osm::EditingApiUser;
        use crate::service::overpass::OverpassElement;

        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        let user = db::main::osm_user::queries::insert(1, EditingApiUser::mock(), &pool).await?;
        let other_user =
            db::main::osm_user::queries::insert(2, EditingApiUser::mock(), &pool).await?;

        let element_in_area =
            db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let element_outside =
            db::main::element::queries::insert(OverpassElement::mock(2), &pool).await?;

        db::main::area_element::queries::insert(area.id, element_in_area.id, &pool).await?;

        // 2 in-area edits by `user`
        db::main::element_event::queries::insert(user.id, element_in_area.id, "update", &pool)
            .await?;
        db::main::element_event::queries::insert(user.id, element_in_area.id, "update", &pool)
            .await?;
        // 1 in-area edit by `other_user`
        db::main::element_event::queries::insert(
            other_user.id,
            element_in_area.id,
            "create",
            &pool,
        )
        .await?;
        // 1 out-of-area edit by `user` — must be excluded.
        db::main::element_event::queries::insert(user.id, element_outside.id, "update", &pool)
            .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_id_top_editors),
        )
        .await;

        let req = TestRequest::get()
            .uri(&format!("/{}/top-editors", area.id))
            .to_request();
        let res: Vec<TopEditor> = test::call_and_read_body_json(&app, req).await;

        assert_eq!(2, res.len());
        // user (id=1) leads with 2 in-area edits; other_user with 1.
        assert_eq!(user.id, res[0].id);
        assert_eq!(2, res[0].total_edits);
        assert_eq!(2, res[0].places_updated);
        assert_eq!(0, res[0].places_created);
        assert_eq!(other_user.id, res[1].id);
        assert_eq!(1, res[1].total_edits);
        assert_eq!(1, res[1].places_created);
        Ok(())
    }

    #[test]
    async fn top_editors_for_area_respects_limit() -> Result<()> {
        use crate::service::osm::EditingApiUser;
        use crate::service::overpass::OverpassElement;

        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        let element = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        db::main::area_element::queries::insert(area.id, element.id, &pool).await?;

        for uid in 1..=3 {
            let u = db::main::osm_user::queries::insert(uid, EditingApiUser::mock(), &pool).await?;
            db::main::element_event::queries::insert(u.id, element.id, "update", &pool).await?;
        }

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_id_top_editors),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{}/top-editors?limit=2", area.id))
            .to_request();
        let res: Vec<TopEditor> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(2, res.len());
        Ok(())
    }

    #[test]
    async fn image_returns_404_for_unknown_area() -> Result<()> {
        let image_pool = crate::db::image::test::pool();
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .app_data(Data::new(image_pool))
                .service(scope("/areas").service(super::get_by_id_image)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/areas/9999/image?type=square")
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 404);
        Ok(())
    }

    #[test]
    async fn image_returns_404_when_no_cached_image() -> Result<()> {
        let main_pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &main_pool).await?;
        let image_pool = crate::db::image::test::pool();
        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/areas").service(super::get_by_id_image)),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/areas/{}/image?type=square", area.id))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 404);
        Ok(())
    }

    #[test]
    async fn image_returns_cached_png_with_correct_content_type() -> Result<()> {
        let main_pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &main_pool).await?;
        let image_pool = crate::db::image::test::pool();
        let png_bytes: Vec<u8> = vec![
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52,
        ];
        db::image::area::queries::insert(
            area.id,
            "square",
            png_bytes.clone(),
            1,
            1,
            png_bytes.len() as i64,
            &image_pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/areas").service(super::get_by_id_image)),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/areas/{}/image?type=square", area.id))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 200);
        assert_eq!(
            res.headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok()),
            Some("image/png")
        );
        let body = test::read_body(res).await.to_vec();
        assert_eq!(body, png_bytes);
        Ok(())
    }

    #[test]
    async fn image_returns_cached_svg_with_correct_content_type() -> Result<()> {
        let main_pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &main_pool).await?;
        let image_pool = crate::db::image::test::pool();
        let svg_bytes = br#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"></svg>"#;
        db::image::area::queries::insert(
            area.id,
            "square",
            svg_bytes.to_vec(),
            32,
            32,
            svg_bytes.len() as i64,
            &image_pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/areas").service(super::get_by_id_image)),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/areas/{}/image?type=square", area.id))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 200);
        assert_eq!(
            res.headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok()),
            Some("image/svg+xml")
        );
        Ok(())
    }

    #[test]
    async fn image_selects_by_requested_type() -> Result<()> {
        let main_pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &main_pool).await?;
        let image_pool = crate::db::image::test::pool();
        let square_bytes: Vec<u8> = vec![1, 2, 3, 4];
        let wide_bytes: Vec<u8> = vec![5, 6, 7, 8, 9, 10];
        db::image::area::queries::insert(
            area.id,
            "square",
            square_bytes.clone(),
            32,
            32,
            square_bytes.len() as i64,
            &image_pool,
        )
        .await?;
        db::image::area::queries::insert(
            area.id,
            "wide",
            wide_bytes.clone(),
            256,
            64,
            wide_bytes.len() as i64,
            &image_pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/areas").service(super::get_by_id_image)),
        )
        .await;

        let req = TestRequest::get()
            .uri(&format!("/areas/{}/image?type=square", area.id))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 200);
        assert_eq!(test::read_body(res).await.to_vec(), square_bytes);

        let req = TestRequest::get()
            .uri(&format!("/areas/{}/image?type=wide", area.id))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 200);
        assert_eq!(test::read_body(res).await.to_vec(), wide_bytes);

        Ok(())
    }

    fn encode_png(width: u32, height: u32) -> Vec<u8> {
        use image::{ImageBuffer, Rgb};
        let img: ImageBuffer<Rgb<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(width, height, Rgb([255, 0, 0]));
        let mut out: Vec<u8> = Vec::new();
        let encoder = image::codecs::png::PngEncoder::new(&mut out);
        img.write_with_encoder(encoder).unwrap();
        out
    }

    async fn make_image(
        main_pool: &crate::db::main::MainPool,
        image_pool: &crate::db::image::ImagePool,
        width: i64,
        height: i64,
        bytes: Vec<u8>,
    ) -> crate::Result<crate::db::main::area::schema::Area> {
        let area = db::main::area::queries::insert(Area::mock_tags(), main_pool).await?;
        db::image::area::queries::insert(area.id, "square", bytes, width, height, 0, image_pool)
            .await?;
        Ok(area)
    }

    #[test]
    async fn image_resize_returns_smaller_png_when_requested_lower() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let src_bytes = encode_png(100, 100);
        let area = make_image(&main_pool, &image_pool, 100, 100, src_bytes.clone()).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/areas").service(super::get_by_id_image)),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/areas/{}/image?type=square&w=50&h=50", area.id))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 200);
        assert_eq!(
            res.headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok()),
            Some("image/png")
        );
        let body = test::read_body(res).await.to_vec();
        assert_ne!(body, src_bytes, "resized image should differ from source");
        let decoded = image::load_from_memory(&body).unwrap();
        assert_eq!(decoded.width(), 50);
        assert_eq!(decoded.height(), 50);
        Ok(())
    }

    #[test]
    async fn image_resize_returns_original_when_requested_larger() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let src_bytes = encode_png(100, 100);
        let area = make_image(&main_pool, &image_pool, 100, 100, src_bytes.clone()).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/areas").service(super::get_by_id_image)),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/areas/{}/image?type=square&w=400&h=400", area.id))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 200);
        let body = test::read_body(res).await.to_vec();
        assert_eq!(body, src_bytes, "must not upsize — return original bytes");
        let decoded = image::load_from_memory(&body).unwrap();
        assert_eq!(decoded.width(), 100);
        assert_eq!(decoded.height(), 100);
        Ok(())
    }

    #[test]
    async fn image_resize_keeps_aspect_ratio_with_only_width() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let src_bytes = encode_png(200, 100);
        let area = make_image(&main_pool, &image_pool, 200, 100, src_bytes).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/areas").service(super::get_by_id_image)),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/areas/{}/image?type=square&w=100", area.id))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 200);
        let body = test::read_body(res).await.to_vec();
        let decoded = image::load_from_memory(&body).unwrap();
        assert_eq!(decoded.width(), 100);
        assert_eq!(decoded.height(), 50);
        Ok(())
    }

    #[test]
    async fn image_resize_fits_into_box_when_both_dims_provided() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let src_bytes = encode_png(200, 100);
        let area = make_image(&main_pool, &image_pool, 200, 100, src_bytes).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/areas").service(super::get_by_id_image)),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/areas/{}/image?type=square&w=100&h=100", area.id))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 200);
        let body = test::read_body(res).await.to_vec();
        let decoded = image::load_from_memory(&body).unwrap();
        assert!(
            decoded.width() <= 100 && decoded.height() <= 100,
            "result must fit within the requested box"
        );
        assert_eq!(decoded.width(), 100);
        assert_eq!(decoded.height(), 50);
        Ok(())
    }

    #[test]
    async fn image_resize_skips_svg() -> Result<()> {
        let main_pool = pool();
        let image_pool = crate::db::image::test::pool();
        let svg_bytes =
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200"></svg>"#.to_vec();
        let area = make_image(&main_pool, &image_pool, 200, 200, svg_bytes.clone()).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(main_pool))
                .app_data(Data::new(image_pool))
                .service(scope("/areas").service(super::get_by_id_image)),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/areas/{}/image?type=square&w=50&h=50", area.id))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 200);
        assert_eq!(
            res.headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok()),
            Some("image/svg+xml")
        );
        assert_eq!(test::read_body(res).await.to_vec(), svg_bytes);
        Ok(())
    }

    #[test]
    async fn image_resize_rejects_zero_w() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .app_data(Data::new(crate::db::image::test::pool()))
                .service(scope("/areas").service(super::get_by_id_image)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/areas/1/image?type=square&w=0")
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 400);
        Ok(())
    }

    #[test]
    async fn image_resize_rejects_zero_h() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .app_data(Data::new(crate::db::image::test::pool()))
                .service(scope("/areas").service(super::get_by_id_image)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/areas/1/image?type=square&h=0")
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 400);
        Ok(())
    }

    fn delta_keys(value: &serde_json::Value) -> Vec<String> {
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort_unstable();
        keys
    }

    #[test]
    async fn search_mode_keeps_legacy_response_shape() -> Result<()> {
        let pool = pool();
        db::main::area::queries::insert(phuket_area_tags("Phuket"), &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get().uri("/?lat=7.9&lon=98.3").to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        let obj = res[0].as_object().unwrap();
        assert!(obj.contains_key("upcoming_events"));
        assert!(obj.contains_key("website_url"));
        assert!(!obj.contains_key("updated_at"));
        Ok(())
    }

    #[test]
    async fn search_mode_accepts_type_only() -> Result<()> {
        let pool = pool();
        db::main::area::queries::insert(phuket_area_tags("Phuket"), &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get().uri("/?type=country").to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        assert!(res[0].as_object().unwrap().contains_key("upcoming_events"));
        Ok(())
    }

    #[test]
    async fn sync_conflicting_search_and_sync_params_returns_400() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .service(scope("/").service(super::get)),
        )
        .await;
        for uri in [
            "/?lat=1&lon=2&fields=id",
            "/?type=community&fields=id",
            "/?lon=0&limit=1",
            "/?lat=1&include_deleted=true",
        ] {
            let req = TestRequest::get().uri(uri).to_request();
            let res = test::call_service(&app, req).await;
            assert_eq!(res.status(), 400, "expected 400 for {uri}");
        }
        Ok(())
    }

    #[test]
    async fn sync_returns_only_requested_fields() -> Result<()> {
        let pool = pool();
        db::main::area::queries::insert(phuket_area_tags("Phuket"), &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?fields=id,name,updated_at&updated_since=1970-01-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        assert_eq!(delta_keys(&res[0]), vec!["id", "name", "updated_at"]);
        assert_eq!(res[0]["name"], "Phuket");
        Ok(())
    }

    #[test]
    async fn sync_without_fields_returns_only_id() -> Result<()> {
        let pool = pool();
        db::main::area::queries::insert(phuket_area_tags("Phuket"), &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?updated_since=1970-01-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        assert_eq!(delta_keys(&res[0]), vec!["id"]);
        Ok(())
    }

    #[test]
    async fn sync_ignores_unknown_fields() -> Result<()> {
        let pool = pool();
        db::main::area::queries::insert(phuket_area_tags("Phuket"), &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?fields=id,bogus&updated_since=1970-01-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(delta_keys(&res[0]), vec!["id"]);
        Ok(())
    }

    #[test]
    async fn sync_fields_without_updated_since_is_full_snapshot() -> Result<()> {
        let pool = pool();
        db::main::area::queries::insert(phuket_area_tags("Phuket"), &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get().uri("/?fields=id,name").to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        assert_eq!(delta_keys(&res[0]), vec!["id", "name"]);
        Ok(())
    }

    #[test]
    async fn sync_respects_updated_since() -> Result<()> {
        let pool = pool();
        let old = db::main::area::queries::insert(phuket_area_tags("Old"), &pool).await?;
        db::main::area::queries::set_updated_at(old.id, datetime!(2020-01-01 0:00 UTC), &pool)
            .await?;
        let new = db::main::area::queries::insert(phuket_area_tags("New"), &pool).await?;
        db::main::area::queries::set_updated_at(new.id, datetime!(2021-01-01 0:00 UTC), &pool)
            .await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?fields=id&updated_since=2020-06-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        assert_eq!(res[0]["id"], new.id);
        Ok(())
    }

    #[test]
    async fn sync_excludes_deleted_by_default() -> Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(phuket_area_tags("Gone"), &pool).await?;
        db::main::area::queries::set_deleted_at(
            area.id,
            Some(datetime!(2021-01-01 0:00 UTC)),
            &pool,
        )
        .await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?fields=id&updated_since=1970-01-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert!(res.is_empty());
        Ok(())
    }

    #[test]
    async fn sync_includes_tombstones_when_requested() -> Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(phuket_area_tags("Gone"), &pool).await?;
        db::main::area::queries::set_deleted_at(
            area.id,
            Some(datetime!(2021-01-01 0:00 UTC)),
            &pool,
        )
        .await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?fields=id,deleted_at&include_deleted=true&updated_since=1970-01-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        assert!(res[0].as_object().unwrap().contains_key("deleted_at"));
        Ok(())
    }

    #[test]
    async fn sync_deleted_at_field_enables_tombstones() -> Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(phuket_area_tags("Gone"), &pool).await?;
        db::main::area::queries::set_deleted_at(
            area.id,
            Some(datetime!(2021-01-01 0:00 UTC)),
            &pool,
        )
        .await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?fields=id,deleted_at&updated_since=1970-01-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res.len(), 1);
        assert!(res[0].as_object().unwrap().contains_key("deleted_at"));
        Ok(())
    }

    #[test]
    async fn sync_bbox_present_when_set() -> Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(phuket_area_tags("Phuket"), &pool).await?;
        db::main::area::queries::set_bbox(area.id, 1.0, 2.0, 3.0, 4.0, &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?fields=id,bbox&updated_since=1970-01-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res[0]["bbox"], json!([1.0, 2.0, 3.0, 4.0]));
        Ok(())
    }

    #[test]
    async fn sync_bbox_omitted_when_world() -> Result<()> {
        let pool = pool();
        db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?fields=id,bbox&updated_since=1970-01-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(delta_keys(&res[0]), vec!["id"]);
        Ok(())
    }

    #[test]
    async fn sync_geo_json_present_when_requested() -> Result<()> {
        let pool = pool();
        db::main::area::queries::insert(phuket_area_tags("Phuket"), &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?fields=id,geo_json&updated_since=1970-01-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(delta_keys(&res[0]), vec!["geo_json", "id"]);
        assert_eq!(res[0]["geo_json"], phuket_polygon());
        Ok(())
    }

    #[test]
    async fn sync_geo_json_omitted_unless_requested() -> Result<()> {
        let pool = pool();
        db::main::area::queries::insert(phuket_area_tags("Phuket"), &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?fields=id,name,bbox&updated_since=1970-01-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert!(!res[0].as_object().unwrap().contains_key("geo_json"));
        Ok(())
    }

    #[test]
    async fn sync_verified_at_present_when_set() -> Result<()> {
        let pool = pool();
        let mut tags = phuket_area_tags("Phuket");
        tags.insert("verified:date".into(), json!("2026-01-06"));
        db::main::area::queries::insert(tags, &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?fields=id,verified_at&updated_since=1970-01-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(delta_keys(&res[0]), vec!["id", "verified_at"]);
        assert_eq!(res[0]["verified_at"], "2026-01-06");
        Ok(())
    }

    #[test]
    async fn sync_verified_at_omitted_when_absent() -> Result<()> {
        let pool = pool();
        db::main::area::queries::insert(phuket_area_tags("Phuket"), &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?fields=id,verified_at&updated_since=1970-01-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(delta_keys(&res[0]), vec!["id"]);
        Ok(())
    }

    #[test]
    async fn sync_localizes_name() -> Result<()> {
        let pool = pool();
        let mut tags = Area::mock_tags();
        tags.insert("name".into(), json!("Phuket"));
        tags.insert("name:ru".into(), json!("Пхукет"));
        tags.insert("type".into(), json!("country"));
        db::main::area::queries::insert(tags, &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?fields=id,name&lang=ru&updated_since=1970-01-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res[0]["name"], "Пхукет");
        Ok(())
    }

    #[test]
    async fn sync_localized_name_and_description_collect_two_letter_tags() -> Result<()> {
        let pool = pool();
        let mut tags = Area::mock_tags();
        tags.insert("name".into(), json!("Phuket"));
        tags.insert("name:en".into(), json!("Phuket EN"));
        tags.insert("name:ru".into(), json!("Пхукет"));
        // Three-letter and empty suffix tags are not localized entries and must
        // not leak into the map.
        tags.insert("name:deu".into(), json!("Phuket DEU"));
        tags.insert("name:".into(), json!("Phuket XX"));
        tags.insert("type".into(), json!("country"));
        tags.insert("description".into(), json!("A beautiful island"));
        tags.insert("description:ru".into(), json!("Красивый остров"));
        db::main::area::queries::insert(tags, &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?fields=id,localized_name,localized_description&updated_since=1970-01-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(
            res[0]["localized_name"],
            json!({"en": "Phuket EN", "ru": "Пхукет"})
        );
        assert_eq!(
            res[0]["localized_description"],
            json!({"ru": "Красивый остров"})
        );
        Ok(())
    }

    #[test]
    async fn sync_localized_fields_omitted_when_requested_but_absent() -> Result<()> {
        let pool = pool();
        db::main::area::queries::insert(phuket_area_tags("Phuket"), &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?fields=id,localized_name,localized_description&updated_since=1970-01-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        assert_eq!(delta_keys(&res[0]), vec!["id"]);
        Ok(())
    }

    #[test]
    async fn sync_omits_localized_fields_unless_requested() -> Result<()> {
        let pool = pool();
        let mut tags = phuket_area_tags("Phuket");
        tags.insert("name:ru".into(), json!("Пхукет"));
        tags.insert("description:ru".into(), json!("Красивый остров"));
        db::main::area::queries::insert(tags, &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/").service(super::get)),
        )
        .await;
        let req = TestRequest::get()
            .uri("/?fields=id,name,description&updated_since=1970-01-01T00:00:00Z")
            .to_request();
        let res: Vec<serde_json::Value> = test::call_and_read_body_json(&app, req).await;
        let obj = res[0].as_object().unwrap();
        assert!(!obj.contains_key("localized_name"));
        assert!(!obj.contains_key("localized_description"));
        Ok(())
    }

    async fn seed_user_token(
        pool: &crate::db::main::MainPool,
        roles: Vec<Role>,
        geofence: Vec<i64>,
    ) -> Result<String> {
        let user = db::main::user::queries::insert("tester", "", pool).await?;
        if !geofence.is_empty() {
            db::main::user::queries::set_geofence(user.id, &geofence, pool).await?;
        }
        let secret = "test-secret".to_string();
        db::main::access_token::queries::insert(
            user.id,
            String::new(),
            secret.clone(),
            roles,
            pool,
        )
        .await?;
        Ok(secret)
    }

    fn post_area_payload(alias: &str) -> serde_json::Value {
        json!({
            "name": "Grand Paris",
            "type": "community",
            "url_alias": alias,
            "geo_json": phuket_polygon(),
            "description": "Greater Paris",
            "contact": {
                "telegram": "https://t.me/grandparis",
                "website": "https://grandparis.example",
                "line": "https://line.me/R/ti/p/@grandparis",
                "foo": "bar"
            }
        })
    }

    async fn call_post(
        pool: &crate::db::main::MainPool,
        secret: Option<&str>,
        payload: &serde_json::Value,
    ) -> actix_web::dev::ServiceResponse {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool.clone()))
                .service(scope("/areas").service(super::post)),
        )
        .await;
        let mut request = TestRequest::post()
            .uri("/areas")
            .insert_header(header::ContentType::json())
            .set_payload(payload.to_string());
        if let Some(secret) = secret {
            request = request.insert_header((header::AUTHORIZATION, format!("Bearer {secret}")));
        }
        test::call_service(&app, request.to_request()).await
    }

    #[test]
    async fn post_requires_auth() -> Result<()> {
        let res = call_post(&pool(), None, &post_area_payload("grand-paris")).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        Ok(())
    }

    #[test]
    async fn post_forbidden_for_regular_user() -> Result<()> {
        let pool = pool();
        let secret = seed_user_token(&pool, vec![Role::User], vec![]).await?;
        let res = call_post(&pool, Some(&secret), &post_area_payload("grand-paris")).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        Ok(())
    }

    #[test]
    async fn post_forbidden_for_area_manager_with_geofence() -> Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(phuket_area_tags("Phuket"), &pool).await?;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![area.id]).await?;
        let res = call_post(&pool, Some(&secret), &post_area_payload("grand-paris")).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        Ok(())
    }

    #[test]
    async fn post_creates_area_with_whitelisted_fields() -> Result<()> {
        let pool = pool();
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let res = call_post(&pool, Some(&secret), &post_area_payload("grand-paris")).await;
        assert_eq!(res.status(), StatusCode::OK);
        let body: GetByIdRes = test::read_body_json(res).await;
        assert_eq!(body.name, "Grand Paris");
        assert_eq!(body.r#type, "community");
        assert_eq!(body.url_alias, "grand-paris");
        assert_eq!(body.description, "Greater Paris");
        assert_eq!(body.icon, None);
        assert_eq!(body.icon_wide, None);
        assert_eq!(body.website_url, "https://btcmap.org/community/grand-paris");

        let stored = db::main::area::queries::select_by_alias("grand-paris", &pool).await?;
        assert_eq!(stored.tags["name"], json!("Grand Paris"));
        assert_eq!(stored.tags["type"], json!("community"));
        assert_eq!(stored.tags["url_alias"], json!("grand-paris"));
        assert_eq!(stored.tags["description"], json!("Greater Paris"));
        assert_eq!(
            stored.tags["contact:telegram"],
            json!("https://t.me/grandparis")
        );
        assert_eq!(
            stored.tags["contact:website"],
            json!("https://grandparis.example")
        );
        assert_eq!(
            stored.tags["contact:line"],
            json!("https://line.me/R/ti/p/@grandparis")
        );
        assert!(
            !stored.tags.contains_key("contact:foo"),
            "non-whitelisted contact channel must be dropped"
        );
        Ok(())
    }

    #[test]
    async fn post_ignores_unknown_body_fields() -> Result<()> {
        let pool = pool();
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let mut payload = post_area_payload("grand-paris");
        payload["tags"] = json!({"name": "hacked", "verified:date": "2099-01-01"});
        payload["bbox_west"] = json!(-1.0);
        let res = call_post(&pool, Some(&secret), &payload).await;
        assert_eq!(res.status(), StatusCode::OK);

        let stored = db::main::area::queries::select_by_alias("grand-paris", &pool).await?;
        assert_eq!(stored.tags["name"], json!("Grand Paris"));
        assert!(!stored.tags.contains_key("verified:date"));
        assert_ne!(stored.bbox_west, -1.0);
        Ok(())
    }

    #[test]
    async fn post_rejects_empty_name() -> Result<()> {
        let pool = pool();
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let mut payload = post_area_payload("grand-paris");
        payload["name"] = json!("   ");
        let res = call_post(&pool, Some(&secret), &payload).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[test]
    async fn post_rejects_empty_type() -> Result<()> {
        let pool = pool();
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let mut payload = post_area_payload("grand-paris");
        payload["type"] = json!("");
        let res = call_post(&pool, Some(&secret), &payload).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[test]
    async fn post_rejects_empty_url_alias() -> Result<()> {
        let pool = pool();
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let mut payload = post_area_payload("   ");
        payload["url_alias"] = json!("");
        let res = call_post(&pool, Some(&secret), &payload).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[test]
    async fn post_rejects_too_long_url_alias() -> Result<()> {
        let pool = pool();
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let mut payload = post_area_payload("grand-paris");
        payload["url_alias"] = json!("a".repeat(129));
        let res = call_post(&pool, Some(&secret), &payload).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[test]
    async fn post_rejects_control_chars_in_url_alias() -> Result<()> {
        let pool = pool();
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let mut payload = post_area_payload("grand-paris");
        payload["url_alias"] = json!("grand\nparis");
        let res = call_post(&pool, Some(&secret), &payload).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[test]
    async fn post_rejects_invalid_geo_json() -> Result<()> {
        let pool = pool();
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let mut payload = post_area_payload("grand-paris");
        payload["geo_json"] = json!("not geojson");
        let res = call_post(&pool, Some(&secret), &payload).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[test]
    async fn post_rejects_non_string_contact() -> Result<()> {
        let pool = pool();
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let mut payload = post_area_payload("grand-paris");
        payload["contact"] = json!({ "telegram": 123 });
        let res = call_post(&pool, Some(&secret), &payload).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[test]
    async fn post_ignores_null_and_blank_contact() -> Result<()> {
        let pool = pool();
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let mut payload = post_area_payload("grand-paris");
        payload["contact"] = json!({ "telegram": null, "website": "  " });
        let res = call_post(&pool, Some(&secret), &payload).await;
        assert_eq!(res.status(), StatusCode::OK);

        let stored = db::main::area::queries::select_by_alias("grand-paris", &pool).await?;
        assert!(!stored.tags.contains_key("contact:telegram"));
        assert!(!stored.tags.contains_key("contact:website"));
        Ok(())
    }

    #[test]
    async fn post_stores_verified_at() -> Result<()> {
        let pool = pool();
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let mut payload = post_area_payload("grand-paris");
        payload["verified_at"] = json!("2026-01-06");
        let res = call_post(&pool, Some(&secret), &payload).await;
        assert_eq!(res.status(), StatusCode::OK);

        let body: GetByIdRes = test::read_body_json(res).await;
        assert_eq!(body.verified_at.as_deref(), Some("2026-01-06"));

        let stored = db::main::area::queries::select_by_alias("grand-paris", &pool).await?;
        assert_eq!(stored.tags["verified:date"], json!("2026-01-06"));
        Ok(())
    }

    #[test]
    async fn post_rejects_invalid_verified_at() -> Result<()> {
        let pool = pool();
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let mut payload = post_area_payload("grand-paris");
        payload["verified_at"] = json!("06/01/2026");
        let res = call_post(&pool, Some(&secret), &payload).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[test]
    async fn post_ignores_blank_verified_at() -> Result<()> {
        let pool = pool();
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let mut payload = post_area_payload("grand-paris");
        payload["verified_at"] = json!("   ");
        let res = call_post(&pool, Some(&secret), &payload).await;
        assert_eq!(res.status(), StatusCode::OK);

        let stored = db::main::area::queries::select_by_alias("grand-paris", &pool).await?;
        assert!(!stored.tags.contains_key("verified:date"));
        Ok(())
    }

    #[test]
    async fn post_rejects_duplicate_url_alias() -> Result<()> {
        let pool = pool();
        let mut tags = phuket_area_tags("Taken");
        tags.insert("url_alias".into(), json!("grand-paris"));
        db::main::area::queries::insert(tags, &pool).await?;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let res = call_post(&pool, Some(&secret), &post_area_payload("grand-paris")).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[test]
    async fn post_follows_token_roles_over_user_roles() -> Result<()> {
        // A token with a non-empty role list is authoritative: it narrows or
        // changes the user's effective roles, exactly like the RPC layer.
        let pool = pool();

        // User is an area manager but the token is scoped down to `user`.
        let scoped_down = db::main::user::queries::insert("scoped_down", "", &pool).await?;
        db::main::user::queries::set_roles(scoped_down.id, &[Role::AreaManager], &pool).await?;
        let down_secret = "down-secret".to_string();
        db::main::access_token::queries::insert(
            scoped_down.id,
            String::new(),
            down_secret.clone(),
            vec![Role::User],
            &pool,
        )
        .await?;

        // User is ordinary but the token carries the area-manager role.
        let scoped_up = db::main::user::queries::insert("scoped_up", "", &pool).await?;
        db::main::user::queries::set_roles(scoped_up.id, &[Role::User], &pool).await?;
        let up_secret = "up-secret".to_string();
        db::main::access_token::queries::insert(
            scoped_up.id,
            String::new(),
            up_secret.clone(),
            vec![Role::AreaManager],
            &pool,
        )
        .await?;

        let down = call_post(&pool, Some(&down_secret), &post_area_payload("scoped-down")).await;
        assert_eq!(
            down.status(),
            StatusCode::FORBIDDEN,
            "a down-scoped token must not inherit the user's area-manager role"
        );

        let up = call_post(&pool, Some(&up_secret), &post_area_payload("scoped-up")).await;
        assert_eq!(
            up.status(),
            StatusCode::OK,
            "a token with an elevated role grants privileges regardless of user roles"
        );
        Ok(())
    }

    async fn seed_area(pool: &crate::db::main::MainPool, alias: &str) -> Result<Area> {
        let mut tags = phuket_area_tags("Phuket");
        tags.insert("url_alias".into(), json!(alias));
        tags.insert("description".into(), json!("original description"));
        tags.insert("contact:telegram".into(), json!("https://t.me/original"));
        db::main::area::queries::insert(tags, pool).await
    }

    async fn call_patch(
        pool: &crate::db::main::MainPool,
        secret: Option<&str>,
        id: &str,
        payload: &serde_json::Value,
    ) -> actix_web::dev::ServiceResponse {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool.clone()))
                .service(scope("/areas").service(super::patch)),
        )
        .await;
        let mut request = TestRequest::patch()
            .uri(&format!("/areas/{id}"))
            .insert_header(header::ContentType::json())
            .set_payload(payload.to_string());
        if let Some(secret) = secret {
            request = request.insert_header((header::AUTHORIZATION, format!("Bearer {secret}")));
        }
        test::call_service(&app, request.to_request()).await
    }

    #[test]
    async fn patch_requires_auth() -> Result<()> {
        let res = call_patch(&pool(), None, "1", &json!({"name": "x"})).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        Ok(())
    }

    #[test]
    async fn patch_forbidden_for_regular_user() -> Result<()> {
        let pool = pool();
        let area = seed_area(&pool, "grand-paris").await?;
        let secret = seed_user_token(&pool, vec![Role::User], vec![]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({"name": "x"}),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        Ok(())
    }

    #[test]
    async fn patch_allows_area_manager_with_geofence_covering_area() -> Result<()> {
        // Unlike create, updating is allowed with a non-empty geofence as long
        // as the target area is inside it.
        let pool = pool();
        let area = seed_area(&pool, "grand-paris").await?;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![area.id]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({"name": "Grand Paris"}),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        Ok(())
    }

    #[test]
    async fn patch_forbidden_outside_geofence() -> Result<()> {
        let pool = pool();
        let target = seed_area(&pool, "grand-paris").await?;
        let other = seed_area(&pool, "other").await?;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![other.id]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &target.id.to_string(),
            &json!({"name": "x"}),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        Ok(())
    }

    #[test]
    async fn patch_updates_fields_and_leaves_the_rest() -> Result<()> {
        let pool = pool();
        let area = seed_area(&pool, "grand-paris").await?;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({
                "name": "Grand Paris",
                "type": "community",
                "description": "Updated",
                "contact": { "website": "https://grandparis.example" }
            }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);

        let stored = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert_eq!(stored.tags["name"], json!("Grand Paris"));
        assert_eq!(stored.tags["type"], json!("community"));
        assert_eq!(stored.tags["description"], json!("Updated"));
        assert_eq!(
            stored.tags["contact:website"],
            json!("https://grandparis.example")
        );
        // Untouched fields and the immutable alias survive.
        assert_eq!(
            stored.tags["contact:telegram"],
            json!("https://t.me/original")
        );
        assert_eq!(stored.alias(), "grand-paris");
        Ok(())
    }

    #[test]
    async fn patch_null_clears_optional_fields() -> Result<()> {
        let pool = pool();
        let area = seed_area(&pool, "grand-paris").await?;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({ "description": null, "contact": { "telegram": null } }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);

        let stored = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert!(!stored.tags.contains_key("description"));
        assert!(!stored.tags.contains_key("contact:telegram"));
        Ok(())
    }

    #[test]
    async fn patch_sets_verified_at() -> Result<()> {
        let pool = pool();
        let area = seed_area(&pool, "grand-paris").await?;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({ "verified_at": "2026-01-06" }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);

        let body: GetByIdRes = test::read_body_json(res).await;
        assert_eq!(body.verified_at.as_deref(), Some("2026-01-06"));

        let stored = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert_eq!(stored.tags["verified:date"], json!("2026-01-06"));
        Ok(())
    }

    #[test]
    async fn patch_null_clears_verified_at() -> Result<()> {
        let pool = pool();
        let area = seed_area(&pool, "grand-paris").await?;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({ "verified_at": "2026-01-06" }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);

        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({ "verified_at": null }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);

        let stored = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert!(!stored.tags.contains_key("verified:date"));
        Ok(())
    }

    #[test]
    async fn patch_rejects_invalid_verified_at() -> Result<()> {
        let pool = pool();
        let area = seed_area(&pool, "grand-paris").await?;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({ "verified_at": "2026/01/06" }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[test]
    async fn patch_blank_values_are_noop() -> Result<()> {
        let pool = pool();
        let area = seed_area(&pool, "grand-paris").await?;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({ "description": "   ", "contact": { "telegram": "  " } }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);

        let stored = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert_eq!(stored.tags["description"], json!("original description"));
        assert_eq!(
            stored.tags["contact:telegram"],
            json!("https://t.me/original")
        );
        Ok(())
    }

    #[test]
    async fn patch_ignores_url_alias_and_unknown_fields() -> Result<()> {
        let pool = pool();
        let area = seed_area(&pool, "grand-paris").await?;
        let original_bbox_west = area.bbox_west;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({
                "url_alias": "hacked",
                "tags": { "name": "hacked" },
                "bbox_west": -1.0,
                "icon:square": "https://evil.example/icon.svg"
            }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);

        let stored = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert_eq!(stored.alias(), "grand-paris");
        assert_eq!(stored.tags["name"], json!("Phuket"));
        assert_eq!(stored.bbox_west, original_bbox_west);
        assert!(!stored.tags.contains_key("icon:square"));
        Ok(())
    }

    #[test]
    async fn patch_rejects_empty_name() -> Result<()> {
        let pool = pool();
        let area = seed_area(&pool, "grand-paris").await?;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({ "name": "   " }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[test]
    async fn patch_rejects_invalid_geo_json() -> Result<()> {
        let pool = pool();
        let area = seed_area(&pool, "grand-paris").await?;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({ "geo_json": "not geojson" }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[test]
    async fn patch_rejects_null_geo_json() -> Result<()> {
        // `geo_json: null` must be distinguishable from an omitted field so the
        // request is rejected instead of silently ignored.
        let pool = pool();
        let area = seed_area(&pool, "grand-paris").await?;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({ "geo_json": null }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[test]
    async fn patch_rejects_non_string_contact() -> Result<()> {
        let pool = pool();
        let area = seed_area(&pool, "grand-paris").await?;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({ "contact": { "telegram": 123 } }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[test]
    async fn patch_rejects_non_string_description() -> Result<()> {
        let pool = pool();
        let area = seed_area(&pool, "grand-paris").await?;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({ "description": 123 }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        Ok(())
    }

    #[test]
    async fn patch_updates_geo_json_and_bbox() -> Result<()> {
        let pool = pool();
        let area = seed_area(&pool, "grand-paris").await?;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({
                "geo_json": {
                    "type": "Feature",
                    "properties": {},
                    "geometry": {
                        "type": "Polygon",
                        "coordinates": [[
                            [0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]
                        ]]
                    }
                }
            }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);

        let stored = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert_eq!(stored.bbox_west, 0.0);
        assert_eq!(stored.bbox_south, 0.0);
        assert_eq!(stored.bbox_east, 1.0);
        assert_eq!(stored.bbox_north, 1.0);
        Ok(())
    }

    #[test]
    async fn patch_forbidden_to_change_geo_json_with_geofence() -> Result<()> {
        // A geofence scopes a caller to a set of areas, so letting them redraw
        // the boundary would let them escape it. That applies even to an area
        // inside their own geofence.
        let pool = pool();
        let area = seed_area(&pool, "grand-paris").await?;
        let original_bbox_west = area.bbox_west;
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![area.id]).await?;
        let res = call_patch(
            &pool,
            Some(&secret),
            &area.id.to_string(),
            &json!({
                "geo_json": {
                    "type": "Feature",
                    "properties": {},
                    "geometry": {
                        "type": "Polygon",
                        "coordinates": [[
                            [0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]
                        ]]
                    }
                }
            }),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        let stored = db::main::area::queries::select_by_id(area.id, &pool).await?;
        assert_eq!(stored.bbox_west, original_bbox_west);
        Ok(())
    }

    #[test]
    async fn patch_unknown_area_returns_404() -> Result<()> {
        let pool = pool();
        let secret = seed_user_token(&pool, vec![Role::AreaManager], vec![]).await?;
        let res = call_patch(&pool, Some(&secret), "9999", &json!({"name": "x"})).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        Ok(())
    }
}
