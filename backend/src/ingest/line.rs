//! One NDJSON line → what to send (PRD §3 "Routing per line").

use serde_json::{Value, json};

/// What one input line becomes.
#[derive(Debug, Clone, PartialEq)]
pub enum Parsed {
    /// A record for alias `arxiv`: its `_id`, the line as sent (line ending removed) and its
    /// external version (see [`doc_version`]).
    Doc {
        id: String,
        source: String,
        version: u64,
    },
    /// A bad line, sent straight to the rogue index.
    Rogue { id: String, body: Value },
    /// Empty or whitespace-only: not sent, counted as skipped.
    Blank,
}

/// Line numbers are multiplied into the low digits of a version: `date × LINE_FACTOR + line`.
pub const LINE_FACTOR: u64 = 1_000_000_000;

/// External version of a doc (Q13): newer `update_date` wins; same date → later line wins.
/// A missing or invalid `update_date` (not `yyyy-MM-dd`) counts as the oldest date (0).
pub fn doc_version(update_date: Option<&str>, line: u64) -> u64 {
    date_number(update_date).unwrap_or(0) * LINE_FACTOR + line % LINE_FACTOR
}

/// `yyyy-MM-dd` → `yyyymmdd`, with month 1–12 and day 1–31.
fn date_number(date: Option<&str>) -> Option<u64> {
    let b = date?.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<u64> {
        let part = &b[r];
        part.iter()
            .all(u8::is_ascii_digit)
            .then(|| part.iter().fold(0, |n, d| n * 10 + u64::from(d - b'0')))
    };
    let (year, month, day) = (num(0..4)?, num(5..7)?, num(8..10)?);
    ((1..=12).contains(&month) && (1..=31).contains(&day))
        .then_some(year * 10_000 + month * 100 + day)
}

/// `_id` of a rogue doc made from a bad line: `<source>#L<N>`, so a rerun overwrites it.
pub fn rogue_line_id(source: &str, line: u64) -> String {
    format!("{source}#L{line}")
}

/// Parse one raw line (with or without its trailing `\n`). `line` is the 1-based line number
/// in the whole input, `source` the input name (file name).
pub fn parse_line(raw: &[u8], line: u64, source: &str) -> Parsed {
    let text = String::from_utf8_lossy(raw);
    let trimmed = text.trim_end_matches(['\n', '\r']);
    if trimmed.trim().is_empty() {
        return Parsed::Blank;
    }
    let rogue = |reason: String| Parsed::Rogue {
        id: rogue_line_id(source, line),
        body: json!({
            "rogue_reason": reason,
            "raw": trimmed,
            "source": source,
            "line": line,
        }),
    };
    if std::str::from_utf8(raw).is_err() {
        return rogue(format!("invalid UTF-8 at line {line}"));
    }
    match serde_json::from_str::<Value>(trimmed) {
        Err(e) => rogue(format!("invalid JSON at line {line}: {e}")),
        Ok(Value::Object(map)) => match map.get("id") {
            Some(Value::String(id)) if !id.trim().is_empty() => Parsed::Doc {
                id: id.clone(),
                source: trimmed.to_owned(),
                version: doc_version(map.get("update_date").and_then(Value::as_str), line),
            },
            Some(Value::String(_)) => rogue(format!("empty `id` at line {line}")),
            Some(other) => rogue(format!(
                "`id` is not a string at line {line} (found {})",
                json_type(other)
            )),
            None => rogue(format!("missing `id` at line {line}")),
        },
        Ok(other) => rogue(format!(
            "not a JSON object at line {line} (found {})",
            json_type(&other)
        )),
    }
}

fn json_type(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(p: &Parsed) -> &str {
        match p {
            Parsed::Rogue { body, .. } => body["rogue_reason"].as_str().unwrap(),
            other => panic!("expected rogue, got {other:?}"),
        }
    }

    // U1
    #[test]
    fn valid_line_is_a_doc_with_its_id() {
        let p = parse_line(b"{\"id\":\"0704.0001\",\"title\":\"T\"}\n", 1, "dump.json");
        println!("{p:?}");
        assert_eq!(
            p,
            Parsed::Doc {
                id: "0704.0001".into(),
                source: "{\"id\":\"0704.0001\",\"title\":\"T\"}".into(),
                version: 1,
            }
        );
    }

    #[test]
    fn doc_version_orders_by_date_then_line() {
        let old = doc_version(Some("2007-05-23"), 3_134_413);
        let new = doc_version(Some("2026-06-03"), 10);
        let same_date_later = doc_version(Some("2026-06-03"), 11);
        println!("old = {old}, new = {new}, same date later line = {same_date_later}");
        assert_eq!(new, 20_260_603 * LINE_FACTOR + 10);
        assert!(new > old, "newer date wins even from an earlier line");
        assert!(same_date_later > new, "same date: later line wins");
    }

    #[test]
    fn missing_or_invalid_update_date_is_oldest() {
        for bad in [
            None,
            Some(""),
            Some("2024-13-01"),
            Some("2024-01-32"),
            Some("24-01-01"),
            Some("2024/01/01"),
            Some("abcd-ef-gh"),
        ] {
            assert_eq!(doc_version(bad, 5), 5, "{bad:?}");
        }
        assert!(doc_version(Some("1990-01-01"), 1) > doc_version(None, 999_999));
    }

    #[test]
    fn parsed_doc_carries_its_version() {
        let p = parse_line(b"{\"id\":\"a\",\"update_date\":\"2024-05-05\"}", 42, "f");
        println!("{p:?}");
        assert!(
            matches!(p, Parsed::Doc { version, .. } if version == 20_240_505 * LINE_FACTOR + 42)
        );
    }

    #[test]
    fn crlf_line_ending_is_removed() {
        let p = parse_line(b"{\"id\":\"a\"}\r\n", 1, "f");
        assert!(matches!(p, Parsed::Doc { ref source, .. } if source == "{\"id\":\"a\"}"));
    }

    #[test]
    fn invalid_json_goes_to_rogue_with_line_id_and_raw() {
        let p = parse_line(b"{not json\n", 7, "dump.json");
        println!("{p:?}");
        let Parsed::Rogue { id, body } = &p else {
            panic!("{p:?}")
        };
        assert_eq!(id, "dump.json#L7");
        assert_eq!(body["raw"], "{not json");
        assert_eq!(body["line"], 7);
        assert_eq!(body["source"], "dump.json");
        assert!(reason(&p).starts_with("invalid JSON at line 7: "), "{p:?}");
    }

    #[test]
    fn missing_empty_and_non_string_id_go_to_rogue() {
        let missing = parse_line(b"{\"title\":\"x\"}", 3, "f");
        let empty = parse_line(b"{\"id\":\"  \"}", 4, "f");
        let number = parse_line(b"{\"id\":42}", 5, "f");
        let array = parse_line(b"[1,2]", 6, "f");
        for p in [&missing, &empty, &number, &array] {
            println!("{p:?}");
        }
        assert_eq!(reason(&missing), "missing `id` at line 3");
        assert_eq!(reason(&empty), "empty `id` at line 4");
        assert_eq!(
            reason(&number),
            "`id` is not a string at line 5 (found number)"
        );
        assert_eq!(reason(&array), "not a JSON object at line 6 (found array)");
    }

    #[test]
    fn invalid_utf8_goes_to_rogue() {
        let p = parse_line(b"{\"id\":\"\xff\"}\n", 2, "f");
        println!("{p:?}");
        assert_eq!(reason(&p), "invalid UTF-8 at line 2");
    }

    #[test]
    fn blank_lines_are_skipped() {
        for raw in [&b"\n"[..], b"   \n", b"\r\n", b""] {
            assert_eq!(parse_line(raw, 1, "f"), Parsed::Blank);
        }
    }
}
