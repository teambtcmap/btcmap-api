use crate::db;
use crate::db::main::conf::schema::Conf;
use crate::db::main::element_comment::schema::ElementComment;
use crate::db::main::MainPool;
use crate::rest::auth::Auth;
use crate::rest::error::RestApiError;
use crate::rest::error::RestResult;
use crate::service;
use crate::Error;
use actix_web::get;
use actix_web::post;
use actix_web::web::Data;
use actix_web::web::Json;
use actix_web::web::Path;
use actix_web::web::Query;
use serde::Deserialize;
use serde::Serialize;
use time::OffsetDateTime;

#[derive(Deserialize)]
pub struct Args {
    #[serde(default = "default_updated_since")]
    #[serde(with = "time::serde::rfc3339")]
    updated_since: OffsetDateTime,
    #[serde(default = "default_limit")]
    limit: i64,
    #[serde(default = "default_include_deleted")]
    include_deleted: bool,
}

const fn default_updated_since() -> OffsetDateTime {
    OffsetDateTime::UNIX_EPOCH
}

const fn default_limit() -> i64 {
    i64::MAX
}

const fn default_include_deleted() -> bool {
    false
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export, rename = "PlaceCommentListItem")]
pub struct Item {
    #[ts(type = "number")]
    pub id: i64,
    #[ts(type = "number")]
    pub place_id: i64,
    pub text: String,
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

impl From<ElementComment> for Item {
    fn from(val: ElementComment) -> Self {
        Item {
            id: val.id,
            place_id: val.element_id,
            text: val.comment,
            created_at: val.created_at,
            updated_at: val.updated_at,
            deleted_at: val.deleted_at,
        }
    }
}

impl From<ElementComment> for Json<Item> {
    fn from(val: ElementComment) -> Self {
        Json(val.into())
    }
}

#[get("")]
pub async fn get(args: Query<Args>, pool: Data<MainPool>) -> Result<Json<Vec<Item>>, Error> {
    let items = db::main::element_comment::queries::select_updated_since(
        args.updated_since,
        args.include_deleted,
        Some(args.limit),
        &pool,
    )
    .await?;
    Ok(Json(items.into_iter().map(|it| it.into()).collect()))
}

#[get("{id}")]
pub async fn get_by_id(id: Path<i64>, pool: Data<MainPool>) -> Result<Json<Item>, Error> {
    db::main::element_comment::queries::select_by_id(*id, &pool)
        .await
        .map(Into::into)
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export, rename = "PlaceCommentQuote")]
pub struct Quote {
    /// The price that applies to the caller: the admin price for an admin or
    /// root token, the regular comment price otherwise.
    #[ts(type = "number")]
    pub quote_sat: i64,
    /// The discounted comment price for admins and roots.
    #[ts(type = "number")]
    pub admin_quote_sat: i64,
}

fn comment_price_sat(conf: &Conf, is_admin: bool) -> i64 {
    if is_admin {
        conf.paywall_add_element_comment_admin_price_sat
    } else {
        conf.paywall_add_element_comment_price_sat
    }
}

#[get("/quote")]
pub async fn get_quote(auth: Auth, conf: Data<Conf>) -> RestResult<Quote> {
    Ok(Json(Quote {
        quote_sat: comment_price_sat(&conf, auth.is_admin()),
        admin_quote_sat: conf.paywall_add_element_comment_admin_price_sat,
    }))
}

#[derive(Deserialize, ts_rs::TS)]
#[ts(export, rename = "PostPlaceCommentArgs")]
pub struct PostArgs {
    pub place_id: String,
    pub comment: String,
}

#[derive(Serialize, ts_rs::TS)]
#[ts(export, rename = "PostPlaceCommentResponse")]
pub struct PostResponse {
    pub invoice_id: String,
    pub invoice: String,
}

#[post("")]
pub async fn post(
    auth: Auth,
    args: Json<PostArgs>,
    conf: Data<Conf>,
    pool: Data<MainPool>,
) -> RestResult<PostResponse> {
    if args.comment.trim().is_empty() {
        return Err(RestApiError::invalid_input("Comment cannot be empty"));
    }

    let element = db::main::element::queries::select_by_id_or_osm_id(&args.place_id, &pool)
        .await
        .map_err(|e| match e {
            Error::Rusqlite(rusqlite::Error::QueryReturnedNoRows) => RestApiError::not_found(),
            _ => RestApiError::database(),
        })?;
    let comment = db::main::element_comment::queries::insert(element.id, &args.comment, &pool)
        .await
        .map_err(|_| RestApiError::database())?;
    db::main::element_comment::queries::set_deleted_at(
        comment.id,
        Some(OffsetDateTime::now_utc()),
        &pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;
    let invoice = service::invoice::create(
        "lnd",
        format!("element_comment:{}:publish", comment.id),
        comment_price_sat(&conf, auth.is_admin()),
        &pool,
    )
    .await
    .map_err(|_| RestApiError::database())?;
    Ok(Json(PostResponse {
        invoice_id: invoice.uuid,
        invoice: invoice.payment_request,
    }))
}

#[cfg(test)]
mod test {
    use crate::db::main::conf::schema::Conf;
    use crate::db::main::user::schema::Role;
    use crate::rest::error::RestApiError;
    use crate::rest::error::RestResult;
    use actix_web::http::header;
    use actix_web::post;
    use actix_web::test::TestRequest;
    use actix_web::web::scope;
    use actix_web::web::Data;
    use actix_web::web::Json;
    use actix_web::{test, App};

    fn test_conf() -> Conf {
        Conf {
            paywall_add_element_comment_price_sat: 500,
            paywall_add_element_comment_admin_price_sat: 1,
            ..Conf::default()
        }
    }

    #[test]
    async fn quote_returns_regular_and_admin_prices_for_anonymous() -> crate::Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(test_conf()))
                .service(scope("/place-comments").service(super::get_quote)),
        )
        .await;
        let req = TestRequest::get().uri("/place-comments/quote").to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res["quote_sat"], 500);
        assert_eq!(res["admin_quote_sat"], 1);
        Ok(())
    }

    #[test]
    async fn quote_uses_admin_price_for_admin_token() -> crate::Result<()> {
        let pool = crate::db::main::test::pool();
        let user = crate::db::main::user::queries::insert("admin", "", &pool).await?;
        crate::db::main::access_token::queries::insert(
            user.id,
            "".into(),
            "admin-secret".into(),
            vec![Role::Admin],
            &pool,
        )
        .await?;
        let app = test::init_service(
            App::new()
                .app_data(Data::new(test_conf()))
                .app_data(Data::new(pool))
                .service(scope("/place-comments").service(super::get_quote)),
        )
        .await;
        let req = TestRequest::get()
            .insert_header((header::AUTHORIZATION, "Bearer admin-secret"))
            .uri("/place-comments/quote")
            .to_request();
        let res: serde_json::Value = test::call_and_read_body_json(&app, req).await;
        assert_eq!(res["quote_sat"], 1);
        assert_eq!(res["admin_quote_sat"], 1);
        Ok(())
    }

    #[test]
    async fn comment_price_uses_admin_price_only_for_admins() {
        let conf = test_conf();
        assert_eq!(super::comment_price_sat(&conf, false), 500);
        assert_eq!(super::comment_price_sat(&conf, true), 1);
    }

    #[derive(serde::Deserialize)]
    pub struct PostArgs {
        pub comment: String,
    }

    #[post("")]
    async fn post(args: Json<PostArgs>) -> RestResult<String> {
        if args.comment.trim().is_empty() {
            return Err(RestApiError::invalid_input("Comment cannot be empty"));
        }
        Ok(Json("ok".to_string()))
    }

    #[test]
    async fn empty_comment_returns_400() {
        let app = test::init_service(App::new().service(scope("/comments").service(post))).await;
        let req = TestRequest::post()
            .uri("/comments")
            .set_payload(r#"{"comment": ""}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 400);
    }

    #[test]
    async fn whitespace_only_comment_returns_400() {
        let app = test::init_service(App::new().service(scope("/comments").service(post))).await;
        let req = TestRequest::post()
            .uri("/comments")
            .set_payload(r#"{"comment": "   "}"#.as_bytes())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), 400);
    }
}
