//! `/api/v1`: read-only search over the alias `arxiv` (sub-PRD #4, hub Q15).
//! Pure logic lives in `params`, `query` and `response`; `search` and `papers` do the I/O.

mod papers;
pub mod params;
pub mod query;
pub mod response;
mod search;

use std::future::Future;
use std::time::Duration;

use axum::Router;
use axum::routing::get;
use serde_json::Value;

use super::AppState;
use super::error::ApiError;
use crate::es::EsError;

/// Time limit for each ES call (C2); past it the API answers 503.
pub const ES_TIMEOUT: Duration = Duration::from_secs(10);

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/search", get(search::search))
        // `{*id}` takes the rest of the path, so old-style ids like `math-ph/0002004` work (E8).
        .route("/api/v1/papers/{*id}", get(papers::paper))
}

/// Sends one ES request with [`ES_TIMEOUT`] and returns `(status, body)`.
/// Transport errors and timeouts become 503 (E10).
async fn send_es(
    request: impl Future<Output = Result<elasticsearch::http::response::Response, elasticsearch::Error>>,
) -> Result<(u16, Value), ApiError> {
    let response = tokio::time::timeout(ES_TIMEOUT, request)
        .await
        .map_err(|_| EsError::Timeout(ES_TIMEOUT))?
        .map_err(EsError::from)?;
    let status = response.status_code().as_u16();
    let body = tokio::time::timeout(ES_TIMEOUT, response.json::<Value>())
        .await
        .map_err(|_| EsError::Timeout(ES_TIMEOUT))?
        .map_err(EsError::from)?;
    Ok((status, body))
}
