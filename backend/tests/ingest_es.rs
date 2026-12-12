//! Sub-PRD #2 I1, I2, I4: the ingest core against the real Elasticsearch (Light mode).
//! Test data follows the AGENTS.md rule: see `common::IngestFixture`.

mod common;

use arxiv_search::ingest::{self, IngestOptions, LoadMode, Outcome, RunReport};
use common::{IngestFixture, MAIN_INDEX, ROGUE_INDEX, doc_counts, existing_ids, get_source};
use elasticsearch::Elasticsearch;
use tokio::io::BufReader;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

/// Tests in this file share both indices: run them one at a time so counts stay exact.
static ES_LOCK: Mutex<()> = Mutex::const_new(());

async fn ingest_fixture(es: &Elasticsearch, fx: &IngestFixture) -> RunReport {
    let file = tokio::fs::File::open(&fx.path).await.unwrap();
    let opts = IngestOptions {
        batch_size: 4, // several batches, so out-of-order acks are exercised too
        ..IngestOptions::new(LoadMode::Light)
    };
    let report = ingest::run(
        es,
        BufReader::new(file),
        &fx.source,
        &opts,
        CancellationToken::new(),
    )
    .await
    .expect("ingest run");
    println!("{}", report.to_json());
    report
}

// I1: every fixture row lands where §3 says.
#[tokio::test]
async fn i1_fixture_rows_are_routed_to_main_and_rogue() {
    let _lock = ES_LOCK.lock().await;
    let es = common::es_client();
    let mut fx = IngestFixture::create(&es).await;

    let report = ingest_fixture(&es, &fx).await;
    assert_eq!(report.outcome, Outcome::Completed);
    assert_eq!(report.read, IngestFixture::ROWS);
    assert_eq!(report.indexed, IngestFixture::EXPECTED_INDEXED);
    assert_eq!(report.rogue, IngestFixture::EXPECTED_ROGUE);
    assert_eq!((report.failed, report.skipped), (0, 0));
    assert_eq!(report.last_acked_line, IngestFixture::ROWS);
    assert_eq!(report.exit_code(), 0);

    let in_main = existing_ids(&es, MAIN_INDEX, &fx.main_ids).await;
    println!("in {MAIN_INDEX}: {in_main:?}");
    assert_eq!(in_main, fx.main_ids);
    let rogue_in_main = existing_ids(&es, MAIN_INDEX, &fx.rogue_ids).await;
    assert!(rogue_in_main.is_empty(), "{rogue_in_main:?}");

    for id in &fx.rogue_ids {
        let doc = get_source(&es, ROGUE_INDEX, id)
            .await
            .unwrap_or_else(|| panic!("{id} missing from {ROGUE_INDEX}"));
        println!("{ROGUE_INDEX}/{id}: rogue_reason = {}", doc["rogue_reason"]);
        assert!(doc["rogue_reason"].is_string(), "{id}: {doc}");
    }
    let bad_json = get_source(&es, ROGUE_INDEX, &fx.rogue_ids[0])
        .await
        .unwrap();
    assert!(bad_json["raw"].as_str().unwrap().contains("broken json"));
    let mapping = get_source(&es, ROGUE_INDEX, &fx.rogue_ids[2])
        .await
        .unwrap();
    assert!(
        mapping["rogue_reason"].as_str().unwrap().contains("title"),
        "{mapping}"
    );

    fx.cleanup().await;
}

// I2: ingesting the same file twice overwrites instead of duplicating.
#[tokio::test]
async fn i2_reingest_creates_no_duplicates() {
    let _lock = ES_LOCK.lock().await;
    let es = common::es_client();
    let mut fx = IngestFixture::create(&es).await;

    ingest_fixture(&es, &fx).await;
    let after_first = doc_counts(&es).await;
    let second = ingest_fixture(&es, &fx).await;
    let after_second = doc_counts(&es).await;
    println!("counts (main, rogue): after 1st {after_first:?}, after 2nd {after_second:?}");
    // Second run: every id already exists, so the main docs count as overwrite (Q13).
    assert_eq!(second.indexed, 0);
    assert_eq!(second.overwrite, IngestFixture::EXPECTED_INDEXED);
    assert_eq!(second.rogue, IngestFixture::EXPECTED_ROGUE);
    assert_eq!(after_first, after_second);

    fx.cleanup().await;
}

// I4: an ingest + cleanup leaves both indices exactly as they were.
#[tokio::test]
async fn i4_indices_unchanged_after_test_cleanup() {
    let _lock = ES_LOCK.lock().await;
    let es = common::es_client();
    let before = doc_counts(&es).await;
    let mut fx = IngestFixture::create(&es).await;

    ingest_fixture(&es, &fx).await;
    let during = doc_counts(&es).await;
    assert_eq!(
        during,
        (
            before.0 + IngestFixture::EXPECTED_INDEXED,
            before.1 + IngestFixture::EXPECTED_ROGUE
        )
    );
    fx.cleanup().await;

    let after = doc_counts(&es).await;
    println!("counts (main, rogue): before {before:?}, during {during:?}, after {after:?}");
    assert_eq!(after, before);
    let leftovers = existing_ids(&es, ROGUE_INDEX, &fx.all_ids()).await;
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

// I5: duplicate ids resolve to the newest copy whatever the batch order (AC13).
#[tokio::test]
async fn i5_duplicate_ids_keep_the_newest_copy() {
    let _lock = ES_LOCK.lock().await;
    let es = common::es_client();
    let before = doc_counts(&es).await;
    let mut fx = IngestFixture::create_duplicates(&es).await;

    // One doc per batch, 4 in flight: copies reach ES in any order.
    let file = tokio::fs::File::open(&fx.path).await.unwrap();
    let opts = IngestOptions {
        batch_size: 1,
        concurrency: 4,
        ..IngestOptions::new(LoadMode::Light)
    };
    let report = ingest::run(
        &es,
        BufReader::new(file),
        &fx.source,
        &opts,
        CancellationToken::new(),
    )
    .await
    .expect("ingest run");
    println!("{}", report.to_json());
    assert_eq!(report.outcome, Outcome::Completed);
    assert_eq!((report.indexed, report.overwrite), (2, 3));
    assert_eq!((report.rogue, report.failed), (0, 0));

    let d = get_source(&es, MAIN_INDEX, &fx.main_ids[0]).await.unwrap();
    let e = get_source(&es, MAIN_INDEX, &fx.main_ids[1]).await.unwrap();
    println!("D = {d}\nE = {e}");
    assert_eq!(d["title"], "new");
    assert_eq!(d["update_date"], "2024-01-01");
    assert_eq!(e["title"], "same date, later line");

    fx.cleanup().await;
    assert_eq!(doc_counts(&es).await, before);
}
