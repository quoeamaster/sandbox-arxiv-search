//! Sub-PRD #2 I3: the real `arxiv-search ingest` binary against the real Elasticsearch.

mod common;

use std::process::Command;

use common::{IngestFixture, doc_counts};
use serde_json::Value;

// I3: `ingest <fixture> --light --json` exits 0 and prints a parseable report.
#[tokio::test]
async fn i3_cli_ingest_light_json_report() {
    let es = common::es_client();
    let before = doc_counts(&es).await;
    let mut fx = IngestFixture::create(&es).await;

    let out = Command::new(env!("CARGO_BIN_EXE_arxiv-search"))
        .env_remove("RUST_LOG")
        .args(["--es-url", common::es_url().as_str(), "ingest"])
        .arg(&fx.path)
        .args(["--light", "--json"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    println!(
        "exit: {:?}\n--- stdout ---\n{stdout}--- stderr ---\n{stderr}",
        out.status.code()
    );

    assert_eq!(out.status.code(), Some(0));
    let report: Value = serde_json::from_str(&stdout).expect("stdout is the JSON report");
    assert_eq!(report["outcome"], "completed");
    assert_eq!(report["mode"], "light");
    assert_eq!(report["indexed"], IngestFixture::EXPECTED_INDEXED);
    assert_eq!(report["rogue"], IngestFixture::EXPECTED_ROGUE);
    assert_eq!(report["failed"], 0);
    assert_eq!(report["warnings"]["count"], 0);

    fx.cleanup().await;
    assert_eq!(doc_counts(&es).await, before);
}
