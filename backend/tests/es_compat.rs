//! I1: the official `elasticsearch` 8.x client against the real ES 9.x cluster.
//!
//! Writes 2 docs with fixed test ids. Follows the AGENTS.md test-data rule:
//! refuses to run if the ids already exist, and deletes exactly those ids
//! (by `_id`, in the alias and the rogue index) even when the test fails.

mod common;

use elasticsearch::params::Refresh;
use elasticsearch::{BulkParts, DeleteParts, Elasticsearch, GetParts, SearchParts};
use serde_json::{Value, json};

use arxiv_search::es::{ALIAS, EsStatus, check_health};

const ROGUE_INDEX: &str = "arxiv-rogue-v1";
const TEST_IDS: [&str; 2] = ["test-scaffold-compat-1", "test-scaffold-compat-2"];

fn test_doc(id: &str) -> Value {
    json!({
        "id": id,
        "submitter": "arxiv-search test",
        "authors": "Test Author",
        "title": "Scaffold compatibility test",
        "abstract": "Written and deleted by backend/tests/es_compat.rs.",
        "categories": "cs.IR cs.DL",
        "versions": [{"version": "v1", "created": "Mon, 2 Apr 2007 19:41:34 GMT"}],
        "update_date": "2007-04-02",
        "authors_parsed": [["Author", "Test", ""]]
    })
}

async fn exists(client: &Elasticsearch, index: &str, id: &str) -> bool {
    let resp = client
        .get(GetParts::IndexId(index, id))
        .send()
        .await
        .expect("GET failed");
    resp.status_code().is_success()
}

async fn cleanup(client: &Elasticsearch) {
    for index in [ALIAS, ROGUE_INDEX] {
        for id in TEST_IDS {
            let resp = client
                .delete(DeleteParts::IndexId(index, id))
                .refresh(Refresh::WaitFor)
                .send()
                .await;
            match resp {
                Ok(r) if r.status_code().is_success() || r.status_code().as_u16() == 404 => {}
                other => eprintln!("cleanup of {index}/{id} failed: {other:?}"),
            }
        }
    }
}

async fn body(client: Elasticsearch) {
    // info + cluster health parse correctly
    let health = check_health(&client).await;
    assert_eq!(health.status, EsStatus::Ok, "cluster not ok: {health:?}");
    let version = health.version.clone().unwrap();
    assert!(
        version.starts_with("9."),
        "expected an ES 9.x server, got {version}"
    );

    // _search on the alias
    let resp = client
        .search(SearchParts::Index(&[ALIAS]))
        .body(json!({"size": 0, "query": {"match_all": {}}}))
        .send()
        .await
        .expect("search failed");
    assert!(
        resp.status_code().is_success(),
        "search status {}",
        resp.status_code()
    );
    let search: Value = resp.json().await.unwrap();
    assert!(search["hits"]["total"]["value"].is_u64(), "{search}");

    // _bulk into the alias (goes through arxiv-v1-pipeline)
    let mut lines: Vec<elasticsearch::BulkOperation<Value>> = Vec::new();
    for id in TEST_IDS {
        lines.push(
            elasticsearch::BulkOperation::index(test_doc(id))
                .id(id)
                .into(),
        );
    }
    let resp = client
        .bulk(BulkParts::Index(ALIAS))
        .body(lines)
        .refresh(Refresh::WaitFor)
        .send()
        .await
        .expect("bulk failed");
    assert!(
        resp.status_code().is_success(),
        "bulk status {}",
        resp.status_code()
    );
    let bulk: Value = resp.json().await.unwrap();
    assert_eq!(bulk["errors"], json!(false), "bulk errors: {bulk}");

    // read back through the alias; the pipeline turned categories into an array
    for id in TEST_IDS {
        let doc: Value = client
            .get(GetParts::IndexId(ALIAS, id))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(doc["found"], json!(true), "{id} not found: {doc}");
        assert_eq!(doc["_source"]["categories"], json!(["cs.IR", "cs.DL"]));
    }
}

#[tokio::test]
async fn official_client_works_against_es9() {
    let client = common::es_client();

    for index in [ALIAS, ROGUE_INDEX] {
        for id in TEST_IDS {
            assert!(
                !exists(&client, index, id).await,
                "refusing to run: test doc {index}/{id} already exists (delete it by _id first)"
            );
        }
    }

    let result = tokio::spawn(body(client.clone())).await;
    cleanup(&client).await;
    if let Err(e) = result {
        std::panic::resume_unwind(e.into_panic());
    }
}
