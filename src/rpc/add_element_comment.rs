use crate::{
    db::{self},
    Result,
};
use deadpool_sqlite::Pool;
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
pub struct Params {
    pub element_id: i64,
    pub comment: String,
    #[serde(default)]
    pub anonymous: Option<bool>,
}

#[derive(Serialize)]
pub struct Res {
    pub id: i64,
}

pub async fn run(params: Params, user_id: Option<i64>, pool: &Pool) -> Result<Res> {
    let element = db::main::element::queries::select_by_id(params.element_id, pool).await?;
    let anonymous = params.anonymous.unwrap_or(true);
    let comment = db::main::element_comment::queries::insert(
        element.id,
        &params.comment,
        user_id,
        anonymous,
        pool,
    )
    .await?;
    Ok(Res { id: comment.id })
}
