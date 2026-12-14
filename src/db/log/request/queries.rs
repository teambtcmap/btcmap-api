use super::super::LogPool;
use super::blocking_queries;
use super::blocking_queries::{
    DailyInfraReport, InsertArgs, PlatformUniqueIps24h, RequestCounts, TopClientsReport,
    TopRestApiCall, TopRpcMethod, TopUser, TopUserAgent,
};
use crate::db::log::request::schema::Request;
use crate::Result;
use time::OffsetDateTime;

pub async fn insert(args: InsertArgs, pool: &LogPool) -> Result<()> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::insert(args, conn))
        .await?
}

#[allow(dead_code)]
pub async fn select_latest(minutes: i64, pool: &LogPool) -> Result<Vec<Request>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_latest(minutes, conn))
        .await?
}

#[allow(dead_code)]
pub async fn select_count_since(since: OffsetDateTime, pool: &LogPool) -> Result<i64> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_count_since(since, conn))
        .await?
}

pub async fn select_counts_since(
    d1: OffsetDateTime,
    d7: OffsetDateTime,
    d30: OffsetDateTime,
    pool: &LogPool,
) -> Result<RequestCounts> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_counts_since(d1, d7, d30, conn))
        .await?
}

pub async fn select_daily_infra_report(pool: &LogPool) -> Result<DailyInfraReport> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_daily_infra_report(conn))
        .await?
}

pub async fn select_top_user_agents(pool: &LogPool) -> Result<Vec<TopUserAgent>> {
    pool.get()
        .await?
        .interact(|conn| blocking_queries::select_top_user_agents(conn))
        .await?
}

pub async fn select_top_rpc_methods(
    since: OffsetDateTime,
    pool: &LogPool,
) -> Result<Vec<TopRpcMethod>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_top_rpc_methods(since, conn))
        .await?
}

pub async fn select_top_rest_api_calls(
    since: OffsetDateTime,
    pool: &LogPool,
) -> Result<Vec<TopRestApiCall>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_top_rest_api_calls(since, conn))
        .await?
}

pub async fn select_top_clients(pool: &LogPool) -> Result<TopClientsReport> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_top_clients(conn))
        .await?
}

pub async fn select_top_users(since: OffsetDateTime, pool: &LogPool) -> Result<Vec<TopUser>> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_top_users(since, conn))
        .await?
}

pub async fn select_platform_unique_ips_24h(pool: &LogPool) -> Result<PlatformUniqueIps24h> {
    pool.get()
        .await?
        .interact(move |conn| blocking_queries::select_platform_unique_ips_24h(conn))
        .await?
}
