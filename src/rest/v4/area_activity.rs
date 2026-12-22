use crate::db;
use crate::db::main::element::schema::Element;
use crate::db::main::element_comment::schema::ElementComment;
use crate::db::main::invoice::schema::Invoice;
use crate::db::main::invoice::schema::InvoiceStatus;
use crate::db::main::invoice::schema::InvoicedService;
use crate::db::main::osm_element_history::blocking_queries::ActivityHistoryRow;
use crate::db::main::osm_element_history::blocking_queries::HistorySnapshot;
use crate::db::main::osm_element_history::schema::OsmElementHistory;
use crate::db::main::MainPool;
use crate::rest::error::RestApiError;
use crate::rest::error::RestResult as Res;
use crate::Error;
use actix_web::get;
use actix_web::web::Data;
use actix_web::web::Json;
use actix_web::web::Path;
use actix_web::web::Query;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};
use time::format_description::well_known::Rfc3339;
use time::Duration;
use time::OffsetDateTime;

const DEFAULT_DAYS: i64 = 30;
const MAX_DAYS: i64 = 3650;
const DEFAULT_LIMIT: i64 = 100;
const MAX_LIMIT: i64 = 1000;

#[derive(Deserialize)]
pub(crate) struct GetActivityHistoryArgs {
    pub(crate) days: Option<i64>,
    pub(crate) limit: Option<i64>,
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct AreaActivityChange {
    #[serde(rename = "type")]
    pub r#type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub old_value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub new_value: Option<String>,
    pub description: String,
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct AreaActivityItem {
    #[ts(type = "number")]
    pub place_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub place_name: Option<String>,
    pub osm_type: String,
    #[ts(type = "number")]
    pub osm_id: i64,
    #[ts(type = "number")]
    pub version: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub changeset_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub user_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub osm_user_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub osm_user_name: Option<String>,
    pub osm_url: String,
    pub summary: String,
    pub changes: Vec<AreaActivityChange>,
    #[serde(with = "time::serde::rfc3339", rename = "date")]
    #[ts(type = "string")]
    pub edited_at: OffsetDateTime,
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct CommentActivityItem {
    #[ts(type = "number")]
    pub place_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub place_name: Option<String>,
    #[ts(type = "number")]
    pub comment_id: i64,
    pub comment: String,
    pub anonymous: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub user_id: Option<i64>,
    #[serde(with = "time::serde::rfc3339", rename = "date")]
    #[ts(type = "string")]
    pub created_at: OffsetDateTime,
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct BoostActivityItem {
    #[ts(type = "number")]
    pub place_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub place_name: Option<String>,
    #[ts(type = "number")]
    pub duration_days: i64,
    #[serde(with = "time::serde::rfc3339", rename = "date")]
    #[ts(type = "string")]
    pub created_at: OffsetDateTime,
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ActivityHistoryItem {
    Osm(AreaActivityItem),
    Comment(CommentActivityItem),
    Boost(BoostActivityItem),
}

impl ActivityHistoryItem {
    pub(crate) fn date(&self) -> OffsetDateTime {
        match self {
            Self::Osm(item) => item.edited_at,
            Self::Comment(item) => item.created_at,
            Self::Boost(item) => item.created_at,
        }
    }
}

fn value_to_string(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Null => "null".to_string(),
        value => value.to_string(),
    }
}

fn tag_change(
    r#type: &str,
    key: &str,
    old_value: Option<String>,
    new_value: Option<String>,
    description: String,
) -> AreaActivityChange {
    AreaActivityChange {
        r#type: r#type.to_string(),
        key: Some(key.to_string()),
        old_value,
        new_value,
        description,
    }
}

fn diff_history(
    history: &OsmElementHistory,
    previous: Option<&HistorySnapshot>,
) -> Vec<AreaActivityChange> {
    if !history.visible {
        if previous.is_some_and(|it| !it.visible) {
            return vec![];
        }
        return vec![AreaActivityChange {
            r#type: "deleted".to_string(),
            key: None,
            old_value: None,
            new_value: None,
            description: "Deleted place from OpenStreetMap".to_string(),
        }];
    }

    let mut changes = Vec::new();
    if previous.is_some_and(|it| !it.visible) {
        changes.push(AreaActivityChange {
            r#type: "restored".to_string(),
            key: None,
            old_value: None,
            new_value: None,
            description: "Restored place to OpenStreetMap".to_string(),
        });
    }

    let empty = serde_json::Map::new();
    let previous_tags = previous.map(|it| &it.tags).unwrap_or(&empty);
    let keys: BTreeSet<&String> = previous_tags.keys().chain(history.tags.keys()).collect();

    for key in keys {
        match (previous_tags.get(key), history.tags.get(key)) {
            (None, Some(new_value)) => {
                let new_value = value_to_string(new_value);
                changes.push(tag_change(
                    "tag_added",
                    key,
                    None,
                    Some(new_value.clone()),
                    format!("Added {} = {}", key, new_value),
                ));
            }
            (Some(old_value), None) => {
                let old_value = value_to_string(old_value);
                changes.push(tag_change(
                    "tag_removed",
                    key,
                    Some(old_value.clone()),
                    None,
                    format!("Removed {} (was {})", key, old_value),
                ));
            }
            (Some(old_value), Some(new_value)) if old_value != new_value => {
                let old_value = value_to_string(old_value);
                let new_value = value_to_string(new_value);
                changes.push(tag_change(
                    "tag_changed",
                    key,
                    Some(old_value.clone()),
                    Some(new_value.clone()),
                    format!("Changed {} from {} to {}", key, old_value, new_value),
                ));
            }
            _ => {}
        }
    }

    if let Some(previous) = previous.filter(|it| it.visible) {
        if previous.lat != history.lat || previous.lon != history.lon {
            changes.push(AreaActivityChange {
                r#type: "moved".to_string(),
                key: None,
                old_value: Some(format!("{}, {}", previous.lat, previous.lon)),
                new_value: Some(format!("{}, {}", history.lat, history.lon)),
                description: format!(
                    "Moved place from {}, {} to {}, {}",
                    previous.lat, previous.lon, history.lat, history.lon
                ),
            });
        }
    }

    changes
}

fn is_verification_event(changes: &[AreaActivityChange]) -> bool {
    !changes.is_empty()
        && changes.iter().all(|change| {
            matches!(
                change.key.as_deref(),
                Some("check_date") | Some("check_date:currency:XBT")
            ) && matches!(change.r#type.as_str(), "tag_added" | "tag_changed")
        })
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn change_verb(change: &AreaActivityChange) -> &'static str {
    match change.r#type.as_str() {
        "tag_added" => "added",
        "tag_removed" => "deleted",
        _ => "updated",
    }
}

fn summarize(
    changes: &[AreaActivityChange],
    history: &OsmElementHistory,
    place_name: Option<&str>,
    has_previous: bool,
) -> String {
    // `has_previous` tells us whether this is the first archived snapshot.
    let user = history.user.as_deref().unwrap_or("Someone");
    let place = place_name
        .map(str::to_string)
        .unwrap_or_else(|| format!("{} {}", history.osm_type, history.osm_id));

    if history.visible && !has_previous {
        // The archive starts at the first in-scope version. That may be OSM
        // version 1, or a later version that first added Bitcoin tags to an
        // existing place; either way, this is when it entered BTC Map.
        return format!("{user} added {place}");
    }

    if is_verification_event(changes) {
        return format!("{user} verified {place}");
    }

    if changes.len() == 1 && changes[0].r#type == "moved" {
        return format!("{user} moved {place}");
    }

    if changes.iter().any(|it| it.key.is_none()) {
        return changes
            .iter()
            .map(|it| it.description.as_str())
            .collect::<Vec<_>>()
            .join("; ");
    }

    match changes {
        [change] => format!("{user} {} for {place}", lower_first(&change.description)),
        [first, second] => {
            let first_verb = change_verb(first);
            let second_verb = change_verb(second);
            let first_key = first.key.as_deref().unwrap_or_default();
            let second_key = second.key.as_deref().unwrap_or_default();
            if first_verb == second_verb {
                format!("{user} {first_verb} {first_key} and {second_key} for {place}")
            } else {
                format!(
                    "{user} {first_verb} {first_key} and {second_verb} {second_key} for {place}"
                )
            }
        }
        changes if changes.len() > 2 => {
            format!("{user} updated {} tags for {place}", changes.len())
        }
        _ => String::new(),
    }
}

pub(crate) fn validate_id(id: &str) -> Result<(), RestApiError> {
    if id.len() > 128 {
        return Err(RestApiError::invalid_input("id too long"));
    }
    Ok(())
}

pub(crate) fn activity_window(args: &GetActivityHistoryArgs) -> Result<(i64, i64), RestApiError> {
    let days = args.days.unwrap_or(DEFAULT_DAYS);
    if !(1..=MAX_DAYS).contains(&days) {
        return Err(RestApiError::invalid_input(format!(
            "days must be between 1 and {MAX_DAYS}"
        )));
    }
    let limit = match args.limit {
        None => DEFAULT_LIMIT,
        Some(limit) if limit < 1 => {
            return Err(RestApiError::invalid_input("limit must be greater than 0"));
        }
        Some(limit) => limit.min(MAX_LIMIT),
    };
    Ok((days, limit))
}

fn build_osm_items(rows: Vec<ActivityHistoryRow>) -> Vec<AreaActivityItem> {
    rows.into_iter()
        .filter_map(|row| {
            let changes = diff_history(&row.history, row.previous.as_ref());
            if changes.is_empty() {
                return None;
            }
            let history = row.history;
            let summary = summarize(
                &changes,
                &history,
                row.place_name.as_deref(),
                row.previous.is_some(),
            );
            Some(AreaActivityItem {
                place_id: row.place_id,
                place_name: row.place_name,
                osm_url: format!(
                    "https://www.openstreetmap.org/{}/{}",
                    history.osm_type, history.osm_id
                ),
                osm_type: history.osm_type,
                osm_id: history.osm_id,
                version: history.version,
                changeset_id: history.changeset_id,
                user_id: row.user_id,
                osm_user_id: history.uid,
                osm_user_name: history.user,
                summary,
                changes,
                edited_at: history.edited_at,
            })
        })
        .collect()
}

fn build_comment_item(
    comment: ElementComment,
    place_name: Option<String>,
) -> Option<CommentActivityItem> {
    if comment.deleted_at.is_some() || comment.pending_payment {
        return None;
    }
    let user_id = if comment.anonymous {
        None
    } else {
        comment.user_id
    };
    Some(CommentActivityItem {
        place_id: comment.element_id,
        place_name,
        comment_id: comment.id,
        comment: comment.comment,
        anonymous: comment.anonymous,
        user_id,
        created_at: comment.created_at,
    })
}

struct PaidBoost {
    element_id: i64,
    duration_days: i64,
    created_at: OffsetDateTime,
}

fn paid_boost_events(
    invoices: Vec<Invoice>,
    since: OffsetDateTime,
    period_end: OffsetDateTime,
) -> Result<Vec<PaidBoost>, RestApiError> {
    let mut events = Vec::new();
    for invoice in invoices {
        let InvoicedService::Boost {
            element_id,
            duration_days,
        } = invoice.service()
        else {
            continue;
        };
        let created_at = OffsetDateTime::parse(&invoice.created_at, &Rfc3339)
            .map_err(|_| RestApiError::database())?;
        if created_at < since || created_at >= period_end {
            continue;
        }
        events.push(PaidBoost {
            element_id,
            duration_days,
            created_at,
        });
    }
    events.sort_by_key(|a| std::cmp::Reverse(a.created_at));
    Ok(events)
}

fn build_boost_item(boost: PaidBoost, place_name: Option<String>) -> BoostActivityItem {
    BoostActivityItem {
        place_id: boost.element_id,
        place_name,
        duration_days: boost.duration_days,
        created_at: boost.created_at,
    }
}

fn finalize_items(mut items: Vec<ActivityHistoryItem>, limit: i64) -> Vec<ActivityHistoryItem> {
    items.sort_by_key(|item| std::cmp::Reverse(item.date()));
    items.truncate(limit as usize);
    items
}

async fn load_area_history(
    area_id: i64,
    since: OffsetDateTime,
    period_end: OffsetDateTime,
    limit: i64,
    pool: &MainPool,
) -> Result<Vec<ActivityHistoryItem>, RestApiError> {
    let rows =
        db::main::osm_element_history::queries::select_area_activity(area_id, since, limit, pool)
            .await
            .map_err(|_| RestApiError::database())?;
    let mut items: Vec<ActivityHistoryItem> = build_osm_items(rows)
        .into_iter()
        .map(ActivityHistoryItem::Osm)
        .collect();

    let comments = db::main::element_comment::queries::select_created_between_for_area(
        area_id, since, period_end, limit, pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;
    for comment in comments {
        let element = db::main::element::queries::select_by_id(comment.element_id, pool)
            .await
            .map_err(|_| RestApiError::database())?;
        if let Some(item) = build_comment_item(comment, Some(element.name(None))) {
            items.push(ActivityHistoryItem::Comment(item));
        }
    }

    let paid_invoices = db::main::invoice::queries::select_by_status(InvoiceStatus::Paid, pool)
        .await
        .map_err(|_| RestApiError::database())?;
    let boosts = paid_boost_events(paid_invoices, since, period_end)?;
    if !boosts.is_empty() {
        let area_element_ids: HashSet<i64> =
            db::main::area_element::queries::select_by_area_id(area_id, false, pool)
                .await
                .map_err(|_| RestApiError::database())?
                .into_iter()
                .map(|it| it.element_id)
                .collect();
        for boost in boosts
            .into_iter()
            .filter(|it| area_element_ids.contains(&it.element_id))
            .take(limit as usize)
        {
            let element = db::main::element::queries::select_by_id(boost.element_id, pool)
                .await
                .map_err(|_| RestApiError::database())?;
            items.push(ActivityHistoryItem::Boost(build_boost_item(
                boost,
                Some(element.name(None)),
            )));
        }
    }

    Ok(finalize_items(items, limit))
}

pub(crate) async fn load_place_history(
    place: &Element,
    since: OffsetDateTime,
    period_end: OffsetDateTime,
    limit: i64,
    pool: &MainPool,
) -> Result<Vec<ActivityHistoryItem>, RestApiError> {
    let place_name = Some(place.name(None));
    let rows =
        db::main::osm_element_history::queries::select_place_history(place.id, since, limit, pool)
            .await
            .map_err(|_| RestApiError::database())?;
    let mut items: Vec<ActivityHistoryItem> = build_osm_items(rows)
        .into_iter()
        .map(ActivityHistoryItem::Osm)
        .collect();

    let comments = db::main::element_comment::queries::select_created_between_for_element(
        place.id, since, period_end, limit, pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;
    for comment in comments {
        if let Some(item) = build_comment_item(comment, place_name.clone()) {
            items.push(ActivityHistoryItem::Comment(item));
        }
    }

    let paid_invoices = db::main::invoice::queries::select_by_status(InvoiceStatus::Paid, pool)
        .await
        .map_err(|_| RestApiError::database())?;
    let boosts: Vec<PaidBoost> = paid_boost_events(paid_invoices, since, period_end)?
        .into_iter()
        .filter(|it| it.element_id == place.id)
        .take(limit as usize)
        .collect();
    for boost in boosts {
        items.push(ActivityHistoryItem::Boost(build_boost_item(
            boost,
            place_name.clone(),
        )));
    }

    Ok(finalize_items(items, limit))
}

#[get("{id}/activity")]
pub async fn get_by_area(
    id: Path<String>,
    args: Query<GetActivityHistoryArgs>,
    pool: Data<MainPool>,
) -> Res<Vec<ActivityHistoryItem>> {
    let id = id.into_inner();
    validate_id(&id)?;
    let (days, limit) = activity_window(&args)?;

    let area = db::main::area::queries::select_by_id_or_alias(id, &pool)
        .await
        .map_err(|error| match error {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;

    let now = OffsetDateTime::now_utc();
    let since = now - Duration::days(days);
    let period_end = now + Duration::seconds(1);
    let items = load_area_history(area.id, since, period_end, limit, &pool).await?;

    Ok(Json(items))
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::db::main::area::schema::Area;
    use crate::db::main::osm_element::schema::OsmElementInput;
    use crate::db::main::osm_element_history::schema::OsmElementHistoryInput;
    use crate::db::main::test::pool;
    use crate::service::overpass::OverpassElement;
    use actix_web::http::StatusCode;
    use actix_web::test::TestRequest;
    use actix_web::web::Data;
    use actix_web::{test, App};
    use serde_json::json;
    use serde_json::Map;
    use time::macros::datetime;

    fn tags(pairs: &[(&str, &str)]) -> Map<String, Value> {
        let mut tags = Map::new();
        for (key, value) in pairs {
            tags.insert((*key).to_string(), json!(value));
        }
        tags
    }

    fn osm_items(items: &[ActivityHistoryItem]) -> Vec<&AreaActivityItem> {
        items
            .iter()
            .map(|item| match item {
                ActivityHistoryItem::Osm(item) => item,
                _ => panic!("expected osm item"),
            })
            .collect()
    }

    async fn setup_place(
        pool: &crate::db::main::MainPool,
        area_id: i64,
        osm_id: i64,
        name: &str,
    ) -> crate::Result<i64> {
        let element = db::main::element::queries::insert(
            OverpassElement::mock_with_tags(osm_id, &[("name", name)]),
            pool,
        )
        .await?;
        db::main::area_element::queries::insert(area_id, element.id, pool).await?;
        db::main::osm_element::queries::upsert(
            OsmElementInput {
                r#type: "node".to_string(),
                osm_id,
                version: 1,
                visible: true,
                in_scope: true,
                tags: tags(&[("name", name), ("currency:XBT", "yes")]),
                lat: 0.0,
                lon: 0.0,
                members: None,
                changeset_id: Some(1),
                uid: Some(10),
                user: Some("alice".to_string()),
                edited_at: datetime!(2026-12-01 00:00 UTC),
                removed_at: None,
                removal_reason: None,
                last_sequence: 1,
            },
            pool,
        )
        .await?;
        Ok(element.id)
    }

    async fn insert_history(
        pool: &crate::db::main::MainPool,
        osm_id: i64,
        version: i64,
        visible: bool,
        tags: Map<String, Value>,
        edited_at: OffsetDateTime,
    ) -> crate::Result<()> {
        db::main::osm_element_history::queries::insert(
            OsmElementHistoryInput {
                osm_type: "node".to_string(),
                osm_id,
                version,
                sequence: version,
                visible,
                tags,
                lat: 1.0,
                lon: 2.0,
                members: None,
                changeset_id: Some(version),
                uid: Some(10),
                user: Some("alice".to_string()),
                edited_at,
            },
            pool,
        )
        .await?;
        Ok(())
    }

    #[test]
    async fn includes_btcmap_user_id_when_osm_user_is_linked() -> crate::Result<()> {
        use crate::db::main::user::schema::Role;

        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        setup_place(&pool, area.id, 100, "Cafe").await?;
        let user = db::main::user::queries::insert_with_osm(
            "alice",
            "pwd",
            10,
            Some("alice".into()),
            &[Role::User],
            &pool,
        )
        .await?;
        let now = OffsetDateTime::now_utc();
        insert_history(
            &pool,
            100,
            1,
            true,
            tags(&[("name", "Cafe"), ("currency:XBT", "yes")]),
            now - Duration::days(1),
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_area),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{}/activity?days=7", area.id))
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;
        let res = osm_items(&res);

        assert_eq!(1, res.len());
        assert_eq!(Some(user.id), res[0].user_id);
        assert_eq!(Some(10), res[0].osm_user_id);
        Ok(())
    }

    #[test]
    async fn omits_btcmap_user_id_when_osm_user_is_unlinked() -> crate::Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        setup_place(&pool, area.id, 100, "Cafe").await?;
        let now = OffsetDateTime::now_utc();
        insert_history(
            &pool,
            100,
            1,
            true,
            tags(&[("name", "Cafe"), ("currency:XBT", "yes")]),
            now - Duration::days(1),
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_area),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{}/activity?days=7", area.id))
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;
        let res = osm_items(&res);

        assert_eq!(1, res.len());
        assert_eq!(None, res[0].user_id);
        Ok(())
    }

    #[test]
    async fn unknown_area_returns_404() -> crate::Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .service(super::get_by_area),
        )
        .await;
        let req = TestRequest::get().uri("/9999/activity").to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(StatusCode::NOT_FOUND, res.status());
        Ok(())
    }

    #[test]
    async fn known_area_without_history_returns_empty_array() -> crate::Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        setup_place(&pool, area.id, 100, "Cafe").await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_area),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{}/activity", area.id))
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;
        let res = osm_items(&res);
        assert!(res.is_empty());
        Ok(())
    }

    #[test]
    async fn returns_human_readable_tag_changes_newest_first() -> crate::Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        setup_place(&pool, area.id, 100, "Cafe").await?;
        let now = OffsetDateTime::now_utc();

        insert_history(
            &pool,
            100,
            1,
            true,
            tags(&[
                ("name", "Cafe"),
                ("currency:XBT", "yes"),
                ("website", "https://old.example"),
            ]),
            now - Duration::days(2),
        )
        .await?;
        insert_history(
            &pool,
            100,
            2,
            true,
            tags(&[
                ("name", "Cafe"),
                ("currency:XBT", "yes"),
                ("website", "https://new.example"),
                ("opening_hours", "Mo-Fr 09:00-18:00"),
            ]),
            now - Duration::days(1),
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_area),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{}/activity?days=7", area.id))
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;
        let res = osm_items(&res);

        assert_eq!(2, res.len());
        assert_eq!(2, res[0].version);
        assert_eq!(Some("Cafe".to_string()), res[0].place_name);
        assert_eq!(
            "alice added opening_hours and updated website for Cafe",
            res[0].summary
        );
        assert_eq!("tag_added", res[0].changes[0].r#type);
        assert_eq!(Some("opening_hours".to_string()), res[0].changes[0].key);
        assert_eq!("tag_changed", res[0].changes[1].r#type);
        assert_eq!(
            Some("https://old.example".to_string()),
            res[0].changes[1].old_value
        );
        assert_eq!(
            Some("https://new.example".to_string()),
            res[0].changes[1].new_value
        );
        assert_eq!(1, res[1].version);
        assert!(res[1].changes.iter().any(|it| {
            it.r#type == "tag_added"
                && it.key.as_deref() == Some("website")
                && it.description == "Added website = https://old.example"
        }));
        Ok(())
    }

    #[test]
    async fn summarizes_more_than_two_tag_changes_by_count() -> crate::Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        setup_place(&pool, area.id, 100, "Cafe").await?;
        let now = OffsetDateTime::now_utc();

        insert_history(
            &pool,
            100,
            1,
            true,
            tags(&[
                ("name", "Cafe"),
                ("currency:XBT", "yes"),
                ("website", "https://old.example"),
            ]),
            now - Duration::days(2),
        )
        .await?;
        insert_history(
            &pool,
            100,
            2,
            true,
            tags(&[
                ("name", "New Cafe"),
                ("currency:XBT", "yes"),
                ("opening_hours", "24/7"),
                ("website", "https://new.example"),
            ]),
            now - Duration::days(1),
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_area),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{}/activity?days=7", area.id))
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;
        let res = osm_items(&res);

        assert_eq!(2, res.len());
        assert_eq!("alice updated 3 tags for New Cafe", res[0].summary);
        Ok(())
    }

    #[test]
    async fn summarizes_verification_date_changes_as_verified() -> crate::Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        setup_place(&pool, area.id, 100, "Cafe").await?;
        let now = OffsetDateTime::now_utc();

        insert_history(
            &pool,
            100,
            1,
            true,
            tags(&[
                ("name", "Cafe"),
                ("currency:XBT", "yes"),
                ("check_date", "2025-12-15"),
                ("check_date:currency:XBT", "2025-12-15"),
            ]),
            now - Duration::days(2),
        )
        .await?;
        insert_history(
            &pool,
            100,
            2,
            true,
            tags(&[
                ("name", "Cafe"),
                ("currency:XBT", "yes"),
                ("check_date", "2026-12-15"),
                ("check_date:currency:XBT", "2026-12-15"),
            ]),
            now - Duration::days(1),
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_area),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{}/activity?days=7", area.id))
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;
        let res = osm_items(&res);

        assert_eq!(2, res.len());
        assert_eq!("alice verified Cafe", res[0].summary);
        assert_eq!(2, res[0].changes.len());
        assert_eq!(
            "Changed check_date:currency:XBT from 2025-12-15 to 2026-12-15",
            res[0].changes[1].description
        );
        Ok(())
    }

    #[test]
    async fn summarizes_creation_and_first_in_scope_snapshot_as_added() -> crate::Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        setup_place(&pool, area.id, 100, "New Cafe").await?;
        setup_place(&pool, area.id, 200, "Old Cafe").await?;
        let now = OffsetDateTime::now_utc();

        insert_history(
            &pool,
            100,
            1,
            true,
            tags(&[("name", "New Cafe"), ("currency:XBT", "yes")]),
            now - Duration::days(2),
        )
        .await?;
        insert_history(
            &pool,
            200,
            2,
            true,
            tags(&[("name", "Old Cafe"), ("currency:XBT", "yes")]),
            now - Duration::days(1),
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_area),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{}/activity?days=7", area.id))
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;
        let res = osm_items(&res);

        assert_eq!(2, res.len());
        assert_eq!("alice added Old Cafe", res[0].summary);
        assert_eq!("alice added New Cafe", res[1].summary);
        Ok(())
    }

    #[test]
    async fn summarizes_two_tag_changes_with_distinct_verbs() -> crate::Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        setup_place(&pool, area.id, 100, "Cafe").await?;
        let now = OffsetDateTime::now_utc();

        insert_history(
            &pool,
            100,
            1,
            true,
            tags(&[
                ("name", "Cafe"),
                ("currency:XBT", "yes"),
                ("check_date", "2026-02-25"),
                ("check_date:currency:XBT", "2026-02-25"),
            ]),
            now - Duration::days(2),
        )
        .await?;
        insert_history(
            &pool,
            100,
            2,
            true,
            tags(&[
                ("name", "Cafe"),
                ("currency:XBT", "yes"),
                ("check_date", "2026-09-24"),
            ]),
            now - Duration::days(1),
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_area),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{}/activity?days=7", area.id))
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;
        let res = osm_items(&res);

        assert_eq!(2, res.len());
        assert_eq!(
            "alice updated check_date and deleted check_date:currency:XBT for Cafe",
            res[0].summary
        );
        Ok(())
    }

    #[test]
    async fn summarizes_move_only_change_as_moved() -> crate::Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        setup_place(&pool, area.id, 100, "Cafe").await?;
        let now = OffsetDateTime::now_utc();
        let history_tags = tags(&[("name", "Cafe"), ("currency:XBT", "yes")]);

        for (version, lat, lon, edited_at) in [
            (1, 1.0, 2.0, now - Duration::days(2)),
            (2, 3.0, 4.0, now - Duration::days(1)),
        ] {
            db::main::osm_element_history::queries::insert(
                OsmElementHistoryInput {
                    osm_type: "node".to_string(),
                    osm_id: 100,
                    version,
                    sequence: version,
                    visible: true,
                    tags: history_tags.clone(),
                    lat,
                    lon,
                    members: None,
                    changeset_id: Some(version),
                    uid: Some(10),
                    user: Some("alice".to_string()),
                    edited_at,
                },
                &pool,
            )
            .await?;
        }

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_area),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{}/activity?days=7", area.id))
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;
        let res = osm_items(&res);

        assert_eq!(2, res.len());
        assert_eq!("alice moved Cafe", res[0].summary);
        Ok(())
    }

    #[test]
    async fn summarizes_check_date_only_change_as_verified() -> crate::Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        setup_place(&pool, area.id, 100, "Cafe").await?;
        let now = OffsetDateTime::now_utc();

        insert_history(
            &pool,
            100,
            1,
            true,
            tags(&[
                ("name", "Cafe"),
                ("currency:XBT", "yes"),
                ("check_date", "2026-02-25"),
            ]),
            now - Duration::days(2),
        )
        .await?;
        insert_history(
            &pool,
            100,
            2,
            true,
            tags(&[
                ("name", "Cafe"),
                ("currency:XBT", "yes"),
                ("check_date", "2026-09-26"),
            ]),
            now - Duration::days(1),
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_area),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{}/activity?days=7", area.id))
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;
        let res = osm_items(&res);

        assert_eq!(2, res.len());
        assert_eq!("alice verified Cafe", res[0].summary);
        Ok(())
    }

    #[test]
    async fn uses_previous_version_outside_the_time_window() -> crate::Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        setup_place(&pool, area.id, 100, "Cafe").await?;
        let now = OffsetDateTime::now_utc();

        insert_history(
            &pool,
            100,
            1,
            true,
            tags(&[("currency:XBT", "yes"), ("website", "https://old.example")]),
            now - Duration::days(30),
        )
        .await?;
        insert_history(
            &pool,
            100,
            2,
            true,
            tags(&[("currency:XBT", "yes"), ("website", "https://new.example")]),
            now - Duration::days(1),
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_area),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{}/activity?days=7", area.id))
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;
        let res = osm_items(&res);

        assert_eq!(1, res.len());
        assert_eq!(
            "alice changed website from https://old.example to https://new.example for Cafe",
            res[0].summary
        );
        Ok(())
    }

    #[test]
    async fn describes_deletion_and_skips_other_areas() -> crate::Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        let other = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        setup_place(&pool, area.id, 100, "Cafe").await?;
        setup_place(&pool, other.id, 200, "Other Cafe").await?;
        let now = OffsetDateTime::now_utc();

        insert_history(
            &pool,
            100,
            1,
            true,
            tags(&[("currency:XBT", "yes")]),
            now - Duration::days(2),
        )
        .await?;
        insert_history(&pool, 100, 2, false, Map::new(), now - Duration::days(1)).await?;
        insert_history(
            &pool,
            200,
            1,
            true,
            tags(&[("currency:XBT", "yes")]),
            now - Duration::days(1),
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_area),
        )
        .await;
        let req = TestRequest::get()
            .uri("/alias/activity?days=7")
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;
        let res = osm_items(&res);

        assert_eq!(2, res.len());
        assert_eq!(100, res[0].osm_id);
        assert_eq!("deleted", res[0].changes[0].r#type);
        assert_eq!("Deleted place from OpenStreetMap", res[0].summary);
        assert_eq!(1, res[1].version);
        assert!(res.iter().all(|it| it.osm_id == 100));
        Ok(())
    }

    #[test]
    async fn combines_osm_comments_and_boosts_for_the_area() -> crate::Result<()> {
        use crate::db::main::invoice::schema::InvoiceStatus;
        use crate::db::main::user::schema::Role;

        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        let other = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        let place_id = setup_place(&pool, area.id, 100, "Cafe").await?;
        let other_place_id = setup_place(&pool, other.id, 200, "Other Cafe").await?;
        let user = db::main::user::queries::insert_with_osm(
            "alice",
            "pwd",
            10,
            Some("alice".into()),
            &[Role::User],
            &pool,
        )
        .await?;
        let now = OffsetDateTime::now_utc();

        insert_history(
            &pool,
            100,
            1,
            true,
            tags(&[("name", "Cafe"), ("currency:XBT", "yes")]),
            now - Duration::days(2),
        )
        .await?;
        db::main::element_comment::queries::insert(
            place_id,
            "Great coffee",
            Some(user.id),
            false,
            &pool,
        )
        .await?;
        db::main::element_comment::queries::insert(
            place_id,
            "Anonymous note",
            Some(user.id),
            true,
            &pool,
        )
        .await?;
        db::main::element_comment::queries::insert(
            other_place_id,
            "Other place comment",
            None,
            true,
            &pool,
        )
        .await?;
        db::main::invoice::queries::insert(
            "test",
            &format!("element_boost:{place_id}:30"),
            1000,
            "hash-1",
            "request-1",
            InvoiceStatus::Paid,
            &pool,
        )
        .await?;
        db::main::invoice::queries::insert(
            "test",
            &format!("element_boost:{other_place_id}:30"),
            1000,
            "hash-2",
            "request-2",
            InvoiceStatus::Paid,
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_area),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{}/activity?days=7", area.id))
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;

        assert_eq!(4, res.len());
        assert!(res.windows(2).all(|w| w[0].date() >= w[1].date()));
        assert!(res.iter().all(|item| match item {
            ActivityHistoryItem::Osm(item) => item.place_id == place_id,
            ActivityHistoryItem::Comment(item) => item.place_id == place_id,
            ActivityHistoryItem::Boost(item) => item.place_id == place_id,
        }));

        let osm: Vec<&AreaActivityItem> = res
            .iter()
            .filter_map(|item| match item {
                ActivityHistoryItem::Osm(item) => Some(item),
                _ => None,
            })
            .collect();
        assert_eq!(1, osm.len());
        assert_eq!("alice added Cafe", osm[0].summary);

        let comments: Vec<&CommentActivityItem> = res
            .iter()
            .filter_map(|item| match item {
                ActivityHistoryItem::Comment(item) => Some(item),
                _ => None,
            })
            .collect();
        assert_eq!(2, comments.len());
        let public = comments
            .iter()
            .find(|item| item.comment == "Great coffee")
            .unwrap();
        assert_eq!(place_id, public.place_id);
        assert_eq!(Some("Cafe".to_string()), public.place_name);
        assert!(!public.anonymous);
        assert_eq!(Some(user.id), public.user_id);
        let anonymous = comments
            .iter()
            .find(|item| item.comment == "Anonymous note")
            .unwrap();
        assert!(anonymous.anonymous);
        assert_eq!(None, anonymous.user_id);

        let boosts: Vec<&BoostActivityItem> = res
            .iter()
            .filter_map(|item| match item {
                ActivityHistoryItem::Boost(item) => Some(item),
                _ => None,
            })
            .collect();
        assert_eq!(1, boosts.len());
        assert_eq!(place_id, boosts[0].place_id);
        assert_eq!(Some("Cafe".to_string()), boosts[0].place_name);
        assert_eq!(30, boosts[0].duration_days);
        Ok(())
    }

    #[test]
    async fn validates_days_and_limit() -> crate::Result<()> {
        let pool = pool();
        let area = db::main::area::queries::insert(Area::mock_tags(), &pool).await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_area),
        )
        .await;

        for query in ["days=0", "days=3651", "limit=0"] {
            let req = TestRequest::get()
                .uri(&format!("/{}/activity?{query}", area.id))
                .to_request();
            let res = test::call_service(&app, req).await;
            assert_eq!(StatusCode::BAD_REQUEST, res.status());
        }
        Ok(())
    }
}
