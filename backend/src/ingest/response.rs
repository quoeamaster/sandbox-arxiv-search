//! Classify `_bulk` response items (PRD §3 "Bulk item results").

use serde::Deserialize;
use serde_json::Value;

use super::ROGUE_INDEX;

/// What happened to one bulk item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemOutcome {
    /// Stored in the main index as a new doc (`result: created`).
    Indexed,
    /// The id already existed: this copy replaced it (`result: updated`), or a newer copy is
    /// stored and this one was dropped (409 version conflict). See Q13.
    Overwrite,
    /// Stored in the rogue index (sent there, or rerouted by the ingest pipeline).
    Rogue,
    /// 429 or 5xx: send it again after the backoff.
    Retry(String),
    /// Any other error (mapping error, other 4xx): not worth retrying.
    Reject(String),
}

#[derive(Debug, Deserialize)]
struct BulkResponse {
    items: Vec<std::collections::HashMap<String, ItemResult>>,
}

#[derive(Debug, Deserialize)]
struct ItemResult {
    #[serde(rename = "_index")]
    index: Option<String>,
    status: u16,
    result: Option<String>,
    error: Option<Value>,
}

/// Whether a whole-request HTTP status is worth retrying.
pub fn is_retryable_status(status: u16) -> bool {
    status == 429 || status >= 500
}

fn classify(item: &ItemResult) -> ItemOutcome {
    if (200..300).contains(&item.status) {
        return if item.index.as_deref() == Some(ROGUE_INDEX) {
            ItemOutcome::Rogue
        } else if item.result.as_deref() == Some("updated") {
            ItemOutcome::Overwrite
        } else {
            ItemOutcome::Indexed
        };
    }
    let error_type = item.error.as_ref().and_then(|e| e["type"].as_str());
    if item.status == 409 && error_type == Some("version_conflict_engine_exception") {
        return ItemOutcome::Overwrite;
    }
    let reason = match &item.error {
        Some(err) => err.to_string(),
        None => format!("HTTP status {}", item.status),
    };
    if is_retryable_status(item.status) {
        ItemOutcome::Retry(reason)
    } else {
        ItemOutcome::Reject(reason)
    }
}

/// Parse a `_bulk` response body into one outcome per sent item, in order.
pub fn parse_bulk(body: &[u8], sent: usize) -> Result<Vec<ItemOutcome>, String> {
    let resp: BulkResponse =
        serde_json::from_slice(body).map_err(|e| format!("unreadable _bulk response: {e}"))?;
    if resp.items.len() != sent {
        return Err(format!(
            "_bulk response has {} items, {sent} were sent",
            resp.items.len()
        ));
    }
    resp.items
        .iter()
        .map(|op| {
            op.values()
                .next()
                .map(classify)
                .ok_or_else(|| "empty _bulk response item".to_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // U3
    #[test]
    fn items_are_classified_by_status_and_index() {
        let body = json!({"errors": true, "items": [
            {"index": {"_index": "arxiv-v1", "_id": "a", "status": 201}},
            {"index": {"_index": "arxiv-rogue-v1", "_id": "b", "status": 201}},
            {"index": {"_index": "arxiv-v1", "_id": "c", "status": 429,
                       "error": {"type": "es_rejected_execution_exception"}}},
            {"index": {"_index": "arxiv-v1", "_id": "d", "status": 503}},
            {"index": {"_index": "arxiv-v1", "_id": "e", "status": 400,
                       "error": {"type": "document_parsing_exception", "reason": "title"}}},
            {"index": {"_index": "arxiv-v1", "_id": "f", "status": 409,
                       "error": {"type": "version_conflict_engine_exception"}}},
        ]});
        let out = parse_bulk(body.to_string().as_bytes(), 6).unwrap();
        println!("{out:#?}");
        assert_eq!(out[0], ItemOutcome::Indexed);
        assert_eq!(out[1], ItemOutcome::Rogue);
        assert!(matches!(&out[2], ItemOutcome::Retry(r) if r.contains("es_rejected_execution")));
        assert_eq!(out[3], ItemOutcome::Retry("HTTP status 503".into()));
        assert!(
            matches!(&out[4], ItemOutcome::Reject(r) if r.contains("document_parsing_exception"))
        );
        // Since Q13 a version conflict means "a newer copy is stored": overwrite, not reject.
        assert_eq!(out[5], ItemOutcome::Overwrite);
    }

    #[test]
    fn duplicate_ids_are_overwrites() {
        let body = json!({"errors": true, "items": [
            {"index": {"_index": "arxiv-v1", "_id": "a", "status": 201, "result": "created"}},
            {"index": {"_index": "arxiv-v1", "_id": "a", "status": 200, "result": "updated"}},
            {"index": {"_index": "arxiv-v1", "_id": "a", "status": 409,
                       "error": {"type": "version_conflict_engine_exception",
                                 "reason": "[a]: version conflict, current version [3] is higher"}}},
            {"index": {"_index": "arxiv-v1", "_id": "b", "status": 409,
                       "error": {"type": "some_other_conflict"}}},
            {"index": {"_index": "arxiv-rogue-v1", "_id": "c", "status": 200, "result": "updated"}},
        ]});
        let out = parse_bulk(body.to_string().as_bytes(), 5).unwrap();
        println!("{out:#?}");
        assert_eq!(out[0], ItemOutcome::Indexed);
        assert_eq!(out[1], ItemOutcome::Overwrite);
        assert_eq!(
            out[2],
            ItemOutcome::Overwrite,
            "older copy lost to a newer one"
        );
        assert!(matches!(&out[3], ItemOutcome::Reject(r) if r.contains("some_other_conflict")));
        assert_eq!(
            out[4],
            ItemOutcome::Rogue,
            "rogue stays rogue even when updated"
        );
    }

    #[test]
    fn item_count_mismatch_is_an_error() {
        let body = json!({"items": [{"index": {"_index": "arxiv-v1", "status": 201}}]});
        let err = parse_bulk(body.to_string().as_bytes(), 2).unwrap_err();
        assert_eq!(err, "_bulk response has 1 items, 2 were sent");
    }

    #[test]
    fn garbage_body_is_an_error() {
        assert!(
            parse_bulk(b"<html>", 1)
                .unwrap_err()
                .starts_with("unreadable")
        );
    }

    #[test]
    fn retryable_statuses() {
        assert!(is_retryable_status(429));
        assert!(is_retryable_status(502));
        assert!(!is_retryable_status(400));
        assert!(!is_retryable_status(413));
    }
}
