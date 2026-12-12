//! `GET /api/v1/papers/{*id}` handler: the full document, or 404 (E9).

use std::time::Instant;

use axum::Json;
use axum::extract::{Path, State};
use elasticsearch::GetParts;
use serde_json::Value;

use super::{response, send_es};
use crate::api::AppState;
use crate::api::error::ApiError;
use crate::es::ALIAS;

pub async fn paper(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let started = Instant::now();
    let request = state.es.get(GetParts::IndexId(ALIAS, &id)).send();
    let (status, body) = send_es(request).await?;
    let not_found = || ApiError::NotFound(format!("paper `{id}` not found"));
    let result = match status {
        200 if body["found"] == true => response::map_paper(&body),
        // 404 is both "no such doc" and "no such index"; neither has the paper.
        200 | 404 => Err(not_found()),
        _ => Err(ApiError::from_es_status(status, &body.to_string())),
    };
    tracing::info!(
        path = "/api/v1/papers",
        found = result.is_ok(),
        ms = started.elapsed().as_millis() as u64,
        "paper"
    );
    result.map(Json)
}
