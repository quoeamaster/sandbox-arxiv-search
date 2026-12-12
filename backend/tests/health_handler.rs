//! U6: `/api/health` handler with a mocked Elasticsearch (no real ES needed).

use arxiv_search::api::{AppState, router};
use arxiv_search::es::build_client;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use elasticsearch::http::Url;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn es_json(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("x-elastic-product", "Elasticsearch")
        .set_body_json(body)
}

async fn mock_es(cluster_status: &str) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(es_json(json!({"version": {"number": "9.1.0"}})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/_cluster/health"))
        .respond_with(es_json(json!({"status": cluster_status})))
        .mount(&server)
        .await;
    server
}

async fn get_health(es_url: &str) -> (StatusCode, Value) {
    let es = build_client(&Url::parse(es_url).unwrap()).unwrap();
    let resp = router(AppState::new(es))
        .oneshot(Request::get("/api/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap())
}

fn api_part() -> Value {
    json!({"status": "ok", "version": env!("CARGO_PKG_VERSION")})
}

#[tokio::test]
async fn yellow_cluster_is_ok_200() {
    let server = mock_es("yellow").await;
    let (status, body) = get_health(&server.uri()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({
            "api": api_part(),
            "elasticsearch": {"status": "ok", "cluster_status": "yellow", "version": "9.1.0"}
        })
    );
}

#[tokio::test]
async fn red_cluster_is_error_503() {
    let server = mock_es("red").await;
    let (status, body) = get_health(&server.uri()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        body["elasticsearch"],
        json!({"status": "error", "cluster_status": "red", "version": "9.1.0"})
    );
    assert_eq!(body["api"], api_part());
}

#[tokio::test]
async fn unreachable_es_is_unavailable_503() {
    let (status, body) = get_health("http://127.0.0.1:1").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        body,
        json!({
            "api": api_part(),
            "elasticsearch": {"status": "unavailable", "cluster_status": null, "version": null}
        })
    );
}

#[tokio::test]
async fn es_error_response_is_unavailable_503() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let (status, body) = get_health(&server.uri()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["elasticsearch"]["status"], "unavailable");
}
