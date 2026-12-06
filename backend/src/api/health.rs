//! `GET /api/health`: API status plus Elasticsearch status. 200 only when ES is ok.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use serde::Serialize;

use super::AppState;
use crate::es::{self, EsHealth};

#[derive(Debug, Serialize)]
pub struct ApiStatus {
    pub status: &'static str,
    pub version: &'static str,
}

#[derive(Debug, Serialize)]
pub struct HealthBody {
    pub api: ApiStatus,
    pub elasticsearch: EsHealth,
}

pub fn status_code(es: &EsHealth) -> StatusCode {
    if es.is_ok() {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    }
}

pub async fn health(State(state): State<AppState>) -> (StatusCode, Json<HealthBody>) {
    let es = es::check_health(&state.es).await;
    let body = HealthBody {
        api: ApiStatus {
            status: "ok",
            version: env!("CARGO_PKG_VERSION"),
        },
        elasticsearch: es,
    };
    (status_code(&body.elasticsearch), Json(body))
}
