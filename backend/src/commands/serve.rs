//! `arxiv-search serve`: REST API on `BIND_ADDR`, with graceful shutdown.

use std::net::SocketAddr;
use std::time::Duration;

use anyhow::Context;
use axum::http::HeaderValue;
use elasticsearch::Elasticsearch;
use tokio::net::TcpListener;
use tokio::time::Instant;

use crate::api::{self, AppState};
use crate::config::Config;
use crate::es::{self, EsStatus};

/// Retry interval and total time for the startup wait on Elasticsearch.
const ES_RETRY_EVERY: Duration = Duration::from_secs(2);
const ES_WAIT_MAX: Duration = Duration::from_secs(60);

pub async fn run(
    config: &Config,
    bind: SocketAddr,
    cors_origins: Vec<HeaderValue>,
) -> anyhow::Result<()> {
    let client =
        es::build_client(&config.es_url).context("cannot build the Elasticsearch client")?;
    let listener = TcpListener::bind(bind)
        .await
        .with_context(|| format!("cannot listen on {bind}"))?;
    tracing::info!(
        addr = %listener.local_addr()?,
        es_url = %config.es_url,
        "arxiv-search API listening"
    );
    if cors_origins.is_empty() {
        tracing::info!("CORS disabled (CORS_ORIGINS not set)");
    } else {
        let origins: Vec<&str> = cors_origins
            .iter()
            .filter_map(|o| o.to_str().ok())
            .collect();
        tracing::info!(origins = ?origins, "CORS enabled");
    }

    tokio::spawn(wait_for_es(client.clone()));

    axum::serve(
        listener,
        api::router(AppState {
            es: client,
            cors_origins,
        }),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .context("server error")?;
    tracing::info!("server stopped");
    Ok(())
}

/// ES can take 10 s or more to start: don't block the server, just log when it's reachable.
async fn wait_for_es(client: Elasticsearch) {
    let deadline = Instant::now() + ES_WAIT_MAX;
    let mut warned = false;
    loop {
        let health = es::check_health(&client).await;
        match health.status {
            EsStatus::Ok => {
                tracing::info!(
                    cluster_status = ?health.cluster_status,
                    version = health.version.as_deref().unwrap_or("?"),
                    "Elasticsearch is reachable"
                );
                return;
            }
            EsStatus::Error => {
                tracing::warn!("Elasticsearch is reachable but the cluster is red");
                return;
            }
            EsStatus::Unavailable if !warned => {
                tracing::warn!(
                    "Elasticsearch is not reachable yet; /api/health returns 503 until it is"
                );
                warned = true;
            }
            EsStatus::Unavailable => {}
        }
        if Instant::now() >= deadline {
            tracing::warn!(
                "Elasticsearch still not reachable after {}s; stopped waiting",
                ES_WAIT_MAX.as_secs()
            );
            return;
        }
        tokio::time::sleep(ES_RETRY_EVERY).await;
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("shutdown signal received, finishing in-flight requests");
}
