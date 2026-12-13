use crate::Result;
use std::time::Duration;

/// Default timeout for outbound HTTP calls.
///
/// Every external call must be bounded. Without one, a peer that accepts the
/// connection but never answers keeps a sync (or an RPC handler) alive for as
/// long as the socket survives — we have seen a single `sync_submitted_places`
/// run for 47 minutes because of an untimed Gitea request.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

pub fn client() -> Result<reqwest::Client> {
    client_with_timeout(DEFAULT_TIMEOUT)
}

pub fn client_with_timeout(timeout: Duration) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().timeout(timeout).build()?)
}

/// Same as [`client_with_timeout`], but sends an explicit `User-Agent`.
/// OSMF asks services to identify their application; reqwest sends none by
/// default.
pub fn client_with_timeout_and_user_agent(
    timeout: Duration,
    user_agent: &str,
) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .timeout(timeout)
        .user_agent(user_agent)
        .build()?)
}
