//! Cluster health checks used by `GET /api/health`.

use std::time::Duration;

use elasticsearch::Elasticsearch;
use elasticsearch::cluster::ClusterHealthParts;
use serde::{Deserialize, Serialize};

use super::client::EsError;

/// How long a health check may take before ES counts as unavailable.
pub const HEALTH_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClusterStatus {
    Green,
    Yellow,
    Red,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EsStatus {
    /// Reachable and the cluster is green or yellow.
    Ok,
    /// Not reachable, or no answer within [`HEALTH_TIMEOUT`].
    Unavailable,
    /// Reachable, but the cluster is red.
    Error,
}

/// The `elasticsearch` part of `GET /api/health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EsHealth {
    pub status: EsStatus,
    pub cluster_status: Option<ClusterStatus>,
    pub version: Option<String>,
}

impl EsHealth {
    /// Yellow counts as ok: unassigned replicas are normal on a single node.
    pub fn from_cluster(cluster_status: ClusterStatus, version: String) -> Self {
        let status = match cluster_status {
            ClusterStatus::Green | ClusterStatus::Yellow => EsStatus::Ok,
            ClusterStatus::Red => EsStatus::Error,
        };
        Self {
            status,
            cluster_status: Some(cluster_status),
            version: Some(version),
        }
    }

    pub fn unavailable() -> Self {
        Self {
            status: EsStatus::Unavailable,
            cluster_status: None,
            version: None,
        }
    }

    pub fn is_ok(&self) -> bool {
        self.status == EsStatus::Ok
    }
}

#[derive(Deserialize)]
struct InfoResponse {
    version: InfoVersion,
}

#[derive(Deserialize)]
struct InfoVersion {
    number: String,
}

#[derive(Deserialize)]
struct HealthResponse {
    status: ClusterStatus,
}

/// Cluster status and server version, or an error if ES is unreachable or misbehaves.
pub async fn fetch_health(client: &Elasticsearch) -> Result<(ClusterStatus, String), EsError> {
    let call = async {
        let info: InfoResponse = client
            .info()
            .send()
            .await?
            .error_for_status_code()?
            .json()
            .await?;
        let health: HealthResponse = client
            .cluster()
            .health(ClusterHealthParts::None)
            .send()
            .await?
            .error_for_status_code()?
            .json()
            .await?;
        Ok::<_, EsError>((health.status, info.version.number))
    };
    tokio::time::timeout(HEALTH_TIMEOUT, call)
        .await
        .map_err(|_| EsError::Timeout(HEALTH_TIMEOUT))?
}

/// Never fails: any error maps to [`EsStatus::Unavailable`].
pub async fn check_health(client: &Elasticsearch) -> EsHealth {
    match fetch_health(client).await {
        Ok((status, version)) => EsHealth::from_cluster(status, version),
        Err(e) => {
            tracing::debug!(error = %e, "Elasticsearch health check failed");
            EsHealth::unavailable()
        }
    }
}

#[cfg(test)]
mod tests {
    use elasticsearch::http::Url;

    use super::*;
    use crate::es::client::build_client;

    // U5: cluster state → health status
    #[test]
    fn green_and_yellow_are_ok_red_is_error() {
        let green = EsHealth::from_cluster(ClusterStatus::Green, "9.1.0".into());
        let yellow = EsHealth::from_cluster(ClusterStatus::Yellow, "9.1.0".into());
        let red = EsHealth::from_cluster(ClusterStatus::Red, "9.1.0".into());
        assert!(green.is_ok() && yellow.is_ok());
        assert_eq!(red.status, EsStatus::Error);
        assert!(!red.is_ok());
        assert_eq!(red.cluster_status, Some(ClusterStatus::Red));
    }

    #[test]
    fn unavailable_has_no_details() {
        let h = EsHealth::unavailable();
        assert!(!h.is_ok());
        assert_eq!(
            serde_json::to_value(&h).unwrap(),
            serde_json::json!({"status": "unavailable", "cluster_status": null, "version": null})
        );
    }

    #[tokio::test]
    async fn unreachable_server_is_unavailable() {
        // Port 1 on localhost: connection refused right away.
        let client = build_client(&Url::parse("http://127.0.0.1:1").unwrap()).unwrap();
        assert_eq!(check_health(&client).await, EsHealth::unavailable());
    }
}
