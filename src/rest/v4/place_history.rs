use crate::db;
use crate::db::main::MainPool;
use crate::rest::error::RestApiError;
use crate::rest::error::RestResult as Res;
use crate::rest::v4::area_activity::activity_window;
use crate::rest::v4::area_activity::load_place_history;
use crate::rest::v4::area_activity::validate_id;
use crate::rest::v4::area_activity::ActivityHistoryItem;
use crate::rest::v4::area_activity::GetActivityHistoryArgs;
use crate::Error;
use actix_web::get;
use actix_web::web::Data;
use actix_web::web::Json;
use actix_web::web::Path;
use actix_web::web::Query;
use time::Duration;
use time::OffsetDateTime;

#[get("{id}/history")]
pub async fn get_by_place(
    id: Path<String>,
    args: Query<GetActivityHistoryArgs>,
    pool: Data<MainPool>,
) -> Res<Vec<ActivityHistoryItem>> {
    let id = id.into_inner();
    validate_id(&id)?;
    let (days, limit) = activity_window(&args)?;

    let place = db::main::element::queries::select_by_id_or_osm_id(id, &pool)
        .await
        .map_err(|error| match error {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;

    let now = OffsetDateTime::now_utc();
    let since = now - Duration::days(days);
    let period_end = now + Duration::seconds(1);
    let items = load_place_history(&place, since, period_end, limit, &pool).await?;

    Ok(Json(items))
}

#[cfg(test)]
mod test {
    use super::*;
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
    use serde_json::Value;
    use time::macros::datetime;

    fn tags(pairs: &[(&str, &str)]) -> Map<String, Value> {
        let mut tags = Map::new();
        for (key, value) in pairs {
            tags.insert((*key).to_string(), json!(value));
        }
        tags
    }

    fn osm_items(
        items: &[ActivityHistoryItem],
    ) -> Vec<&crate::rest::v4::area_activity::AreaActivityItem> {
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
        osm_id: i64,
        name: &str,
    ) -> crate::Result<i64> {
        let element = db::main::element::queries::insert(
            OverpassElement::mock_with_tags(osm_id, &[("name", name)]),
            pool,
        )
        .await?;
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
    async fn unknown_place_returns_404() -> crate::Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .service(super::get_by_place),
        )
        .await;
        let req = TestRequest::get().uri("/9999/history").to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(StatusCode::NOT_FOUND, res.status());
        Ok(())
    }

    #[test]
    async fn known_place_without_history_returns_empty_array() -> crate::Result<()> {
        let pool = pool();
        let place_id = setup_place(&pool, 100, "Cafe").await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_place),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{place_id}/history"))
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;
        let res = osm_items(&res);
        assert!(res.is_empty());
        Ok(())
    }

    #[test]
    async fn returns_history_for_only_the_requested_place() -> crate::Result<()> {
        use crate::db::main::user::schema::Role;

        let pool = pool();
        let place_id = setup_place(&pool, 100, "Cafe").await?;
        setup_place(&pool, 200, "Other Cafe").await?;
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
            ]),
            now - Duration::days(1),
        )
        .await?;
        insert_history(
            &pool,
            200,
            1,
            true,
            tags(&[("name", "Other Cafe"), ("currency:XBT", "yes")]),
            now - Duration::days(1),
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_place),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{place_id}/history?days=7"))
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;
        let res = osm_items(&res);

        assert_eq!(2, res.len());
        assert!(res.iter().all(|it| it.place_id == place_id));
        assert!(res.iter().all(|it| it.osm_id == 100));
        assert_eq!(2, res[0].version);
        assert_eq!(Some(user.id), res[0].user_id);
        assert_eq!(Some(10), res[0].osm_user_id);
        assert_eq!(
            "alice changed website from https://old.example to https://new.example for Cafe",
            res[0].summary
        );
        assert_eq!(1, res[1].version);
        Ok(())
    }

    #[test]
    async fn accepts_osm_id() -> crate::Result<()> {
        let pool = pool();
        setup_place(&pool, 100, "Cafe").await?;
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
                .service(super::get_by_place),
        )
        .await;
        let req = TestRequest::get()
            .uri("/node:100/history?days=7")
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;
        let res = osm_items(&res);

        assert_eq!(1, res.len());
        assert_eq!(100, res[0].osm_id);
        assert_eq!("alice added Cafe", res[0].summary);
        Ok(())
    }

    #[test]
    async fn combines_osm_comments_and_boosts_for_the_place() -> crate::Result<()> {
        use crate::db::main::invoice::schema::InvoiceStatus;
        use crate::db::main::user::schema::Role;

        let pool = pool();
        let place_id = setup_place(&pool, 100, "Cafe").await?;
        let other_place_id = setup_place(&pool, 200, "Other Cafe").await?;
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
            &format!("element_boost:{place_id}:14"),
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
                .service(super::get_by_place),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{place_id}/history?days=7"))
            .to_request();
        let res: Vec<ActivityHistoryItem> = test::call_and_read_body_json(&app, req).await;

        assert_eq!(4, res.len());
        assert!(res.windows(2).all(|w| w[0].date() >= w[1].date()));
        assert!(res.iter().all(|item| match item {
            ActivityHistoryItem::Osm(item) => item.place_id == place_id,
            ActivityHistoryItem::Comment(item) => item.place_id == place_id,
            ActivityHistoryItem::Boost(item) => item.place_id == place_id,
        }));

        let osm: Vec<&crate::rest::v4::area_activity::AreaActivityItem> = res
            .iter()
            .filter_map(|item| match item {
                ActivityHistoryItem::Osm(item) => Some(item),
                _ => None,
            })
            .collect();
        assert_eq!(1, osm.len());
        assert_eq!("alice added Cafe", osm[0].summary);

        let comments: Vec<&super::super::area_activity::CommentActivityItem> = res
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

        let boosts: Vec<&super::super::area_activity::BoostActivityItem> = res
            .iter()
            .filter_map(|item| match item {
                ActivityHistoryItem::Boost(item) => Some(item),
                _ => None,
            })
            .collect();
        assert_eq!(1, boosts.len());
        assert_eq!(place_id, boosts[0].place_id);
        assert_eq!(Some("Cafe".to_string()), boosts[0].place_name);
        assert_eq!(14, boosts[0].duration_days);
        Ok(())
    }

    #[test]
    async fn validates_days_and_limit() -> crate::Result<()> {
        let pool = pool();
        let place_id = setup_place(&pool, 100, "Cafe").await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_place),
        )
        .await;

        for query in ["days=0", "days=3651", "limit=0"] {
            let req = TestRequest::get()
                .uri(&format!("/{place_id}/history?{query}"))
                .to_request();
            let res = test::call_service(&app, req).await;
            assert_eq!(StatusCode::BAD_REQUEST, res.status());
        }
        Ok(())
    }
}
