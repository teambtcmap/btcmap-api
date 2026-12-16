use crate::db;
use crate::db::main::element_comment::schema::ElementComment;
use crate::db::main::MainPool;
use crate::rest::error::RestApiError;
use crate::rest::error::RestResult;
use crate::Error;
use actix_web::get;
use actix_web::web::Data;
use actix_web::web::Json;
use actix_web::web::Path;
use actix_web::web::Query;
use serde::Deserialize;
use serde::Serialize;
use time::OffsetDateTime;

#[derive(Deserialize)]
pub struct GetArgs {
    #[serde(with = "time::serde::rfc3339")]
    updated_since: OffsetDateTime,
    limit: i64,
}

#[derive(Serialize)]
pub struct GetItem {
    pub id: i64,
    pub element_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(with = "time::serde::rfc3339::option")]
    pub created_at: Option<OffsetDateTime>,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(with = "time::serde::rfc3339::option")]
    pub deleted_at: Option<OffsetDateTime>,
}

impl From<ElementComment> for GetItem {
    fn from(val: ElementComment) -> Self {
        let element_id = if val.deleted_at.is_none() {
            Some(val.element_id)
        } else {
            None
        };
        let created_at = if val.deleted_at.is_none() {
            Some(val.created_at)
        } else {
            None
        };
        let comment = if val.deleted_at.is_none() {
            Some(val.comment)
        } else {
            None
        };
        GetItem {
            id: val.id,
            element_id,
            comment,
            created_at,
            updated_at: val.updated_at,
            deleted_at: val.deleted_at,
        }
    }
}

impl From<ElementComment> for Json<GetItem> {
    fn from(val: ElementComment) -> Self {
        Json(val.into())
    }
}

#[get("")]
pub async fn get(args: Query<GetArgs>, pool: Data<MainPool>) -> Result<Json<Vec<GetItem>>, Error> {
    let element_comments = db::main::element_comment::queries::select_updated_since(
        args.updated_since,
        true,
        Some(args.limit),
        &pool,
    )
    .await?;
    Ok(Json(
        element_comments.into_iter().map(|it| it.into()).collect(),
    ))
}

#[get("{id}")]
pub async fn get_by_id(id: Path<i64>, pool: Data<MainPool>) -> RestResult<GetItem> {
    let comment = db::main::element_comment::queries::select_by_id(*id, &pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;
    if comment.pending_payment {
        return Err(RestApiError::not_found());
    }
    Ok(Json(comment.into()))
}

#[cfg(test)]
mod test {
    use crate::db;
    use crate::service::overpass::OverpassElement;
    use actix_web::http::StatusCode;
    use actix_web::test;
    use actix_web::test::TestRequest;
    use actix_web::web::{scope, Data};
    use actix_web::App;

    #[test]
    async fn get_by_id_hides_pending_comments() -> crate::Result<()> {
        let pool = db::main::test::pool();
        let element = db::main::element::queries::insert(OverpassElement::mock(1), &pool).await?;
        let published =
            db::main::element_comment::queries::insert(element.id, "public", None, true, &pool)
                .await?;
        let pending = db::main::element_comment::queries::insert_pending(
            element.id, "pending", None, true, &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(scope("/comments").service(super::get_by_id)),
        )
        .await;

        let req = TestRequest::get()
            .uri(&format!("/comments/{}", pending.id))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);

        let req = TestRequest::get()
            .uri(&format!("/comments/{}", published.id))
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res["id"].as_i64(), Some(published.id));
        Ok(())
    }
}
