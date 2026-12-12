//! Elasticsearch client layer: one shared client built from `ES_URL`, plus health checks.

pub mod client;
pub mod health;

pub use client::{ALIAS, EsError, build_client};
pub use health::{ClusterStatus, EsHealth, EsStatus, HEALTH_TIMEOUT, check_health, fetch_health};
