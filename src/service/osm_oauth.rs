use crate::service::http;
use reqwest::StatusCode;
use serde::Deserialize;
use std::env;
use std::fmt::{Display, Formatter};
use url::Url;

pub const DEFAULT_AUTHORIZE_URL: &str = "https://www.openstreetmap.org/oauth2/authorize";
pub const DEFAULT_TOKEN_URL: &str = "https://www.openstreetmap.org/oauth2/token";
pub const DEFAULT_USERINFO_URL: &str = "https://www.openstreetmap.org/oauth2/userinfo";

/// Scope required to read the signed-in user's OSM id and username from the
/// userinfo endpoint.
pub const SCOPE: &str = "openid";

/// Scope requested when the client also needs to edit OpenStreetMap on the
/// user's behalf (e.g. bumping check dates from the issues screen).
pub const SCOPE_WRITE_API: &str = "openid write_api";

/// Identifies this application to OSM while still allowing callers to inject
/// a different User-Agent in tests.
const USER_AGENT: &str = "btcmap-api/0.1 (https://btcmap.org)";

/// Configuration for the OpenStreetMap OAuth 2.0 / OpenID Connect flow.
///
/// The client id/secret belong to the BTC Map OAuth application registered at
/// <https://www.openstreetmap.org/oauth2/applications>. They are read from the
/// environment at startup so deployments can rotate them without a database
/// migration. The endpoint URLs can be overridden too, which is useful for
/// the OSM development server (`master.apis.dev.openstreetmap.org`) and tests.
#[derive(Clone, Debug)]
pub struct OsmOAuthConfig {
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
    pub authorize_url: String,
    pub token_url: String,
    pub userinfo_url: String,
}

impl OsmOAuthConfig {
    pub fn from_env() -> Self {
        fn non_empty(name: &str) -> Option<String> {
            env::var(name).ok().filter(|value| !value.is_empty())
        }

        let client_id = non_empty("BTCMAP_OSM_CLIENT_ID")
            .or_else(|| non_empty("OSM_CLIENT_ID"))
            .unwrap_or_default();
        let client_secret = non_empty("BTCMAP_OSM_CLIENT_SECRET")
            .or_else(|| non_empty("OSM_CLIENT_SECRET"))
            .unwrap_or_default();
        let redirect_uri = non_empty("BTCMAP_OSM_REDIRECT_URI")
            .or_else(|| non_empty("OSM_REDIRECT_URI"))
            .unwrap_or_default();
        let authorize_url = non_empty("BTCMAP_OSM_AUTHORIZE_URL")
            .unwrap_or_else(|| DEFAULT_AUTHORIZE_URL.to_string());
        let token_url =
            non_empty("BTCMAP_OSM_TOKEN_URL").unwrap_or_else(|| DEFAULT_TOKEN_URL.to_string());
        let userinfo_url = non_empty("BTCMAP_OSM_USERINFO_URL")
            .unwrap_or_else(|| DEFAULT_USERINFO_URL.to_string());

        Self {
            client_id,
            client_secret,
            redirect_uri,
            authorize_url,
            token_url,
            userinfo_url,
        }
    }

    /// True when the server has the credentials needed to exchange an OAuth
    /// authorization code. `redirect_uri` may be supplied per request, so it
    /// is not required here.
    pub fn is_configured(&self) -> bool {
        !self.client_id.is_empty() && !self.client_secret.is_empty()
    }

    /// Builds the URL a browser should be sent to in order to authorize the
    /// application. `state` is passed through verbatim for the client to
    /// verify on callback.
    pub fn authorize_url(&self, state: Option<&str>) -> Result<String, OsmOAuthError> {
        self.authorize_url_with_scope(state, SCOPE)
    }

    /// Like [Self::authorize_url], requesting [scope] from OpenStreetMap.
    pub fn authorize_url_with_scope(
        &self,
        state: Option<&str>,
        scope: &str,
    ) -> Result<String, OsmOAuthError> {
        if self.client_id.is_empty() || self.redirect_uri.is_empty() {
            return Err(OsmOAuthError::NotConfigured);
        }
        let mut url = Url::parse(&self.authorize_url)
            .map_err(|e| OsmOAuthError::Upstream(format!("invalid authorize URL: {e}")))?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs
                .append_pair("response_type", "code")
                .append_pair("client_id", &self.client_id)
                .append_pair("redirect_uri", &self.redirect_uri)
                .append_pair("scope", scope);
            if let Some(state) = state {
                pairs.append_pair("state", state);
            }
        }
        Ok(url.into())
    }

    /// Exchanges an authorization code for an OSM access token and resolves
    /// the authorizing OSM user through the OIDC userinfo endpoint.
    pub async fn exchange_code(
        &self,
        code: &str,
        redirect_uri: Option<&str>,
        code_verifier: Option<&str>,
    ) -> Result<OsmTokenExchange, OsmOAuthError> {
        if !self.is_configured() {
            return Err(OsmOAuthError::NotConfigured);
        }
        let redirect_uri = redirect_uri
            .filter(|value| !value.is_empty())
            .or(if self.redirect_uri.is_empty() {
                None
            } else {
                Some(self.redirect_uri.as_str())
            })
            .ok_or(OsmOAuthError::MissingRedirectUri)?;
        if code.is_empty() {
            return Err(OsmOAuthError::InvalidCode);
        }

        let client = http::client_with_timeout_and_user_agent(http::DEFAULT_TIMEOUT, USER_AGENT)
            .map_err(|e| OsmOAuthError::Upstream(e.to_string()))?;

        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("client_id", self.client_id.as_str()),
            ("client_secret", self.client_secret.as_str()),
        ];
        if let Some(verifier) = code_verifier.filter(|value| !value.is_empty()) {
            form.push(("code_verifier", verifier));
        }

        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form)
            .finish();
        let token_response = client
            .post(&self.token_url)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(body)
            .send()
            .await
            .map_err(|e| OsmOAuthError::Upstream(format!("token request failed: {e}")))?;

        let status = token_response.status();
        if !status.is_success() {
            let body = token_response.text().await.unwrap_or_default();
            if status == StatusCode::BAD_REQUEST || status == StatusCode::UNAUTHORIZED {
                let oauth_error = serde_json::from_str::<serde_json::Value>(&body)
                    .ok()
                    .and_then(|value| value["error"].as_str().map(String::from));
                if !matches!(
                    oauth_error.as_deref(),
                    Some("invalid_client") | Some("unauthorized_client") | Some("invalid_scope")
                ) {
                    return Err(OsmOAuthError::InvalidCode);
                }
            }
            return Err(OsmOAuthError::Upstream(format!(
                "token endpoint returned {status}: {body}"
            )));
        }

        #[derive(Deserialize)]
        struct TokenResponse {
            access_token: String,
        }

        let token: TokenResponse = token_response
            .json()
            .await
            .map_err(|e| OsmOAuthError::Upstream(format!("invalid token response: {e}")))?;
        if token.access_token.is_empty() {
            return Err(OsmOAuthError::Upstream(
                "token response did not include an access token".to_string(),
            ));
        }
        let access_token = token.access_token;

        let userinfo_response = client
            .get(&self.userinfo_url)
            .bearer_auth(&access_token)
            .send()
            .await
            .map_err(|e| OsmOAuthError::Upstream(format!("userinfo request failed: {e}")))?;

        let status = userinfo_response.status();
        if !status.is_success() {
            let body = userinfo_response.text().await.unwrap_or_default();
            return Err(OsmOAuthError::Upstream(format!(
                "userinfo endpoint returned {status}: {body}"
            )));
        }

        #[derive(Deserialize)]
        struct UserInfo {
            sub: serde_json::Value,
            #[serde(alias = "username", alias = "display_name")]
            preferred_username: Option<String>,
        }

        let userinfo: UserInfo = userinfo_response
            .json()
            .await
            .map_err(|e| OsmOAuthError::Upstream(format!("invalid userinfo response: {e}")))?;
        let osm_id = parse_subject(&userinfo.sub).ok_or_else(|| {
            OsmOAuthError::Upstream("userinfo response did not contain a valid user id".to_string())
        })?;
        let username = userinfo
            .preferred_username
            .map(|name| crate::service::nostr::clean_name(&name))
            .filter(|name| !name.is_empty());

        Ok(OsmTokenExchange {
            identity: OsmIdentity {
                id: osm_id,
                username,
            },
            access_token,
        })
    }
}

/// Parses the OIDC `sub` claim into an OSM numeric user id. OSM encodes it as
/// a decimal string; some mock/proxy setups may use a JSON number.
fn parse_subject(value: &serde_json::Value) -> Option<i64> {
    let id = match value {
        serde_json::Value::String(s) => s.parse::<i64>().ok()?,
        serde_json::Value::Number(n) => n.as_i64()?,
        _ => return None,
    };
    (id > 0).then_some(id)
}

/// The OpenStreetMap identity returned by the OAuth userinfo endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OsmIdentity {
    pub id: i64,
    pub username: Option<String>,
}

/// The OAuth exchange result: the OSM identity plus the access token the
/// client can use to edit OSM directly on the user's behalf.
pub struct OsmTokenExchange {
    pub identity: OsmIdentity,
    pub access_token: String,
}

impl std::fmt::Debug for OsmTokenExchange {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OsmTokenExchange")
            .field("identity", &self.identity)
            .field("access_token", &"<redacted>")
            .finish()
    }
}

#[derive(Debug)]
pub enum OsmOAuthError {
    NotConfigured,
    MissingRedirectUri,
    InvalidCode,
    Upstream(String),
}

impl Display for OsmOAuthError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotConfigured => write!(f, "OpenStreetMap OAuth is not configured"),
            Self::MissingRedirectUri => write!(f, "redirect_uri is required"),
            Self::InvalidCode => write!(f, "invalid OpenStreetMap authorization code"),
            Self::Upstream(err) => write!(f, "OpenStreetMap OAuth failed: {err}"),
        }
    }
}

impl std::error::Error for OsmOAuthError {}

#[cfg(test)]
mod test {
    use super::*;

    fn config() -> OsmOAuthConfig {
        OsmOAuthConfig {
            client_id: "client-id".into(),
            client_secret: "client-secret".into(),
            redirect_uri: "https://btcmap.org/osm/callback".into(),
            authorize_url: DEFAULT_AUTHORIZE_URL.into(),
            token_url: DEFAULT_TOKEN_URL.into(),
            userinfo_url: DEFAULT_USERINFO_URL.into(),
        }
    }

    #[test]
    fn authorize_url_contains_required_parameters() {
        let url = Url::parse(&config().authorize_url(Some("xyz")).unwrap()).unwrap();
        let params: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(
            params.get("response_type").map(String::as_str),
            Some("code")
        );
        assert_eq!(
            params.get("client_id").map(String::as_str),
            Some("client-id")
        );
        assert_eq!(
            params.get("redirect_uri").map(String::as_str),
            Some("https://btcmap.org/osm/callback")
        );
        assert_eq!(params.get("scope").map(String::as_str), Some("openid"));
        assert_eq!(params.get("state").map(String::as_str), Some("xyz"));
    }

    #[test]
    fn authorize_url_can_request_write_api_scope() {
        let url = Url::parse(
            &config()
                .authorize_url_with_scope(Some("xyz"), SCOPE_WRITE_API)
                .unwrap(),
        )
        .unwrap();
        let params: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(
            params.get("scope").map(String::as_str),
            Some("openid write_api")
        );
    }

    #[test]
    fn parse_subject_accepts_string_and_number_and_rejects_non_positive() {
        assert_eq!(parse_subject(&serde_json::json!("123")), Some(123));
        assert_eq!(parse_subject(&serde_json::json!(456)), Some(456));
        assert_eq!(parse_subject(&serde_json::json!("0")), None);
        assert_eq!(parse_subject(&serde_json::json!("abc")), None);
        assert_eq!(parse_subject(&serde_json::json!(null)), None);
    }

    #[actix_web::test]
    async fn exchange_code_calls_token_and_userinfo_endpoints() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut requests = Vec::new();
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap();
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                requests.push(request.clone());
                let body = if request.starts_with("POST /token") {
                    r#"{"access_token":"osm-token","token_type":"Bearer"}"#
                } else {
                    r#"{"sub":"12345","preferred_username":"mapper"}"#
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            }
            requests
        });

        let mut cfg = config();
        cfg.token_url = format!("http://{addr}/token");
        cfg.userinfo_url = format!("http://{addr}/userinfo");
        let exchange = cfg
            .exchange_code("code-1", None, Some("verifier"))
            .await
            .unwrap();
        assert_eq!(
            exchange.identity,
            OsmIdentity {
                id: 12345,
                username: Some("mapper".into()),
            }
        );
        assert_eq!("osm-token", exchange.access_token);

        let requests = server.await.unwrap();
        assert!(requests[0].starts_with("POST /token"));
        assert!(requests[0].contains("grant_type=authorization_code"));
        assert!(requests[0].contains("code=code-1"));
        assert!(requests[0].contains("redirect_uri=https%3A%2F%2Fbtcmap.org%2Fosm%2Fcallback"));
        assert!(requests[0].contains("client_id=client-id"));
        assert!(requests[0].contains("client_secret=client-secret"));
        assert!(requests[0].contains("code_verifier=verifier"));
        assert!(requests[1].starts_with("GET /userinfo"));
        assert!(requests[1]
            .to_ascii_lowercase()
            .contains("authorization: bearer osm-token"));
    }

    #[actix_web::test]
    async fn exchange_code_maps_token_bad_request_to_invalid_code() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = socket.read(&mut buf).await.unwrap();
            let body = r#"{"error":"invalid_grant"}"#;
            let response = format!(
                "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });

        let mut cfg = config();
        cfg.token_url = format!("http://{addr}/token");
        let err = cfg.exchange_code("bad", None, None).await.unwrap_err();
        assert!(matches!(err, OsmOAuthError::InvalidCode));
    }

    #[actix_web::test]
    async fn unconfigured_config_refuses_requests() {
        let cfg = OsmOAuthConfig {
            client_id: String::new(),
            client_secret: String::new(),
            redirect_uri: String::new(),
            authorize_url: DEFAULT_AUTHORIZE_URL.into(),
            token_url: DEFAULT_TOKEN_URL.into(),
            userinfo_url: DEFAULT_USERINFO_URL.into(),
        };
        assert!(!cfg.is_configured());
        assert!(matches!(
            cfg.authorize_url(None),
            Err(OsmOAuthError::NotConfigured)
        ));
        assert!(matches!(
            cfg.exchange_code("code", Some("https://example.test/cb"), None)
                .await,
            Err(OsmOAuthError::NotConfigured)
        ));
    }
}
