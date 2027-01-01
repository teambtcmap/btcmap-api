use crate::db;
use crate::db::main::user::schema::{Role, User};
use crate::db::main::MainPool;
use crate::rest::error::{RestApiError, RestApiErrorCode, RestResult};
use crate::service;
use crate::service::nostr::PROFILE_NAME_MAX_CHARS;
use crate::service::osm_oauth::{
    OsmIdentity, OsmOAuthConfig, OsmOAuthError, OsmTokenExchange, SCOPE_WRITE_API,
};
use actix_web::get;
use actix_web::post;
use actix_web::web::Data;
use actix_web::web::Json;
use actix_web::web::Query;
use actix_web::HttpRequest;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct AuthOsmArgs {
    /// Authorization code returned to the client by OpenStreetMap.
    pub code: String,
    /// Redirect URI used in the authorization request. Defaults to the
    /// server's configured OSM redirect URI when omitted.
    #[serde(default)]
    #[ts(optional)]
    pub redirect_uri: Option<String>,
    /// PKCE verifier when the client used PKCE in the authorization request.
    #[serde(default)]
    #[ts(optional)]
    pub code_verifier: Option<String>,
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct AuthOsmResponse {
    pub token: String,
    pub username: String,
    #[ts(type = "number")]
    pub osm_id: i64,
    pub osm_username: Option<String>,
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct OsmIdentityResponse {
    #[ts(type = "number | null")]
    pub osm_id: Option<i64>,
    pub osm_username: Option<String>,
    /// OSM OAuth access token returned once by the link endpoint so the client
    /// can edit OSM directly. Never stored by the API and omitted everywhere
    /// else.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(default)]
    #[ts(optional)]
    pub osm_access_token: Option<String>,
}

impl OsmIdentityResponse {
    pub fn from_user(user: &User) -> Self {
        Self {
            osm_id: user.osm_id,
            osm_username: user.osm_username.clone(),
            osm_access_token: None,
        }
    }

    pub fn linked(user: &User, access_token: String) -> Self {
        Self {
            osm_id: user.osm_id,
            osm_username: user.osm_username.clone(),
            osm_access_token: Some(access_token),
        }
    }
}

#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct OsmAuthorizeResponse {
    pub url: String,
}

#[derive(Deserialize)]
pub struct OsmAuthorizeArgs {
    /// Optional OAuth state value echoed back by OpenStreetMap on redirect.
    pub state: Option<String>,
    /// Request the `write_api` scope so the returned token can edit OSM.
    pub write_api: Option<bool>,
}

/// `GET /v4/auth/osm/authorize`
///
/// Returns the OpenStreetMap authorization URL the client should send the
/// user's browser to. The URL requests the `openid` scope (plus `write_api`
/// when requested) and includes the server's configured client id and redirect
/// URI.
#[get("/osm/authorize")]
pub async fn get_authorize(
    req: HttpRequest,
    args: Query<OsmAuthorizeArgs>,
) -> RestResult<OsmAuthorizeResponse> {
    let config = config_from_request(&req)?;
    let url = if args.write_api.unwrap_or(false) {
        config.authorize_url_with_scope(args.state.as_deref(), SCOPE_WRITE_API)
    } else {
        config.authorize_url(args.state.as_deref())
    }
    .map_err(map_oauth_error)?;
    Ok(Json(OsmAuthorizeResponse { url }))
}

/// `POST /v4/auth/osm`
///
/// Exchange an OpenStreetMap OAuth authorization code for a BTC Map Bearer
/// token. Looks up the BTC Map account linked to the OSM user id. If none is
/// linked, signs the user up: creates an account with a username derived from
/// the OSM display name (numbers appended while taken, random fallback) and a
/// random password, then links the OSM account. A Bearer token bound to that
/// account is returned alongside the account username and OSM identity.
#[post("/osm")]
pub async fn auth_osm(
    req: HttpRequest,
    args: Json<AuthOsmArgs>,
    pool: Data<MainPool>,
) -> RestResult<AuthOsmResponse> {
    let config = config_from_request(&req)?;
    let identity = exchange_identity(&config, &args).await?.identity;

    let user = match db::main::user::queries::select_by_osm_id(identity.id, &pool)
        .await
        .map_err(|_| RestApiError::database())?
    {
        Some(user) => {
            if user.password.is_empty() {
                let password =
                    service::auth::random_password_hash().map_err(|_| RestApiError::internal())?;
                db::main::user::queries::set_password(user.id, password, &pool)
                    .await
                    .map_err(|_| RestApiError::database())?;
            }
            user
        }
        None => create_or_recover(&identity, &pool).await?,
    };

    // Keep the cached OSM display name fresh, and recover the username found
    // by a concurrent first login if needed.
    let user = if user.osm_username != identity.username {
        db::main::user::queries::set_osm(
            user.id,
            Some(identity.id),
            identity.username.clone(),
            &pool,
        )
        .await
        .map_err(|_| RestApiError::database())?
    } else {
        user
    };

    let secret = Uuid::new_v4().to_string();
    db::main::access_token::queries::insert(user.id, String::new(), secret.clone(), vec![], &pool)
        .await
        .map_err(|_| RestApiError::database())?;

    Ok(Json(AuthOsmResponse {
        token: secret,
        username: user.name,
        osm_id: identity.id,
        osm_username: identity.username,
    }))
}

/// Looks up the server's OAuth config in app data. Missing config or missing
/// credentials are server errors, not client errors.
pub(crate) fn config_from_request(req: &HttpRequest) -> Result<OsmOAuthConfig, RestApiError> {
    let config = req
        .app_data::<Data<OsmOAuthConfig>>()
        .map(|data| data.get_ref().clone())
        .ok_or_else(|| {
            tracing::error!("OpenStreetMap OAuth config is not registered");
            RestApiError::new(
                RestApiErrorCode::Internal,
                "OpenStreetMap sign-in is not configured",
            )
        })?;
    if !config.is_configured() {
        tracing::error!("OpenStreetMap OAuth client credentials are not configured");
        return Err(RestApiError::new(
            RestApiErrorCode::Internal,
            "OpenStreetMap sign-in is not configured",
        ));
    }
    Ok(config)
}

/// Exchanges an authorization code and maps OAuth failures to REST errors.
pub(crate) async fn exchange_identity(
    config: &OsmOAuthConfig,
    args: &AuthOsmArgs,
) -> Result<OsmTokenExchange, RestApiError> {
    config
        .exchange_code(
            &args.code,
            args.redirect_uri.as_deref(),
            args.code_verifier.as_deref(),
        )
        .await
        .map_err(map_oauth_error)
}

fn map_oauth_error(err: OsmOAuthError) -> RestApiError {
    match err {
        OsmOAuthError::MissingRedirectUri => {
            RestApiError::invalid_input("redirect_uri is required")
        }
        OsmOAuthError::InvalidCode => {
            RestApiError::invalid_input("Invalid or expired OpenStreetMap authorization code")
        }
        OsmOAuthError::NotConfigured => RestApiError::new(
            RestApiErrorCode::Internal,
            "OpenStreetMap sign-in is not configured",
        ),
        OsmOAuthError::Upstream(error) => {
            tracing::warn!(%error, "OpenStreetMap OAuth request failed");
            RestApiError::internal()
        }
    }
}

/// Signs up an unknown OSM user: a BTC Map account with a username derived
/// from the OSM display name, a random password and the `user` role, linked
/// to the OSM id in the same statement.
///
/// Two UNIQUE failures are expected and handled:
/// * `user.osm_id` — lost a race with a concurrent first login for the same
///   OSM account; re-select the winning row.
/// * `user.name` — the candidate name is taken; try the next candidate.
async fn create_or_recover(identity: &OsmIdentity, pool: &MainPool) -> Result<User, RestApiError> {
    let password = service::auth::random_password_hash().map_err(|_| RestApiError::internal())?;
    let preferred = identity
        .username
        .as_deref()
        .and_then(service::auth::normalize_new_username);
    for name in service::auth::new_username_candidates(preferred.as_deref(), PROFILE_NAME_MAX_CHARS)
    {
        match db::main::user::queries::insert_with_osm(
            name,
            password.clone(),
            identity.id,
            identity.username.clone(),
            &[Role::User],
            pool,
        )
        .await
        {
            Ok(user) => return Ok(user),
            Err(e) if e.is_unique_violation_on("user.osm_id") => {
                return db::main::user::queries::select_by_osm_id(identity.id, pool)
                    .await
                    .map_err(|_| RestApiError::database())?
                    .ok_or_else(RestApiError::database);
            }
            Err(e) if e.is_name_taken() => continue,
            Err(_) => return Err(RestApiError::database()),
        }
    }
    Err(RestApiError::database())
}

#[cfg(test)]
pub(crate) mod test {
    use super::*;
    use crate::db::main::test::pool;
    use crate::Result;
    use actix_web::http::StatusCode;
    use actix_web::test::TestRequest;
    use actix_web::web::scope;
    use actix_web::{test, App};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    pub(crate) async fn mock_osm_server(
        osm_id: i64,
        osm_username: &str,
        exchanges: usize,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let osm_username = osm_username.to_string();
        let handle = tokio::spawn(async move {
            for _ in 0..exchanges {
                for _ in 0..2 {
                    let (mut socket, _) = listener.accept().await.unwrap();
                    let mut buf = [0u8; 4096];
                    let n = socket.read(&mut buf).await.unwrap();
                    let request = String::from_utf8_lossy(&buf[..n]).to_string();
                    let body = if request.starts_with("POST /token") {
                        r#"{"access_token":"token","token_type":"Bearer"}"#.to_string()
                    } else {
                        serde_json::json!({
                            "sub": osm_id.to_string(),
                            "preferred_username": osm_username,
                        })
                        .to_string()
                    };
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    socket.write_all(response.as_bytes()).await.unwrap();
                }
            }
        });
        (format!("http://{addr}"), handle)
    }

    pub(crate) fn mock_config(base_url: &str) -> OsmOAuthConfig {
        OsmOAuthConfig {
            client_id: "client-id".into(),
            client_secret: "client-secret".into(),
            redirect_uri: "https://btcmap.org/osm/callback".into(),
            authorize_url: "https://www.openstreetmap.org/oauth2/authorize".into(),
            token_url: format!("{base_url}/token"),
            userinfo_url: format!("{base_url}/userinfo"),
        }
    }

    fn build_app(
        pool_data: Data<MainPool>,
        config: Option<OsmOAuthConfig>,
    ) -> App<
        impl actix_web::dev::ServiceFactory<
            actix_web::dev::ServiceRequest,
            Config = (),
            Response = actix_web::dev::ServiceResponse<actix_web::body::BoxBody>,
            Error = actix_web::Error,
            InitError = (),
        >,
    > {
        let app = App::new()
            .app_data(pool_data)
            .service(scope("/auth").service(get_authorize).service(auth_osm));
        match config {
            Some(config) => app.app_data(Data::new(config)),
            None => app,
        }
    }

    #[actix_web::test]
    async fn authorize_returns_url_and_echoes_state() -> Result<()> {
        let app = test::init_service(build_app(
            Data::new(pool()),
            Some(mock_config("http://127.0.0.1:1")),
        ))
        .await;
        let req = TestRequest::get()
            .uri("/auth/osm/authorize?state=abc")
            .to_request();
        let res: OsmAuthorizeResponse = test::call_and_read_body_json(&app, req).await;
        let url = url::Url::parse(&res.url).unwrap();
        let params: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(params.get("state").map(String::as_str), Some("abc"));
        assert_eq!(params.get("scope").map(String::as_str), Some("openid"));
        Ok(())
    }

    #[actix_web::test]
    async fn authorize_can_request_write_api_scope() -> Result<()> {
        let app = test::init_service(build_app(
            Data::new(pool()),
            Some(mock_config("http://127.0.0.1:1")),
        ))
        .await;
        let req = TestRequest::get()
            .uri("/auth/osm/authorize?state=abc&write_api=true")
            .to_request();
        let res: OsmAuthorizeResponse = test::call_and_read_body_json(&app, req).await;
        let url = url::Url::parse(&res.url).unwrap();
        let params: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(
            params.get("scope").map(String::as_str),
            Some("openid write_api")
        );
        Ok(())
    }

    #[actix_web::test]
    async fn authorize_without_config_returns_500() -> Result<()> {
        let app = test::init_service(build_app(Data::new(pool()), None)).await;
        let req = TestRequest::get().uri("/auth/osm/authorize").to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(StatusCode::INTERNAL_SERVER_ERROR, res.status());
        Ok(())
    }

    #[actix_web::test]
    async fn sign_in_with_unknown_osm_creates_user_and_links_it() -> Result<()> {
        let pool = pool();
        let (base, server) = mock_osm_server(4242, "Mapper Name", 1).await;
        let app =
            test::init_service(build_app(Data::new(pool.clone()), Some(mock_config(&base)))).await;
        let req = TestRequest::post()
            .uri("/auth/osm")
            .set_json(serde_json::json!({ "code": "code-1" }))
            .to_request();
        let res: AuthOsmResponse = test::call_and_read_body_json(&app, req).await;
        server.await.unwrap();

        assert_eq!(4242, res.osm_id);
        assert_eq!(Some("Mapper Name".to_string()), res.osm_username);
        assert!(res
            .username
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'));
        let user = db::main::user::queries::select_by_osm_id(4242, &pool)
            .await?
            .unwrap();
        assert_eq!(user.name, res.username);
        assert_eq!(user.osm_username.as_deref(), Some("Mapper Name"));
        assert!(user.roles.contains(&Role::User));
        assert!(argon2::PasswordHash::new(&user.password).is_ok());
        let token = db::main::access_token::queries::select_by_secret(res.token, &pool).await?;
        assert_eq!(token.user_id, user.id);
        Ok(())
    }

    #[actix_web::test]
    async fn sign_in_uses_osm_username_and_appends_number_on_collision() -> Result<()> {
        let pool = pool();
        db::main::user::queries::insert("mapper", "", &pool).await?;
        let (base, server) = mock_osm_server(7, "mapper", 1).await;
        let app =
            test::init_service(build_app(Data::new(pool.clone()), Some(mock_config(&base)))).await;
        let req = TestRequest::post()
            .uri("/auth/osm")
            .set_json(serde_json::json!({ "code": "code-1" }))
            .to_request();
        let res: AuthOsmResponse = test::call_and_read_body_json(&app, req).await;
        server.await.unwrap();
        assert_eq!("mapper2", res.username);
        Ok(())
    }

    #[actix_web::test]
    async fn sign_in_with_known_osm_returns_existing_user() -> Result<()> {
        let pool = pool();
        let user = db::main::user::queries::insert_with_osm(
            "alice",
            "",
            9001,
            Some("OldName".into()),
            &[Role::User],
            &pool,
        )
        .await?;
        let (base, server) = mock_osm_server(9001, "NewName", 1).await;
        let app =
            test::init_service(build_app(Data::new(pool.clone()), Some(mock_config(&base)))).await;
        let req = TestRequest::post()
            .uri("/auth/osm")
            .set_json(serde_json::json!({ "code": "code-1" }))
            .to_request();
        let res: AuthOsmResponse = test::call_and_read_body_json(&app, req).await;
        server.await.unwrap();

        assert_eq!("alice", res.username);
        assert_eq!(Some("NewName".to_string()), res.osm_username);
        let refreshed = db::main::user::queries::select_by_id(user.id, &pool).await?;
        assert_eq!(refreshed.osm_username.as_deref(), Some("NewName"));
        assert!(argon2::PasswordHash::new(&refreshed.password).is_ok());
        let token = db::main::access_token::queries::select_by_secret(res.token, &pool).await?;
        assert_eq!(token.user_id, user.id);
        Ok(())
    }

    #[actix_web::test]
    async fn auth_without_config_returns_500() -> Result<()> {
        let app = test::init_service(build_app(Data::new(pool()), None)).await;
        let req = TestRequest::post()
            .uri("/auth/osm")
            .set_json(serde_json::json!({ "code": "code-1" }))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(StatusCode::INTERNAL_SERVER_ERROR, res.status());
        Ok(())
    }

    #[actix_web::test]
    async fn sign_in_with_missing_redirect_uri_when_unset_returns_400() -> Result<()> {
        let (base, _server) = mock_osm_server(1, "mapper", 0).await;
        let mut config = mock_config(&base);
        config.redirect_uri.clear();
        let app = test::init_service(build_app(Data::new(pool()), Some(config))).await;
        let req = TestRequest::post()
            .uri("/auth/osm")
            .set_json(serde_json::json!({ "code": "code-1" }))
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(StatusCode::BAD_REQUEST, res.status());
        Ok(())
    }

    #[actix_web::test]
    async fn concurrent_first_logins_create_exactly_one_user() -> Result<()> {
        let pool = pool();
        let identity = OsmIdentity {
            id: 555,
            username: Some("mapper".into()),
        };
        let pool_a = pool.clone();
        let pool_b = pool.clone();
        let identity_a = identity.clone();
        let identity_b = identity.clone();
        let (a, b) = tokio::join!(
            create_or_recover(&identity_a, &pool_a),
            create_or_recover(&identity_b, &pool_b),
        );
        let user_a = a.expect("first call should succeed");
        let user_b = b.expect("second call should succeed via recovery");
        assert_eq!(user_a.id, user_b.id);
        assert_eq!(user_a.osm_id, Some(555));
        assert!(user_a.roles.contains(&Role::User));
        Ok(())
    }

    #[test]
    async fn map_oauth_error_sets_expected_codes() {
        assert_eq!(
            map_oauth_error(OsmOAuthError::InvalidCode).code.to_string(),
            RestApiErrorCode::InvalidInput.to_string()
        );
        assert_eq!(
            map_oauth_error(OsmOAuthError::MissingRedirectUri)
                .code
                .to_string(),
            RestApiErrorCode::InvalidInput.to_string()
        );
        assert_eq!(
            map_oauth_error(OsmOAuthError::NotConfigured)
                .code
                .to_string(),
            RestApiErrorCode::Internal.to_string()
        );
    }
}
