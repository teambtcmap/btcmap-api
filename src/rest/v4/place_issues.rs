use crate::db;
use crate::db::main::element_issue::schema::ElementIssue;
use crate::db::main::element_issue::schema::SelectOrderedBySeverityRow;
use crate::db::main::MainPool;
use crate::rest::error::RestApiError;
use crate::rest::error::RestResult as Res;
use crate::Error;
use actix_web::get;
use actix_web::web::Data;
use actix_web::web::Path;
use actix_web::web::Query;
use serde::Deserialize;
use serde::Serialize;
use time::OffsetDateTime;

#[derive(Deserialize)]
pub struct GetArgs {
    area_id: i64,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export)]
pub struct PlaceIssuesRes {
    #[ts(type = "number")]
    pub total_issues: i64,
    pub requested_issues: Vec<ResItem>,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export, rename = "PlaceIssueSummary")]
pub struct ResItem {
    pub element_osm_type: String,
    #[ts(type = "number")]
    pub element_osm_id: i64,
    pub element_name: String,
    pub issue_code: String,
}

impl From<SelectOrderedBySeverityRow> for ResItem {
    fn from(val: SelectOrderedBySeverityRow) -> Self {
        ResItem {
            element_osm_type: val.element_osm_type,
            element_osm_id: val.element_osm_id,
            element_name: val.element_name.unwrap_or_default(),
            issue_code: val.issue_code,
        }
    }
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export, rename = "PlaceIssue")]
pub struct Issue {
    #[ts(type = "number")]
    pub id: i64,
    #[ts(type = "number")]
    pub place_id: i64,
    pub code: String,
    #[ts(type = "number")]
    pub severity: i64,
    #[serde(with = "time::serde::rfc3339")]
    #[ts(type = "string")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[ts(type = "string")]
    pub updated_at: OffsetDateTime,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(with = "time::serde::rfc3339::option")]
    #[ts(optional, type = "string")]
    pub deleted_at: Option<OffsetDateTime>,
}

impl From<ElementIssue> for Issue {
    fn from(val: ElementIssue) -> Self {
        Issue {
            id: val.id,
            place_id: val.element_id,
            code: val.code,
            severity: val.severity,
            created_at: val.created_at,
            updated_at: val.updated_at,
            deleted_at: val.deleted_at,
        }
    }
}

impl From<ElementIssue> for actix_web::web::Json<Issue> {
    fn from(val: ElementIssue) -> Self {
        actix_web::web::Json(val.into())
    }
}

#[get("")]
pub async fn get(args: Query<GetArgs>, pool: Data<MainPool>) -> Res<PlaceIssuesRes> {
    let total_issues = db::main::element_issue::queries::select_count(
        args.area_id,
        false,
        args.area_id != 662,
        &pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;
    let requested_issues = db::main::element_issue::queries::select_ordered_by_severity(
        args.area_id,
        args.limit.unwrap_or(50),
        args.offset.unwrap_or(0),
        args.area_id != 662,
        &pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;
    let response = PlaceIssuesRes {
        total_issues,
        requested_issues: requested_issues.into_iter().map(Into::into).collect(),
    };
    Ok(actix_web::web::Json(response))
}

#[get("{id}")]
pub async fn get_by_id(id: Path<i64>, pool: Data<MainPool>) -> Res<Issue> {
    db::main::element_issue::queries::select_by_id(*id, &pool)
        .await
        .map_err(|_| RestApiError::database())
        .map(Into::into)
}

#[derive(Deserialize)]
pub struct GetByPlaceArgs {
    include_deleted: Option<bool>,
}

#[get("{id}/issues")]
pub async fn get_by_place(
    id: Path<String>,
    args: Query<GetByPlaceArgs>,
    pool: Data<MainPool>,
) -> Res<Vec<Issue>> {
    let element = db::main::element::queries::select_by_id_or_osm_id(id.as_str(), &pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;
    let include_deleted = args.include_deleted.unwrap_or(false);
    db::main::element_issue::queries::select_by_element_id(element.id, &pool)
        .await
        .map(|it| {
            actix_web::web::Json(
                it.into_iter()
                    .filter(|issue| include_deleted || issue.deleted_at.is_none())
                    .map(Issue::from)
                    .collect(),
            )
        })
        .map_err(|_| RestApiError::database())
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::db::main::test::pool;
    use crate::service::overpass::OverpassElement;
    use crate::Result;
    use actix_web::http::StatusCode;
    use actix_web::test::TestRequest;
    use actix_web::web::Data;
    use actix_web::{test, App};
    use serde_json::Value;
    use time::OffsetDateTime;

    #[test]
    async fn get_by_place_returns_issues_for_place() -> Result<()> {
        let pool = pool();
        let element = db::main::element::queries::insert(OverpassElement::mock(100), &pool).await?;
        let other = db::main::element::queries::insert(OverpassElement::mock(200), &pool).await?;
        let issue =
            db::main::element_issue::queries::insert(element.id, "outdated".into(), 100, &pool)
                .await?;
        db::main::element_issue::queries::insert(other.id, "missing_icon".into(), 50, &pool)
            .await?;
        let deleted =
            db::main::element_issue::queries::insert(element.id, "not_verified".into(), 10, &pool)
                .await?;
        db::main::element_issue::queries::set_deleted_at(
            deleted.id,
            Some(OffsetDateTime::now_utc()),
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
            .uri(&format!("/{}/issues", element.id))
            .to_request();
        let res: Vec<Value> = test::call_and_read_body_json(&app, req).await;

        assert_eq!(1, res.len());
        assert_eq!(issue.id, res[0]["id"].as_i64().unwrap());
        assert_eq!(element.id, res[0]["place_id"].as_i64().unwrap());
        assert_eq!("outdated", res[0]["code"].as_str().unwrap());
        assert_eq!(100, res[0]["severity"].as_i64().unwrap());
        assert!(res[0].get("deleted_at").is_none());
        Ok(())
    }

    #[test]
    async fn get_by_place_accepts_osm_id() -> Result<()> {
        let pool = pool();
        let element = db::main::element::queries::insert(OverpassElement::mock(100), &pool).await?;
        let issue =
            db::main::element_issue::queries::insert(element.id, "outdated".into(), 100, &pool)
                .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_place),
        )
        .await;
        let req = TestRequest::get().uri("/node:100/issues").to_request();
        let res: Vec<Value> = test::call_and_read_body_json(&app, req).await;

        assert_eq!(1, res.len());
        assert_eq!(issue.id, res[0]["id"].as_i64().unwrap());
        Ok(())
    }

    #[test]
    async fn get_by_place_includes_deleted_when_requested() -> Result<()> {
        let pool = pool();
        let element = db::main::element::queries::insert(OverpassElement::mock(100), &pool).await?;
        let deleted =
            db::main::element_issue::queries::insert(element.id, "not_verified".into(), 10, &pool)
                .await?;
        db::main::element_issue::queries::set_deleted_at(
            deleted.id,
            Some(OffsetDateTime::now_utc()),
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
            .uri(&format!("/{}/issues?include_deleted=true", element.id))
            .to_request();
        let res: Vec<Value> = test::call_and_read_body_json(&app, req).await;

        assert_eq!(1, res.len());
        assert_eq!(deleted.id, res[0]["id"].as_i64().unwrap());
        assert!(res[0]["deleted_at"].is_string());
        Ok(())
    }

    #[test]
    async fn get_by_place_returns_empty_array_without_issues() -> Result<()> {
        let pool = pool();
        let element = db::main::element::queries::insert(OverpassElement::mock(100), &pool).await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_by_place),
        )
        .await;
        let req = TestRequest::get()
            .uri(&format!("/{}/issues", element.id))
            .to_request();
        let res: Vec<Value> = test::call_and_read_body_json(&app, req).await;

        assert!(res.is_empty());
        Ok(())
    }

    #[test]
    async fn get_by_place_unknown_place_returns_404() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .service(super::get_by_place),
        )
        .await;
        let req = TestRequest::get().uri("/9999/issues").to_request();
        let res = test::call_service(&app, req).await;

        assert_eq!(StatusCode::NOT_FOUND, res.status());
        Ok(())
    }
}
