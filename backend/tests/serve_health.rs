//! I2: real router on a real socket against the real ES: `GET /api/health` → 200.

mod common;

use arxiv_search::api::{AppState, router};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[tokio::test]
async fn health_is_200_with_real_es() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(AppState {
        es: common::es_client(),
    });
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /api/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).await.unwrap();
    server.abort();

    let (head, body) = raw.split_once("\r\n\r\n").expect("no HTTP body");
    assert!(
        head.starts_with("HTTP/1.1 200"),
        "unexpected response:\n{raw}"
    );
    let body: Value = serde_json::from_str(body).unwrap();
    assert_eq!(body["api"]["status"], "ok");
    assert_eq!(body["elasticsearch"]["status"], "ok", "{body}");
}
