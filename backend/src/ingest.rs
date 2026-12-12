//! Bulk-ingest core (sub-PRD #2): NDJSON lines → `_bulk` batches → alias `arxiv`, with bad
//! lines and rejected docs in `arxiv-rogue-v1`. Reads from any `AsyncBufRead`, so the CLI
//! (a file) and the future upload API (a request body) share it.

pub mod batch;
pub mod line;
pub mod progress;
pub mod refresh;
pub mod report;
pub mod response;
pub mod retry;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use elasticsearch::Elasticsearch;
use elasticsearch::http::Method;
use elasticsearch::http::headers::{CONTENT_TYPE, HeaderMap, HeaderValue};
use futures::StreamExt;
use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncBufReadExt};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use batch::{Batch, Batcher, Item, Target, bulk_body};
use progress::{AckTracker, Progress};
use response::{ItemOutcome, is_retryable_status, parse_bulk};

pub use progress::ProgressMode;
pub use report::{Counts, LoadMode, Outcome, RunReport, Warnings};
pub use retry::RetryPolicy;

/// Where bad lines and rejected docs go (the one index named outside the alias).
pub const ROGUE_INDEX: &str = "arxiv-rogue-v1";
pub const DEFAULT_BATCH_SIZE: usize = 1000;
pub const DEFAULT_MAX_BATCH_BYTES: usize = 10 * 1024 * 1024;
pub const DEFAULT_CONCURRENCY: usize = 4;
/// After Ctrl-C, how long in-flight batches may take to finish.
pub const DRAIN_TIMEOUT: Duration = Duration::from_secs(30);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct IngestOptions {
    pub mode: LoadMode,
    pub batch_size: usize,
    pub max_batch_bytes: usize,
    pub concurrency: usize,
    /// Skip the first `skip` lines.
    pub skip: u64,
    /// Read at most `limit` lines after the skipped ones.
    pub limit: Option<u64>,
    pub retry: RetryPolicy,
    pub progress: ProgressMode,
    /// Input size, for the progress bar's ETA.
    pub total_bytes: Option<u64>,
    pub drain_timeout: Duration,
}

impl IngestOptions {
    pub fn new(mode: LoadMode) -> Self {
        Self {
            mode,
            batch_size: DEFAULT_BATCH_SIZE,
            max_batch_bytes: DEFAULT_MAX_BATCH_BYTES,
            concurrency: DEFAULT_CONCURRENCY,
            skip: 0,
            limit: None,
            retry: RetryPolicy::default(),
            progress: ProgressMode::Hidden,
            total_bytes: None,
            drain_timeout: DRAIN_TIMEOUT,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    /// The run could not start (alias or settings not readable / writable).
    #[error("cannot prepare the index: {0}")]
    Setup(String),
}

/// One raw ES request. Returns status and body; transport errors become `Err`.
pub(crate) async fn es_request(
    es: &Elasticsearch,
    method: Method,
    path: &str,
    body: Option<String>,
) -> Result<(u16, Vec<u8>), String> {
    let mut headers = HeaderMap::new();
    if path.ends_with("/_bulk") {
        headers.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("application/x-ndjson"),
        );
    }
    let resp = es
        .send(
            method,
            path,
            headers,
            None::<&()>,
            body,
            Some(REQUEST_TIMEOUT),
        )
        .await
        .map_err(|e| format!("transport error: {e}"))?;
    let status = resp.status_code().as_u16();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("cannot read response: {e}"))?;
    Ok((status, bytes.to_vec()))
}

/// Ingest every line of `reader`. `source` names the input (file name) in rogue ids.
/// Cancelling `cancel` stops reading and drains in-flight batches (interrupt).
pub async fn run<R>(
    es: &Elasticsearch,
    reader: R,
    source: &str,
    opts: &IngestOptions,
    cancel: CancellationToken,
) -> Result<RunReport, IngestError>
where
    R: AsyncBufRead + Unpin,
{
    let started = Instant::now();
    let mut warnings = Warnings::default();
    let guard = refresh::prepare(es, opts.mode, &mut warnings)
        .await
        .map_err(IngestError::Setup)?;

    let pumped = pump(es, reader, source, opts, &cancel, started).await;
    refresh::restore(es, &guard, &mut warnings).await;

    let report = RunReport {
        source: source.to_owned(),
        read: pumped.read,
        indexed: pumped.counts.indexed,
        overwrite: pumped.counts.overwrite,
        rogue: pumped.counts.rogue,
        failed: pumped.counts.failed,
        skipped: pumped.blank,
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        last_acked_line: pumped.last_acked_line,
        mode: opts.mode,
        outcome: pumped.outcome,
        error: pumped.error,
        warnings,
    };
    tracing::info!(
        outcome = ?report.outcome,
        read = report.read,
        indexed = report.indexed,
        overwrite = report.overwrite,
        rogue = report.rogue,
        failed = report.failed,
        "ingest finished"
    );
    Ok(report)
}

struct Pumped {
    read: u64,
    blank: u64,
    counts: Counts,
    last_acked_line: u64,
    outcome: Outcome,
    error: Option<String>,
}

/// Shared between the reader and the consumer loop.
#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    read: AtomicU64,
    bytes: AtomicU64,
}

struct LineSource<R> {
    reader: R,
    source: String,
    line: u64,
    skip: u64,
    limit: Option<u64>,
    batcher: Batcher,
    shared: Arc<Shared>,
    buf: Vec<u8>,
    done: bool,
}

impl<R: AsyncBufRead + Unpin> LineSource<R> {
    /// The next full batch, the last partial one at the end, or a read error.
    /// Stops early (without the partial batch) once `stop` is set.
    async fn next_batch(&mut self) -> Option<Result<Batch, String>> {
        if self.done {
            return None;
        }
        loop {
            if self.shared.stop.load(Ordering::Relaxed) {
                self.done = true;
                return None;
            }
            if self
                .limit
                .is_some_and(|limit| self.shared.read.load(Ordering::Relaxed) >= limit)
            {
                self.done = true;
                return self.batcher.finish().map(Ok);
            }
            self.buf.clear();
            match self.reader.read_until(b'\n', &mut self.buf).await {
                Err(e) => {
                    self.done = true;
                    return Some(Err(format!(
                        "cannot read input at line {}: {e}",
                        self.line + 1
                    )));
                }
                Ok(0) => {
                    self.done = true;
                    return self.batcher.finish().map(Ok);
                }
                Ok(n) => {
                    self.line += 1;
                    self.shared.bytes.fetch_add(n as u64, Ordering::Relaxed);
                    if self.line <= self.skip {
                        continue;
                    }
                    self.shared.read.fetch_add(1, Ordering::Relaxed);
                    let parsed = line::parse_line(&self.buf, self.line, &self.source);
                    if let Some(batch) = self.batcher.push(self.line, parsed) {
                        return Some(Ok(batch));
                    }
                }
            }
        }
    }
}

/// Result of one batch: what was stored, and whether the whole line range is acknowledged.
#[derive(Debug, Default)]
struct BatchResult {
    first_line: u64,
    last_line: u64,
    blank: u64,
    counts: Counts,
    error: Option<String>,
}

async fn pump<R: AsyncBufRead + Unpin>(
    es: &Elasticsearch,
    reader: R,
    source: &str,
    opts: &IngestOptions,
    cancel: &CancellationToken,
    started: Instant,
) -> Pumped {
    let shared = Arc::new(Shared::default());
    let lines = LineSource {
        reader,
        source: source.to_owned(),
        line: 0,
        skip: opts.skip,
        limit: opts.limit,
        batcher: Batcher::new(opts.batch_size, opts.max_batch_bytes),
        shared: shared.clone(),
        buf: Vec::with_capacity(64 * 1024),
        done: false,
    };
    let batches = futures::stream::unfold(lines, |mut lines| async move {
        lines.next_batch().await.map(|b| (b, lines))
    });
    let mut results = std::pin::pin!(
        batches
            .map(|batch| {
                let es = es.clone();
                let retry = opts.retry.clone();
                async move {
                    match batch {
                        Ok(batch) => send_batch(&es, batch, &retry).await,
                        Err(e) => BatchResult {
                            error: Some(e),
                            ..BatchResult::default()
                        },
                    }
                }
            })
            .buffer_unordered(opts.concurrency.max(1))
    );

    let mut tracker = AckTracker::new(opts.skip);
    let mut progress = Progress::new(opts.progress, opts.total_bytes);
    let mut counts = Counts::default();
    let mut blank = 0;
    let mut error: Option<String> = None;
    let mut interrupted = false;
    let drain_deadline = tokio::time::sleep(Duration::MAX);
    tokio::pin!(drain_deadline);

    loop {
        tokio::select! {
            next = results.next() => {
                let Some(r) = next else { break };
                counts.add(r.counts);
                blank += r.blank;
                match r.error {
                    None => tracker.ack(r.first_line, r.last_line),
                    Some(e) => {
                        tracing::error!(error = %e, "batch failed; stopping the run");
                        shared.stop.store(true, Ordering::Relaxed);
                        error.get_or_insert(e);
                    }
                }
                progress.update(
                    shared.bytes.load(Ordering::Relaxed),
                    shared.read.load(Ordering::Relaxed),
                    counts.indexed + counts.overwrite + counts.rogue,
                    started.elapsed(),
                );
            }
            () = cancel.cancelled(), if !interrupted => {
                interrupted = true;
                shared.stop.store(true, Ordering::Relaxed);
                drain_deadline.as_mut().reset(Instant::now() + opts.drain_timeout);
                tracing::warn!(
                    "interrupted: finishing in-flight batches (up to {}s)",
                    opts.drain_timeout.as_secs()
                );
            }
            () = &mut drain_deadline, if interrupted => {
                tracing::warn!("in-flight batches did not finish in time; dropping them");
                break;
            }
        }
    }
    progress.finish();

    let outcome = if interrupted {
        Outcome::Interrupted
    } else if error.is_some() {
        Outcome::Aborted
    } else {
        Outcome::Completed
    };
    Pumped {
        read: shared.read.load(Ordering::Relaxed),
        blank,
        counts,
        last_acked_line: tracker.watermark(),
        outcome,
        error,
    }
}

/// Send one batch: retry 429 / 5xx, resend rejected docs to the rogue index.
async fn send_batch(es: &Elasticsearch, batch: Batch, retry: &RetryPolicy) -> BatchResult {
    let mut result = BatchResult {
        first_line: batch.first_line,
        last_line: batch.last_line,
        blank: batch.blank,
        ..BatchResult::default()
    };
    if batch.items.is_empty() {
        return result;
    }

    let rejected = match bulk_with_retry(es, batch.items, retry, &mut result.counts).await {
        Ok(rejected) => rejected,
        Err(e) => {
            result.error = Some(e);
            return result;
        }
    };

    let mut to_rogue = Vec::new();
    for (item, reason) in rejected {
        match item.target {
            Target::Main => to_rogue.push(into_rogue(item, reason)),
            Target::Rogue => give_up(&item, &reason, &mut result.counts),
        }
    }
    if !to_rogue.is_empty() {
        match bulk_with_retry(es, to_rogue, retry, &mut result.counts).await {
            Ok(rejected) => {
                for (item, reason) in rejected {
                    give_up(&item, &reason, &mut result.counts);
                }
            }
            Err(e) => result.error = Some(e),
        }
    }
    result
}

fn give_up(item: &Item, reason: &str, counts: &mut Counts) {
    counts.failed += 1;
    tracing::error!(
        id = %item.id,
        line = item.line,
        reason,
        "document could not be stored, not even in the rogue index"
    );
}

/// A doc rejected by the main index, as a rogue doc: same `_id`, plus `rogue_reason`.
fn into_rogue(item: Item, reason: String) -> Item {
    let body = match serde_json::from_str::<Value>(&item.body) {
        Ok(Value::Object(mut map)) => {
            map.insert("rogue_reason".into(), Value::String(reason));
            Value::Object(map)
        }
        _ => serde_json::json!({"rogue_reason": reason, "raw": item.body}),
    };
    Item {
        line: item.line,
        target: Target::Rogue,
        id: item.id,
        body: body.to_string(),
        version: None,
    }
}

enum BulkError {
    Retryable(String),
    Fatal(String),
}

async fn send_bulk(es: &Elasticsearch, items: &[Item]) -> Result<Vec<ItemOutcome>, BulkError> {
    let (status, body) = es_request(es, Method::Post, "/_bulk", Some(bulk_body(items)))
        .await
        .map_err(BulkError::Retryable)?;
    if !(200..300).contains(&status) {
        let text = String::from_utf8_lossy(&body);
        let msg = format!(
            "_bulk returned HTTP {status}: {}",
            text.chars().take(500).collect::<String>()
        );
        return Err(if is_retryable_status(status) {
            BulkError::Retryable(msg)
        } else {
            BulkError::Fatal(msg)
        });
    }
    parse_bulk(&body, items.len()).map_err(BulkError::Fatal)
}

/// Send `items`, retrying the retryable ones with backoff. Returns the rejected items.
async fn bulk_with_retry(
    es: &Elasticsearch,
    mut items: Vec<Item>,
    retry: &RetryPolicy,
    counts: &mut Counts,
) -> Result<Vec<(Item, String)>, String> {
    let mut rejected = Vec::new();
    let mut attempt = 0;
    loop {
        let last_error = match send_bulk(es, &items).await {
            Ok(outcomes) => {
                let mut again = Vec::new();
                let mut last = String::new();
                for (item, outcome) in items.into_iter().zip(outcomes) {
                    match outcome {
                        ItemOutcome::Indexed => counts.indexed += 1,
                        ItemOutcome::Overwrite => counts.overwrite += 1,
                        ItemOutcome::Rogue => counts.rogue += 1,
                        ItemOutcome::Retry(reason) => {
                            last = reason;
                            again.push(item);
                        }
                        ItemOutcome::Reject(reason) => rejected.push((item, reason)),
                    }
                }
                if again.is_empty() {
                    return Ok(rejected);
                }
                items = again;
                last
            }
            Err(BulkError::Retryable(e)) => e,
            Err(BulkError::Fatal(e)) => return Err(e),
        };
        match retry.delay(attempt) {
            Some(delay) => {
                tracing::warn!(
                    attempt = attempt + 1,
                    docs = items.len(),
                    delay_ms = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX),
                    error = %last_error,
                    "_bulk will be retried"
                );
                tokio::time::sleep(delay).await;
                attempt += 1;
            }
            None => {
                return Err(format!(
                    "{} documents still failing after {} attempts: {last_error}",
                    items.len(),
                    retry.max_attempts()
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::es::build_client;
    use elasticsearch::http::Url;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    fn es_json(status: u16, body: Value) -> ResponseTemplate {
        ResponseTemplate::new(status)
            .insert_header("x-elastic-product", "Elasticsearch")
            .set_body_json(body)
    }

    /// Fake `_bulk`: every item succeeds (alias `arxiv` → `arxiv-v1`), except docs whose
    /// id starts with `bad-map` sent to the alias, which fail with a mapping error.
    struct FakeBulk;

    impl Respond for FakeBulk {
        fn respond(&self, req: &Request) -> ResponseTemplate {
            let body = String::from_utf8_lossy(&req.body);
            let items: Vec<Value> = body
                .lines()
                .step_by(2)
                .map(|action| {
                    let a: Value = serde_json::from_str(action).unwrap();
                    let index = a["index"]["_index"].as_str().unwrap();
                    let id = a["index"]["_id"].as_str().unwrap();
                    if index == "arxiv" && id.starts_with("bad-map") {
                        json!({"index": {"_index": "arxiv-v1", "_id": id, "status": 400,
                            "error": {"type": "document_parsing_exception", "reason": "title"}}})
                    } else {
                        let index = if index == "arxiv" { "arxiv-v1" } else { index };
                        json!({"index": {"_index": index, "_id": id, "status": 201,
                                         "result": "created"}})
                    }
                })
                .collect();
            es_json(200, json!({"errors": false, "items": items}))
        }
    }

    /// Mock ES with alias `arxiv` → `arxiv-v1` and the given current `refresh_interval`.
    async fn mock_es(refresh: Option<&str>, bulk: impl Respond + 'static) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/_alias/arxiv"))
            .respond_with(es_json(
                200,
                json!({"arxiv-v1": {"aliases": {"arxiv": {"is_write_index": true}}}}),
            ))
            .mount(&server)
            .await;
        let settings = match refresh {
            Some(v) => json!({"arxiv-v1": {"settings": {"index.refresh_interval": v}}}),
            None => json!({}),
        };
        Mock::given(method("GET"))
            .and(path("/arxiv-v1/_settings/index.refresh_interval"))
            .respond_with(es_json(200, settings))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/arxiv-v1/_settings"))
            .respond_with(es_json(200, json!({"acknowledged": true})))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/_bulk"))
            .respond_with(bulk)
            .mount(&server)
            .await;
        server
    }

    fn client(server: &MockServer) -> Elasticsearch {
        build_client(&Url::parse(&server.uri()).unwrap()).unwrap()
    }

    fn fast_opts(mode: LoadMode) -> IngestOptions {
        IngestOptions {
            batch_size: 2,
            retry: RetryPolicy::exponential(Duration::from_millis(1), 5),
            ..IngestOptions::new(mode)
        }
    }

    /// The `refresh_interval` values PUT to the mock, in order (`None` = reset to default).
    async fn refresh_puts(server: &MockServer) -> Vec<Option<String>> {
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method.as_str() == "PUT")
            .map(|r| {
                let v: Value = serde_json::from_slice(&r.body).unwrap();
                v["index"]["refresh_interval"].as_str().map(str::to_owned)
            })
            .collect()
    }

    async fn bulk_calls(server: &MockServer) -> usize {
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path() == "/_bulk")
            .count()
    }

    const INPUT: &[u8] =
        b"{\"id\":\"a\"}\n{\"id\":\"b\"}\n\n{bad json\n{\"id\":\"bad-map-1\",\"title\":{}}\n";

    // U7
    #[tokio::test]
    async fn heavy_disables_refresh_then_restores_it() {
        let server = mock_es(None, FakeBulk).await;
        let report = run(
            &client(&server),
            INPUT,
            "in.json",
            &fast_opts(LoadMode::Heavy),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        println!("{}", report.to_json());
        let puts = refresh_puts(&server).await;
        println!("refresh PUTs: {puts:?}");
        assert_eq!(puts, vec![Some("-1".to_owned()), None]);
        assert_eq!(
            (
                report.read,
                report.indexed,
                report.rogue,
                report.failed,
                report.skipped
            ),
            (5, 2, 2, 0, 1)
        );
        assert_eq!(report.last_acked_line, 5);
        assert_eq!(report.outcome, Outcome::Completed);
        assert_eq!(report.exit_code(), 0);
        assert_eq!(report.warnings.count, 0);
    }

    #[tokio::test]
    async fn heavy_restores_previous_value_after_a_fatal_bulk_error() {
        let server = mock_es(
            Some("30s"),
            es_json(
                400,
                json!({"error": {"type": "illegal_argument_exception"}}),
            ),
        )
        .await;
        let report = run(
            &client(&server),
            INPUT,
            "in.json",
            &fast_opts(LoadMode::Heavy),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        println!("{}", report.to_json());
        assert_eq!(
            refresh_puts(&server).await,
            vec![Some("-1".to_owned()), Some("30s".to_owned())]
        );
        assert_eq!(report.outcome, Outcome::Aborted);
        assert!(report.error.as_deref().unwrap().contains("HTTP 400"));
        assert_eq!(report.exit_code(), 1);
    }

    // U8
    #[tokio::test]
    async fn stale_refresh_is_reset_with_a_warning() {
        let server = mock_es(Some("-1"), FakeBulk).await;
        let report = run(
            &client(&server),
            INPUT,
            "in.json",
            &fast_opts(LoadMode::Light),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        println!("{}", report.to_json());
        assert_eq!(refresh_puts(&server).await, vec![None]);
        assert_eq!(
            report.warnings,
            Warnings {
                count: 1,
                context: vec![refresh::STALE_WARNING.to_owned()]
            }
        );
    }

    // U9
    #[tokio::test]
    async fn light_mode_leaves_settings_alone() {
        let server = mock_es(None, FakeBulk).await;
        let report = run(
            &client(&server),
            INPUT,
            "in.json",
            &fast_opts(LoadMode::Light),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        println!("{}", report.to_json());
        assert!(refresh_puts(&server).await.is_empty());
        assert_eq!(report.outcome, Outcome::Completed);
    }

    // U10
    #[tokio::test]
    async fn es_unavailable_aborts_after_retries_and_restores_refresh() {
        let server = mock_es(None, es_json(503, json!({"error": "unavailable"}))).await;
        let opts = IngestOptions {
            batch_size: 100,
            ..fast_opts(LoadMode::Heavy)
        };
        let report = run(
            &client(&server),
            INPUT,
            "in.json",
            &opts,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        println!("{}", report.to_json());
        assert_eq!(bulk_calls(&server).await, 6, "1 try + 5 retries");
        assert_eq!(report.outcome, Outcome::Aborted);
        assert_eq!(report.last_acked_line, 0);
        assert!(
            report
                .error
                .as_deref()
                .unwrap()
                .contains("still failing after 6 attempts")
        );
        assert_eq!(report.exit_code(), 1);
        assert_eq!(
            refresh_puts(&server).await,
            vec![Some("-1".to_owned()), None]
        );
    }

    // U5 (end to end through the pipeline)
    #[tokio::test]
    async fn skip_and_limit_select_the_line_window() {
        let server = mock_es(None, FakeBulk).await;
        let input: String = (1..=10).map(|i| format!("{{\"id\":\"d{i}\"}}\n")).collect();
        let opts = IngestOptions {
            skip: 3,
            limit: Some(4),
            ..fast_opts(LoadMode::Light)
        };
        let report = run(
            &client(&server),
            input.as_bytes(),
            "in.json",
            &opts,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        println!("{}", report.to_json());
        assert_eq!((report.read, report.indexed), (4, 4));
        assert_eq!(report.last_acked_line, 7);

        let past_end = IngestOptions {
            skip: 50,
            ..fast_opts(LoadMode::Light)
        };
        let report = run(
            &client(&server),
            input.as_bytes(),
            "in.json",
            &past_end,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!((report.read, report.indexed, report.exit_code()), (0, 0, 0));
    }

    #[tokio::test]
    async fn cancelled_run_is_interrupted_and_restores_refresh() {
        let server = mock_es(None, FakeBulk).await;
        let cancel = CancellationToken::new();
        cancel.cancel();
        let report = run(
            &client(&server),
            INPUT,
            "in.json",
            &fast_opts(LoadMode::Heavy),
            cancel,
        )
        .await
        .unwrap();
        println!("{}", report.to_json());
        assert_eq!(report.outcome, Outcome::Interrupted);
        assert_eq!(report.exit_code(), 130);
        assert_eq!(
            refresh_puts(&server).await,
            vec![Some("-1".to_owned()), None]
        );
    }

    #[tokio::test]
    async fn missing_alias_is_a_setup_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/_alias/arxiv"))
            .respond_with(es_json(404, json!({"error": "alias [arxiv] missing"})))
            .mount(&server)
            .await;
        let err = run(
            &client(&server),
            INPUT,
            "in.json",
            &fast_opts(LoadMode::Light),
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
        println!("{err}");
        assert!(
            err.to_string()
                .starts_with("cannot prepare the index: GET /_alias/arxiv returned HTTP 404")
        );
    }

    #[test]
    fn rejected_doc_becomes_rogue_with_reason_and_same_id() {
        let item = Item {
            line: 9,
            target: Target::Main,
            id: "x".into(),
            body: "{\"id\":\"x\",\"title\":{}}".into(),
            version: Some(5),
        };
        let rogue = into_rogue(item, "mapping".into());
        let body: Value = serde_json::from_str(&rogue.body).unwrap();
        assert_eq!(rogue.target, Target::Rogue);
        assert_eq!(rogue.version, None, "rogue docs are not versioned");
        assert_eq!(rogue.id, "x");
        assert_eq!(
            body,
            json!({"id": "x", "title": {}, "rogue_reason": "mapping"})
        );
    }
}
