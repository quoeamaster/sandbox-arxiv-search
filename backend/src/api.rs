//! REST API. Every route lives under `/api` so it never collides with static files.
//! Public routes are versioned under `/api/v1` (hub Q15); `/api/health` stays unversioned.

pub mod error;
pub mod health;
pub mod v1;

use axum::Router;
use axum::http::{HeaderValue, Method};
use axum::routing::get;
use elasticsearch::Elasticsearch;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::trace::TraceLayer;

#[derive(Clone)]
pub struct AppState {
    pub es: Elasticsearch,
    /// Origins allowed by CORS (`CORS_ORIGINS`, hub Q17). Empty = no CORS layer.
    pub cors_origins: Vec<HeaderValue>,
}

impl AppState {
    /// State without CORS.
    pub fn new(es: Elasticsearch) -> Self {
        Self {
            es,
            cors_origins: Vec::new(),
        }
    }
}

pub fn router(state: AppState) -> Router {
    let cors = cors_layer(&state.cors_origins);
    let router = Router::new()
        .route("/api/health", get(health::health))
        .merge(v1::routes())
        .with_state(state)
        .layer(TraceLayer::new_for_http());
    match cors {
        Some(layer) => router.layer(layer),
        None => router,
    }
}

/// Read-only API: only GET (plus the OPTIONS preflight) from the listed origins.
fn cors_layer(origins: &[HeaderValue]) -> Option<CorsLayer> {
    if origins.is_empty() {
        return None;
    }
    Some(
        CorsLayer::new()
            .allow_origin(AllowOrigin::list(origins.iter().cloned()))
            .allow_methods([Method::GET, Method::OPTIONS]),
    )
}
