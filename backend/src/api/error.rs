//! One JSON error shape for every API error (sub-PRD #4 E11):
//! `{"error": {"code": "<code>", "message": "<text>"}}`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::es::EsError;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    /// Validation failed (E2–E4, E6).
    #[error("{0}")]
    BadRequest(String),
    /// Unknown paper id (E9).
    #[error("{0}")]
    NotFound(String),
    /// ES down, unreachable or timed out (E10).
    #[error("{0}")]
    Unavailable(String),
    /// Unexpected ES response.
    #[error("{0}")]
    Internal(String),
}

impl ApiError {
    pub fn status(&self) -> StatusCode {
        match self {
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "bad_request",
            Self::NotFound(_) => "not_found",
            Self::Unavailable(_) => "unavailable",
            Self::Internal(_) => "internal",
        }
    }

    pub fn body(&self) -> serde_json::Value {
        json!({"error": {"code": self.code(), "message": self.to_string()}})
    }

    /// Maps a non-2xx ES status: 5xx (and 429) means ES can't serve now, anything else is a bug.
    pub fn from_es_status(status: u16, detail: &str) -> Self {
        if status >= 500 || status == 429 {
            Self::Unavailable(format!("Elasticsearch returned {status}"))
        } else {
            Self::Internal(format!("Elasticsearch returned {status}: {detail}"))
        }
    }
}

/// Transport errors and timeouts mean ES isn't reachable (E10).
impl From<EsError> for ApiError {
    fn from(e: EsError) -> Self {
        match e {
            EsError::Client(_) | EsError::Timeout(_) => {
                Self::Unavailable(format!("Elasticsearch is unavailable: {e}"))
            }
            EsError::Build(_) => Self::Internal(e.to_string()),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if matches!(self, Self::Internal(_) | Self::Unavailable(_)) {
            tracing::warn!(code = self.code(), "{self}");
        }
        (self.status(), Json(self.body())).into_response()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use http_body_util::BodyExt;

    // U5: status codes and JSON shape
    #[test]
    fn statuses_and_codes() {
        let cases = [
            (ApiError::BadRequest("x".into()), 400, "bad_request"),
            (ApiError::NotFound("x".into()), 404, "not_found"),
            (ApiError::Unavailable("x".into()), 503, "unavailable"),
            (ApiError::Internal("x".into()), 500, "internal"),
        ];
        for (err, status, code) in cases {
            assert_eq!(err.status().as_u16(), status);
            assert_eq!(err.code(), code);
            assert_eq!(err.body(), json!({"error": {"code": code, "message": "x"}}));
        }
    }

    #[test]
    fn es_timeout_is_unavailable() {
        let err: ApiError = EsError::Timeout(Duration::from_secs(10)).into();
        assert!(matches!(err, ApiError::Unavailable(_)), "{err:?}");
        assert_eq!(err.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[test]
    fn es_status_mapping() {
        assert!(matches!(
            ApiError::from_es_status(503, ""),
            ApiError::Unavailable(_)
        ));
        assert!(matches!(
            ApiError::from_es_status(429, ""),
            ApiError::Unavailable(_)
        ));
        assert!(matches!(
            ApiError::from_es_status(400, "bad query"),
            ApiError::Internal(ref m) if m.contains("bad query")
        ));
    }

    #[tokio::test]
    async fn into_response_renders_json() {
        let resp = ApiError::NotFound("paper `x` not found".into()).into_response();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["error"]["code"], "not_found");
        assert_eq!(body["error"]["message"], "paper `x` not found");
    }
}
