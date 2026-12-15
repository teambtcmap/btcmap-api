use crate::db::log::request::blocking_queries::InsertArgs;
use crate::db::{self, log::LogPool};
use actix_http::h1;
use actix_web::{
    dev::{self, forward_ready, Payload, Service, ServiceRequest, ServiceResponse, Transform},
    web::{Bytes, Data},
    Error, HttpMessage,
};
use futures_util::future::LocalBoxFuture;
use std::{
    future::{ready, Ready},
    rc::Rc,
    time::Instant,
};

/// Inserted into the request extensions by handlers (or auth extractors)
/// once a request has been authenticated. The logging middleware reads it
/// back to record `user_id` in the `request` table.
#[derive(Clone, Copy)]
pub struct AuthenticatedUser(pub i64);

pub struct Log;

impl<S: 'static, B> Transform<S, ServiceRequest> for Log
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = actix_web::Error>,
    S::Future: 'static,
    B: 'static,
{
    type Response = ServiceResponse<B>;
    type Error = Error;
    type InitError = ();
    type Transform = LogMiddleware<S>;
    type Future = Ready<Result<Self::Transform, Self::InitError>>;

    fn new_transform(&self, service: S) -> Self::Future {
        ready(Ok(LogMiddleware {
            service: Rc::new(service),
        }))
    }
}

pub struct LogMiddleware<S> {
    service: Rc<S>,
}

impl<S, B> Service<ServiceRequest> for LogMiddleware<S>
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    S::Future: 'static,
    B: 'static,
{
    type Response = ServiceResponse<B>;
    type Error = Error;
    type Future = LocalBoxFuture<'static, Result<Self::Response, Self::Error>>;

    forward_ready!(service);

    fn call(&self, mut req: ServiceRequest) -> Self::Future {
        let svc = self.service.clone();

        let pool = req
            .app_data::<Data<LogPool>>()
            .map(|d| d.get_ref().clone())
            .unwrap_or_else(|| panic!("Log pool not configured"));

        Box::pin(async move {
            let started_at = Instant::now();
            let body = match req.extract::<Bytes>().await {
                Ok(body) => body,
                Err(err) => {
                    tracing::warn!(error = %err, "log middleware failed to extract request body");
                    return Err(err);
                }
            };
            let body_str = body.clone();
            let body_str = str::from_utf8(&body_str).ok().map(redact_sensitive_fields);
            req.set_payload(bytes_to_payload(body));
            let res = svc.call(req).await?;
            let time_ns = Instant::now().duration_since(started_at).as_nanos();
            let addr = res
                .request()
                .connection_info()
                .realip_remote_addr()
                .map(|s| s.to_owned());
            let user_agent = res
                .request()
                .headers()
                .get("User-Agent")
                .and_then(|h| h.to_str().ok())
                .map(|s| s.to_owned());
            let user_id = res
                .request()
                .extensions()
                .get::<AuthenticatedUser>()
                .map(|u| u.0);
            let path = res.request().path().to_owned();
            let method = res.request().method().as_str().to_owned();
            let query = res.request().uri().query();
            let response_code = res.status().as_u16() as i64;
            let Some(addr) = addr else {
                return Ok(res);
            };
            let args = InsertArgs {
                ip: addr,
                user_agent,
                user_id,
                method,
                path,
                query: query.map(ToString::to_string),
                body: body_str,
                response_code,
                processing_time_ns: time_ns as i64,
            };
            // Request logging must never break the request it describes. Write
            // it in the background instead of awaiting it here: the log db is
            // shared with maintenance jobs (e.g. the daily trim), and a busy
            // writer used to stall every response for `busy_timeout` and then
            // turn successful requests into 500s.
            actix_web::rt::spawn(async move {
                if let Err(err) = db::log::request::queries::insert(args, &pool).await {
                    tracing::warn!(error = %err, "failed to write request log");
                }
            });
            Ok(res)
        })
    }
}

fn bytes_to_payload(buf: Bytes) -> Payload {
    let (_, mut pl) = h1::Payload::create(true);
    pl.unread_data(buf);
    dev::Payload::from(pl)
}

/// Replaces password fields in a JSON request body with a marker before it is
/// written to the request log. Sign-in, sign-up and password-change requests
/// carry credentials in their bodies, and the log stores bodies verbatim; the
/// rest of the body (such as a JSON-RPC `method`) is preserved.
fn redact_sensitive_fields(body: &str) -> String {
    fn redact(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(map) => {
                for (key, value) in map.iter_mut() {
                    if matches!(key.as_str(), "password" | "old_password" | "new_password") {
                        *value = serde_json::Value::String("[redacted]".to_string());
                    } else {
                        redact(value);
                    }
                }
            }
            serde_json::Value::Array(items) => {
                for value in items {
                    redact(value);
                }
            }
            _ => {}
        }
    }

    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(body) else {
        return body.to_string();
    };
    redact(&mut value);
    value.to_string()
}

#[cfg(test)]
mod test {
    use super::redact_sensitive_fields;

    #[test]
    fn redacts_password_fields_from_json_bodies() {
        let body = r#"{"jsonrpc":"2.0","method":"signin","params":{"username":"satoshi","password":"pässwörd","label":"web"},"id":1}"#;
        let redacted = redact_sensitive_fields(body);
        assert!(!redacted.contains("pässwörd"));
        assert!(redacted.contains(r#""password":"[redacted]""#));
        assert!(redacted.contains(r#""method":"signin""#));
        assert!(redacted.contains(r#""username":"satoshi""#));
    }

    #[test]
    fn redacts_old_and_new_passwords() {
        let body = r#"{"old_password":"old","new_password":"new"}"#;
        let redacted = redact_sensitive_fields(body);
        assert_eq!(
            redacted,
            r#"{"old_password":"[redacted]","new_password":"[redacted]"}"#
        );
    }

    #[test]
    fn leaves_non_json_bodies_unchanged() {
        assert_eq!(redact_sensitive_fields("not json"), "not json");
    }
}
