use crate::db::main::MainPool;
use crate::rest::error::RestApiError;
use crate::rest::error::RestApiErrorCode;
use crate::rest::error::RestResult as Res;
use actix_web::get;
use actix_web::web::Data;
use actix_web::web::Json;
use serde::Deserialize;
use serde::Serialize;
use time::OffsetDateTime;

/// Position of the OpenStreetMap replication ingester.
///
/// `state_time` is the upstream timestamp of the last applied replication
/// file, while `updated_at` is when the local sync tip was last written. A
/// `updated_at` that keeps falling behind the current time means the mirror
/// is not making progress (stalled feed, failing fetches or an unreachable
/// upstream).
#[derive(Serialize, Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct OsmSyncTip {
    /// Feed that produced the current tip: `minute`, `hour` or `day`.
    pub feed: String,
    #[ts(type = "number")]
    pub sequence: i64,
    #[serde(with = "time::serde::rfc3339")]
    #[ts(type = "string")]
    pub state_time: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[ts(type = "string")]
    pub updated_at: OffsetDateTime,
}

#[get("/sync-tip")]
pub async fn get_sync_tip(pool: Data<MainPool>) -> Res<OsmSyncTip> {
    let tip = crate::db::main::osm_sync_tip::queries::select(&pool)
        .await
        .map_err(|_| RestApiError::database())?
        .ok_or_else(|| {
            RestApiError::new(
                RestApiErrorCode::NotFound,
                "The OSM mirror has not applied any replication file yet.",
            )
        })?;

    Ok(Json(OsmSyncTip {
        feed: tip.feed,
        sequence: tip.sequence,
        state_time: tip.state_time,
        updated_at: tip.updated_at,
    }))
}

#[cfg(test)]
mod test {
    use crate::db::main::test::pool;
    use crate::Result;
    use actix_web::http::StatusCode;
    use actix_web::test::TestRequest;
    use actix_web::web::Data;
    use actix_web::{test, App};
    use time::macros::datetime;

    #[test]
    async fn get_sync_tip_returns_not_found_before_initialization() -> Result<()> {
        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool()))
                .service(super::get_sync_tip),
        )
        .await;
        let req = TestRequest::get().uri("/sync-tip").to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(StatusCode::NOT_FOUND, res.status());
        Ok(())
    }

    #[test]
    async fn get_sync_tip_returns_current_tip() -> Result<()> {
        let pool = pool();
        crate::db::main::osm_sync_tip::queries::upsert(
            "minute",
            7411426,
            datetime!(2026-12-12 03:41:46 UTC),
            &pool,
        )
        .await?;

        let app = test::init_service(
            App::new()
                .app_data(Data::new(pool))
                .service(super::get_sync_tip),
        )
        .await;
        let req = TestRequest::get().uri("/sync-tip").to_request();
        let tip: super::OsmSyncTip = test::call_and_read_body_json(&app, req).await;

        assert_eq!("minute", tip.feed);
        assert_eq!(7411426, tip.sequence);
        assert_eq!(datetime!(2026-12-12 03:41:46 UTC), tip.state_time);
        Ok(())
    }
}
