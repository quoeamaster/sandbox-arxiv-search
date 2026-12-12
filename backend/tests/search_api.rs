//! Sub-PRD #4 integration tests I1–I9: `/api/v1` against the real ES, through the router.
//! Every query is scoped to the run's fixture (category or comments token), and the fixture
//! deletes exactly its own ids afterwards (AGENTS.md "Test data in real indices").

mod common;

use arxiv_search::api::{AppState, router};
use arxiv_search::es::build_client;
use axum::body::Body;
use axum::http::{HeaderValue, Request, StatusCode};
use common::{KEYWORD, LICENSE_ARXIV, LICENSE_BY, SearchFixture};
use elasticsearch::http::Url;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

fn enc(s: &str) -> String {
    form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

async fn call(state: AppState, req: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Value) {
    let resp = router(state).oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes)))
    };
    (status, headers, body)
}

async fn get(uri: &str) -> (StatusCode, Value) {
    let state = AppState::new(common::es_client());
    let (status, _, body) = call(state, Request::get(uri).body(Body::empty()).unwrap()).await;
    (status, body)
}

/// `/api/v1/search` scoped to the fixture's category, plus `extra` params.
async fn search_fx(fx: &SearchFixture, extra: &str) -> Value {
    let uri = format!("/api/v1/search?category={}&{extra}", enc(&fx.category));
    let (status, body) = get(&uri).await;
    assert_eq!(status, StatusCode::OK, "{uri}: {body}");
    body
}

fn hit_ids(body: &Value) -> Vec<String> {
    body["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["id"].as_str().unwrap().to_owned())
        .collect()
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

fn ids_of(fx: &SearchFixture, docs: &[usize]) -> Vec<String> {
    sorted(docs.iter().map(|&n| fx.ids[n].clone()).collect())
}

// I1: a title match ranks above the same keyword in the abstract (title^3)
#[tokio::test]
async fn i1_title_match_ranks_above_abstract_match() {
    let mut fx = SearchFixture::create(&common::es_client()).await;
    let body = search_fx(&fx, &format!("q={KEYWORD}")).await;
    assert_eq!(body["total"], 2, "{body}");
    assert_eq!(hit_ids(&body), [fx.ids[0].clone(), fx.ids[1].clone()]);
    let snippet = body["hits"][1]["abstract_snippet"].as_str().unwrap();
    assert!(snippet.contains(KEYWORD), "{snippet}");
    fx.cleanup().await;
}

// I2: each filter alone, then combined
#[tokio::test]
async fn i2_filters_alone_and_combined() {
    let mut fx = SearchFixture::create(&common::es_client()).await;

    // category (scoped by the run token instead, so the category filter itself is tested)
    let (status, body) = get(&format!("/api/v1/search?q={}&category=hep-th", fx.token)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(sorted(hit_ids(&body)), ids_of(&fx, &[0, 1]));
    let (_, body) = get(&format!(
        "/api/v1/search?q={}&category=hep-th&category=math-ph",
        fx.token
    ))
    .await;
    assert_eq!(
        sorted(hit_ids(&body)),
        ids_of(&fx, &[0, 1, 5]),
        "OR across categories"
    );

    let cases: [(&str, &[usize]); 7] = [
        ("from=2021-01-01", &[2, 3, 4]),
        ("to=2020-12-31", &[0, 1, 5]),
        ("from=2020-01-01&to=2020-12-31", &[0, 1]),
        ("author=Bob+Jones", &[1, 2]),
        ("author=Alice", &[0, 2]),
        (&format!("license={}", enc(LICENSE_ARXIV)), &[2, 3, 5]),
        (
            &format!("license={}&from=2021-01-01", enc(LICENSE_BY)),
            &[4],
        ),
    ];
    for (extra, want) in cases {
        let body = search_fx(&fx, extra).await;
        assert_eq!(sorted(hit_ids(&body)), ids_of(&fx, want), "{extra}");
        assert_eq!(body["total"], want.len(), "{extra}");
    }

    // E5: unknown values are 0 hits, not errors
    let body = search_fx(&fx, "license=no-such-license").await;
    assert_eq!(body["total"], 0);
    fx.cleanup().await;
}

// I3: facet counts match the fixture
#[tokio::test]
async fn i3_facet_counts() {
    let mut fx = SearchFixture::create(&common::es_client()).await;
    let body = search_fx(&fx, "").await;
    assert_eq!(body["total"], 6);
    let cats: Vec<(String, u64)> = body["facets"]["categories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            (
                b["key"].as_str().unwrap().to_owned(),
                b["count"].as_u64().unwrap(),
            )
        })
        .collect();
    for want in [
        (fx.category.clone(), 6),
        ("cs.AI".to_owned(), 3),
        ("hep-th".to_owned(), 2),
        ("math-ph".to_owned(), 1),
    ] {
        assert!(cats.contains(&want), "{want:?} not in {cats:?}");
    }
    assert_eq!(
        body["facets"]["years"],
        json!([
            {"key": 2019, "count": 1},
            {"key": 2020, "count": 2},
            {"key": 2021, "count": 3}
        ])
    );
    fx.cleanup().await;
}

// I4: paging and sort=date (default without q, E1)
#[tokio::test]
async fn i4_paging_and_date_sort() {
    let mut fx = SearchFixture::create(&common::es_client()).await;
    let newest_first: Vec<String> = [4, 3, 2, 1, 0, 5]
        .iter()
        .map(|&n| fx.ids[n].clone())
        .collect();

    let p1 = search_fx(&fx, "size=4").await;
    let p2 = search_fx(&fx, "size=4&page=2").await;
    assert_eq!(
        (p1["total"].clone(), p1["page"].clone(), p1["size"].clone()),
        (json!(6), json!(1), json!(4))
    );
    assert_eq!(p2["page"], 2);
    let mut all = hit_ids(&p1);
    assert_eq!(all.len(), 4);
    all.extend(hit_ids(&p2));
    assert_eq!(all, newest_first);

    let explicit = search_fx(&fx, "sort=date&size=6").await;
    assert_eq!(hit_ids(&explicit), newest_first);
    fx.cleanup().await;
}

// I5: full paper by id, old-style slash id, 404 for unknown
#[tokio::test]
async fn i5_paper_by_id_and_404() {
    let mut fx = SearchFixture::create(&common::es_client()).await;
    let (status, body) = get(&format!("/api/v1/papers/{}", fx.ids[5])).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["id"], fx.ids[5].as_str());
    assert_eq!(body["title"], "Old physics");
    assert_eq!(body["abstract"], "Mathematical physics.", "full document");
    assert!(body["versions"].is_array());

    let (status, body) = get(&format!("/api/v1/papers/{}-missing", fx.ids[0])).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["code"], "not_found");
    fx.cleanup().await;
}

// I6: 400 cases over HTTP, JSON error shape
#[tokio::test]
async fn i6_bad_requests() {
    for query in [
        "size=101",
        "size=0",
        "page=0",
        "page=501&size=20",
        "from=2020-13-01",
        "from=2021-01-01&to=2020-01-01",
        "qq=quantum",
        "sort=title",
        "q=x&operator=AND",
    ] {
        let (status, body) = get(&format!("/api/v1/search?{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}: {body}");
        assert_eq!(body["error"]["code"], "bad_request", "{query}");
        assert!(
            body["error"]["message"].as_str().unwrap().len() > 5,
            "{query}"
        );
    }
}

// I7: ES unreachable → 503 on both endpoints
#[tokio::test]
async fn i7_es_down_is_503() {
    let es = build_client(&Url::parse("http://127.0.0.1:1").unwrap()).unwrap();
    for uri in ["/api/v1/search?q=x", "/api/v1/papers/math-ph/0002004"] {
        let (status, _, body) = call(
            AppState::new(es.clone()),
            Request::get(uri).body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{uri}: {body}");
        assert_eq!(body["error"]["code"], "unavailable", "{uri}");
    }
}

// I8: CORS preflight allowed for a listed origin only
#[tokio::test]
async fn i8_cors_preflight() {
    let allowed = "http://localhost:5173";
    let state = AppState {
        es: common::es_client(),
        cors_origins: vec![HeaderValue::from_static(allowed)],
    };
    let preflight = |origin: &str| {
        Request::options("/api/v1/search")
            .header("origin", origin)
            .header("access-control-request-method", "GET")
            .body(Body::empty())
            .unwrap()
    };
    let (_, headers, _) = call(state.clone(), preflight(allowed)).await;
    assert_eq!(
        headers
            .get("access-control-allow-origin")
            .map(|v| v.to_str().unwrap()),
        Some(allowed)
    );
    let (_, headers, _) = call(state, preflight("http://evil.example")).await;
    assert!(headers.get("access-control-allow-origin").is_none());

    // No CORS_ORIGINS → no CORS headers at all
    let (_, headers, _) = call(AppState::new(common::es_client()), preflight(allowed)).await;
    assert!(headers.get("access-control-allow-origin").is_none());
}

// I9: /api/health still works
#[tokio::test]
async fn i9_health_still_ok() {
    let (status, body) = get("/api/health").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["elasticsearch"]["status"], "ok");
}

// I10 (A1): default `and` needs every word, across fields; `or` needs any; echo is right
#[tokio::test]
async fn i10_operator_and_or_across_fields() {
    let mut fx = SearchFixture::create(&common::es_client()).await;

    // doc 0: both words in the title; doc 1: only the keyword (abstract)
    let q = enc(&format!("{KEYWORD} spectroscopy"));
    let and = search_fx(&fx, &format!("q={q}")).await;
    assert_eq!(hit_ids(&and), [fx.ids[0].clone()], "{and}");
    assert_eq!(and["operator"], "and");
    let or = search_fx(&fx, &format!("q={q}&operator=or")).await;
    assert_eq!(sorted(hit_ids(&or)), ids_of(&fx, &[0, 1]), "{or}");
    assert_eq!(or["operator"], "or");

    // Cross-field: doc 0 has the keyword in its title and "branes" only in its abstract.
    let q = enc(&format!("{KEYWORD} branes"));
    let cross = search_fx(&fx, &format!("q={q}&operator=and")).await;
    assert_eq!(sorted(hit_ids(&cross)), ids_of(&fx, &[0, 1]), "{cross}");

    // E14: no q → operator ignored, echoed as null
    let browse = search_fx(&fx, "operator=or").await;
    assert_eq!(browse["operator"], Value::Null);
    assert_eq!(browse["total"], 6);
    fx.cleanup().await;
}
