//! `GET /api/v1/search` handler: parse → build → send → map. No logic of its own.

use std::time::Instant;

use axum::Json;
use axum::extract::{RawQuery, State};
use elasticsearch::SearchParts;

use super::response::SearchResponse;
use super::{params, query, response, send_es};
use crate::api::AppState;
use crate::api::error::ApiError;
use crate::es::ALIAS;

pub async fn search(
    State(state): State<AppState>,
    RawQuery(raw): RawQuery,
) -> Result<Json<SearchResponse>, ApiError> {
    let started = Instant::now();
    let params = params::parse_query(raw.as_deref())?;
    let body = query::build_search(&params);

    let request = state
        .es
        .search(SearchParts::Index(&[ALIAS]))
        .body(body)
        .send();
    let (status, es_body) = send_es(request).await?;
    if !(200..300).contains(&status) {
        return Err(ApiError::from_es_status(status, &es_body.to_string()));
    }
    let result = response::map_search(&es_body, &params)?;

    // C6: one info line per request; the query text only at debug.
    tracing::debug!(q = params.q.as_deref().unwrap_or(""), "search query");
    tracing::info!(
        path = "/api/v1/search",
        hits = result.total,
        ms = started.elapsed().as_millis() as u64,
        "search"
    );
    Ok(Json(result))
}
