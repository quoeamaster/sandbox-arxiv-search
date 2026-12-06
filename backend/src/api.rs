//! REST API. Every route lives under `/api` so it never collides with static files.

pub mod health;

use axum::Router;
use axum::routing::get;
use elasticsearch::Elasticsearch;
use tower_http::trace::TraceLayer;

#[derive(Clone)]
pub struct AppState {
    pub es: Elasticsearch,
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health::health))
        .with_state(state)
        .layer(TraceLayer::new_for_http())
}
