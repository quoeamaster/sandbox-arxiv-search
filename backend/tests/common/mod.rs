//! Shared helpers for tests that need the real Elasticsearch from `ES_URL`.

#![allow(dead_code)]
// `tests/common.rs` would be built as its own test crate, so this one stays `mod.rs`.
#![allow(clippy::mod_module_files)]

use arxiv_search::cli::GlobalArgs;
use arxiv_search::config::{self, EnvLayers};
use elasticsearch::Elasticsearch;
use elasticsearch::http::Url;

/// `ES_URL` resolved exactly like the binary does (env var, then `.env`).
/// Fails loudly instead of silently skipping when ES isn't configured.
pub fn es_url() -> Url {
    let env = EnvLayers::load(None).expect("cannot load .env");
    config::resolve(&GlobalArgs::default(), &env)
        .unwrap_or_else(|e| panic!("integration tests need a real Elasticsearch: {e}"))
        .es_url
}

pub fn es_client() -> Elasticsearch {
    arxiv_search::es::build_client(&es_url()).expect("cannot build ES client")
}

// ---------------------------------------------------------------------------
// Ingest fixtures (sub-PRD #2). Test-data rule (AGENTS.md): every id is known up front,
// the run refuses to start if any exists, and exactly those ids are deleted afterwards,
// also when the test fails (drop guard).

use std::path::PathBuf;

use elasticsearch::http::Method;
use elasticsearch::http::headers::HeaderMap;
use serde_json::{Value, json};

/// The alias the ingest writes to; reads, counts and `_id` deletes resolve to its write index,
/// so the tests follow schema migrations (alias swaps) without changes.
pub const MAIN_INDEX: &str = "arxiv";
pub const ROGUE_INDEX: &str = "arxiv-rogue-v1";

/// One raw JSON request to ES; panics on transport errors.
pub async fn es_req(es: &Elasticsearch, method: Method, path: &str, body: Option<Value>) -> Value {
    let resp = es
        .send(
            method,
            path,
            HeaderMap::new(),
            None::<&()>,
            body.map(|b| b.to_string()),
            None,
        )
        .await
        .unwrap_or_else(|e| panic!("{path}: {e}"));
    resp.json().await.unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// Doc counts of the main and the rogue index, after a refresh.
pub async fn doc_counts(es: &Elasticsearch) -> (u64, u64) {
    es_req(
        es,
        Method::Post,
        &format!("/{MAIN_INDEX},{ROGUE_INDEX}/_refresh"),
        None,
    )
    .await;
    let count = |v: Value| v["count"].as_u64().expect("count");
    let main = es_req(es, Method::Get, &format!("/{MAIN_INDEX}/_count"), None).await;
    let rogue = es_req(es, Method::Get, &format!("/{ROGUE_INDEX}/_count"), None).await;
    (count(main), count(rogue))
}

/// Which of `ids` exist in `index` (realtime `_mget`, no refresh needed).
pub async fn existing_ids(es: &Elasticsearch, index: &str, ids: &[String]) -> Vec<String> {
    let resp = es_req(
        es,
        Method::Post,
        &format!("/{index}/_mget"),
        Some(json!({"ids": ids})),
    )
    .await;
    resp["docs"]
        .as_array()
        .expect("mget docs")
        .iter()
        .filter(|d| d["found"] == true)
        .map(|d| d["_id"].as_str().unwrap().to_owned())
        .collect()
}

/// `_source` of a doc, or `None` if it doesn't exist.
pub async fn get_source(es: &Elasticsearch, index: &str, id: &str) -> Option<Value> {
    let resp = es_req(
        es,
        Method::Post,
        &format!("/{index}/_mget"),
        Some(json!({"ids": [id]})),
    )
    .await;
    let doc = &resp["docs"][0];
    (doc["found"] == true).then(|| doc["_source"].clone())
}

/// A per-run NDJSON fixture: 5 good docs, 1 bad JSON, 1 without id, 1 mapping error,
/// 1 unknown field. Ids contain a run UUID, so runs never collide.
pub struct IngestFixture {
    pub run_id: String,
    pub path: PathBuf,
    /// File name = the `source` in rogue ids.
    pub source: String,
    /// Expected in the main index (alias `arxiv`).
    pub main_ids: Vec<String>,
    /// Expected in `arxiv-rogue-v1`.
    pub rogue_ids: Vec<String>,
    es: Elasticsearch,
    cleaned: bool,
}

impl IngestFixture {
    pub const ROWS: u64 = 9;
    pub const EXPECTED_INDEXED: u64 = 5;
    pub const EXPECTED_ROGUE: u64 = 4;

    /// Write the fixture and refuse to go on if any of its ids already exists.
    pub async fn create(es: &Elasticsearch) -> Self {
        let run_id = uuid::Uuid::new_v4().to_string();
        let source = format!("zz-test-ingest-{run_id}.json");
        let path = std::env::temp_dir().join(&source);
        let id = |row: u32| format!("zz-test-ingest-{run_id}-{row}");

        let mut lines: Vec<String> = (1..=5)
            .map(|row| {
                json!({"id": id(row), "title": format!("ingest test doc {row}"),
                       "abstract": "integration test", "categories": "cs.CG math.CO"})
                .to_string()
            })
            .collect();
        lines.push(format!("{{\"id\":\"{}\", broken json", id(6)));
        lines.push(json!({"title": "no id here"}).to_string());
        lines.push(json!({"id": id(8), "title": {"not": "text"}}).to_string());
        lines.push(json!({"id": id(9), "title": "t", "zz_unknown_field": 1}).to_string());
        std::fs::write(&path, lines.join("\n") + "\n").expect("write fixture");

        let fx = Self {
            main_ids: (1..=5).map(id).collect(),
            rogue_ids: vec![format!("{source}#L6"), format!("{source}#L7"), id(8), id(9)],
            run_id,
            path,
            source,
            es: es.clone(),
            cleaned: false,
        };
        let all = fx.all_ids();
        for index in [MAIN_INDEX, ROGUE_INDEX] {
            let found = existing_ids(es, index, &all).await;
            assert!(
                found.is_empty(),
                "refusing to run: test ids already in {index}: {found:?}"
            );
        }
        fx
    }

    /// I5: two duplicated ids. D: 2020 "old", 2024 "new", 2022 "stale" (older after newer);
    /// E: two copies with the same date. Newest wins: D = "new", E = "same date, later line".
    pub async fn create_duplicates(es: &Elasticsearch) -> Self {
        let run_id = uuid::Uuid::new_v4().to_string();
        let source = format!("zz-test-ingest-dup-{run_id}.json");
        let path = std::env::temp_dir().join(&source);
        let d = format!("zz-test-ingest-{run_id}-D");
        let e = format!("zz-test-ingest-{run_id}-E");
        let row = |id: &str, date: &str, title: &str| {
            json!({"id": id, "update_date": date, "title": title}).to_string()
        };
        let lines = [
            row(&d, "2020-01-01", "old"),
            row(&d, "2024-01-01", "new"),
            row(&d, "2022-01-01", "stale"),
            row(&e, "2024-05-05", "first"),
            row(&e, "2024-05-05", "same date, later line"),
        ];
        std::fs::write(&path, lines.join("\n") + "\n").expect("write fixture");
        let fx = Self {
            main_ids: vec![d, e],
            rogue_ids: Vec::new(),
            run_id,
            path,
            source,
            es: es.clone(),
            cleaned: false,
        };
        fx.refuse_if_any_exists(es).await;
        fx
    }

    async fn refuse_if_any_exists(&self, es: &Elasticsearch) {
        let all = self.all_ids();
        for index in [MAIN_INDEX, ROGUE_INDEX] {
            let found = existing_ids(es, index, &all).await;
            assert!(
                found.is_empty(),
                "refusing to run: test ids already in {index}: {found:?}"
            );
        }
    }

    pub fn all_ids(&self) -> Vec<String> {
        self.main_ids
            .iter()
            .chain(&self.rogue_ids)
            .cloned()
            .collect()
    }

    /// Delete exactly this fixture's ids from both indices, by `_id`.
    pub async fn cleanup(&mut self) {
        delete_ids(&self.es, &self.all_ids()).await;
        let _ = std::fs::remove_file(&self.path);
        self.cleaned = true;
    }
}

async fn delete_ids(es: &Elasticsearch, ids: &[String]) {
    let mut body = String::new();
    for index in [MAIN_INDEX, ROGUE_INDEX] {
        for id in ids {
            body.push_str(&json!({"delete": {"_index": index, "_id": id}}).to_string());
            body.push('\n');
        }
    }
    let mut headers = HeaderMap::new();
    headers.insert(
        elasticsearch::http::headers::CONTENT_TYPE,
        elasticsearch::http::headers::HeaderValue::from_static("application/x-ndjson"),
    );
    let resp = es
        .send(
            Method::Post,
            "/_bulk",
            headers,
            Some(&[("refresh", "true")]),
            Some(body),
            None,
        )
        .await
        .expect("cleanup _bulk delete");
    assert!(resp.status_code().is_success(), "cleanup failed");
}

impl Drop for IngestFixture {
    /// Safety net when a test panics before `cleanup()`.
    fn drop(&mut self) {
        if self.cleaned {
            return;
        }
        let ids = self.all_ids();
        let _ = std::fs::remove_file(&self.path);
        delete_ids_blocking(ids);
    }
}

/// Drop-guard cleanup: delete `ids` by `_id` on a fresh thread, client and runtime.
fn delete_ids_blocking(ids: Vec<String>) {
    let _ = std::thread::spawn(move || {
        // A fresh client: the test's client has pooled connections tied to the test's
        // runtime, which no longer runs when a test panics, so reusing it hangs forever.
        let es = es_client();
        let cleanup = async {
            let done =
                tokio::time::timeout(std::time::Duration::from_secs(30), delete_ids(&es, &ids))
                    .await;
            if done.is_err() {
                eprintln!("drop-guard cleanup timed out; leftover test ids: {ids:?}");
            }
        };
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(cleanup);
    })
    .join();
}

// ---------------------------------------------------------------------------
// Search fixture (sub-PRD #4). 6 papers written through the alias `arxiv`, each tagged with
// a run-unique category `zz-test-search-<uuid>` (and a run-unique word in `comments`), so
// queries can be scoped to them even on the full index. Same test-data rule as above.

pub const LICENSE_BY: &str = "http://creativecommons.org/licenses/by/4.0/";
pub const LICENSE_ARXIV: &str = "http://arxiv.org/licenses/nonexclusive-distrib/1.0/";
/// Appears in the title of doc 0 and only in the abstract of doc 1 (I1).
pub const KEYWORD: &str = "xylophonic";

pub struct SearchFixture {
    /// Run-unique category on every doc.
    pub category: String,
    /// Run-unique word in every doc's `comments`.
    pub token: String,
    /// `ids[n]` = doc n. `ids[5]` is an old-style id with a slash (E8).
    pub ids: Vec<String>,
    es: Elasticsearch,
    cleaned: bool,
}

impl SearchFixture {
    pub async fn create(es: &Elasticsearch) -> Self {
        let run = uuid::Uuid::new_v4().simple().to_string();
        let category = format!("zz-test-search-{run}");
        let token = format!("zztoken{run}");
        let ids: Vec<String> = (0..5)
            .map(|n| format!("zz-test-search-{run}-{n}"))
            .chain([format!("zz-test-search-{run}/0005")])
            .collect();
        let fx = Self {
            category: category.clone(),
            token: token.clone(),
            ids: ids.clone(),
            es: es.clone(),
            cleaned: false,
        };
        let found = existing_ids(es, MAIN_INDEX, &ids).await;
        assert!(
            found.is_empty(),
            "refusing to run: test ids already exist: {found:?}"
        );

        // (title, abstract, extra category, license, authors, update_date)
        let rows = [
            (
                format!("{KEYWORD} spectroscopy of strings"),
                "A note on branes.",
                "hep-th",
                LICENSE_BY,
                "Alice Smith",
                "2020-03-01",
            ),
            (
                "Branes revisited".to_owned(),
                "We study KEYWORD modes in a long abstract about branes and many other things.",
                "hep-th",
                LICENSE_BY,
                "Bob Jones",
                "2020-06-01",
            ),
            (
                "Learning agents".to_owned(),
                "Agents learn.",
                "cs.AI",
                LICENSE_ARXIV,
                "Alice Smith and Bob Jones",
                "2021-01-15",
            ),
            (
                "Planning".to_owned(),
                "Plans.",
                "cs.AI",
                LICENSE_ARXIV,
                "Carol White",
                "2021-07-01",
            ),
            (
                "Search".to_owned(),
                "Search trees.",
                "cs.AI",
                LICENSE_BY,
                "Carol White",
                "2021-12-31",
            ),
            (
                "Old physics".to_owned(),
                "Mathematical physics.",
                "math-ph",
                LICENSE_ARXIV,
                "Dan Brown",
                "2019-05-05",
            ),
        ];
        let mut body = String::new();
        for (id, (title, abs, cat, license, authors, date)) in ids.iter().zip(rows) {
            let abs = abs.replace("KEYWORD", KEYWORD);
            body.push_str(&json!({"index": {"_index": MAIN_INDEX, "_id": id}}).to_string());
            body.push('\n');
            body.push_str(
                &json!({
                    "id": id, "title": title, "abstract": abs,
                    "categories": format!("{category} {cat}"),
                    "license": license, "authors": authors, "update_date": date,
                    "comments": format!("fixture {token}"),
                    "versions": [{"version": "v1", "created": "Mon, 2 Apr 2007 19:18:42 GMT"}]
                })
                .to_string(),
            );
            body.push('\n');
        }
        let mut headers = HeaderMap::new();
        headers.insert(
            elasticsearch::http::headers::CONTENT_TYPE,
            elasticsearch::http::headers::HeaderValue::from_static("application/x-ndjson"),
        );
        let resp: Value = es
            .send(
                Method::Post,
                "/_bulk",
                headers,
                Some(&[("refresh", "true")]),
                Some(body),
                None,
            )
            .await
            .expect("fixture _bulk")
            .json()
            .await
            .expect("fixture _bulk body");
        assert_eq!(resp["errors"], false, "fixture _bulk failed: {resp}");
        let written = existing_ids(es, MAIN_INDEX, &ids).await;
        assert_eq!(
            written.len(),
            ids.len(),
            "fixture docs went elsewhere (rogue?): {resp}"
        );
        fx
    }

    pub async fn cleanup(&mut self) {
        delete_ids(&self.es, &self.ids).await;
        self.cleaned = true;
    }
}

impl Drop for SearchFixture {
    fn drop(&mut self) {
        if !self.cleaned {
            delete_ids_blocking(self.ids.clone());
        }
    }
}
