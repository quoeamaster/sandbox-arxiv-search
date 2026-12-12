//! Group parsed lines into `_bulk` batches and build the NDJSON request body.

use serde_json::json;

use super::ROGUE_INDEX;
use super::line::Parsed;
use crate::es::ALIAS;

/// Where a bulk item is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Alias `arxiv` (its write index).
    Main,
    /// `arxiv-rogue-v1`.
    Rogue,
}

impl Target {
    pub fn index(self) -> &'static str {
        match self {
            Target::Main => ALIAS,
            Target::Rogue => ROGUE_INDEX,
        }
    }
}

/// One document in a bulk request. `body` is single-line JSON.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub line: u64,
    pub target: Target,
    pub id: String,
    pub body: String,
    /// External version (main docs only, Q13); `None` for rogue docs.
    pub version: Option<u64>,
}

impl Item {
    /// Approximate size in the request body (action line + source line).
    fn size(&self) -> usize {
        self.id.len() + self.body.len() + 64
    }
}

/// A contiguous range of input lines and the items made from them.
/// Blank lines are part of the range but produce no item.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Batch {
    pub first_line: u64,
    pub last_line: u64,
    pub blank: u64,
    pub items: Vec<Item>,
    bytes: usize,
}

/// Collects lines into batches of at most `max_docs` items and about `max_bytes` of body.
#[derive(Debug)]
pub struct Batcher {
    max_docs: usize,
    max_bytes: usize,
    current: Option<Batch>,
}

impl Batcher {
    pub fn new(max_docs: usize, max_bytes: usize) -> Self {
        Self {
            max_docs: max_docs.max(1),
            max_bytes: max_bytes.max(1),
            current: None,
        }
    }

    /// Add line `line` (numbers must increase by 1). Returns the previous batch once it is
    /// full; a full batch is only closed when the next line arrives, or by [`Self::finish`].
    pub fn push(&mut self, line: u64, parsed: Parsed) -> Option<Batch> {
        let item = match parsed {
            Parsed::Blank => None,
            Parsed::Doc {
                id,
                source,
                version,
            } => Some(Item {
                line,
                target: Target::Main,
                id,
                body: source,
                version: Some(version),
            }),
            Parsed::Rogue { id, body } => Some(Item {
                line,
                target: Target::Rogue,
                id,
                body: body.to_string(),
                version: None,
            }),
        };

        // The open batch is full (doc count, or this item would pass the byte cap):
        // flush it, and this line starts the next batch.
        let mut flushed = None;
        if let Some(cur) = &self.current {
            let by_count = cur.items.len() >= self.max_docs;
            let by_bytes = item.as_ref().is_some_and(|item| {
                !cur.items.is_empty() && cur.bytes + item.size() > self.max_bytes
            });
            if by_count || by_bytes {
                flushed = self.current.take();
            }
        }

        let cur = self.current.get_or_insert_with(|| Batch {
            first_line: line,
            last_line: line,
            ..Batch::default()
        });
        cur.last_line = line;
        match item {
            None => cur.blank += 1,
            Some(item) => {
                cur.bytes += item.size();
                cur.items.push(item);
            }
        }

        flushed
    }

    /// The last, partial batch (may hold only blank lines).
    pub fn finish(&mut self) -> Option<Batch> {
        self.current.take()
    }
}

/// `_bulk` NDJSON body: an `index` action line, then the source line, for every item.
pub fn bulk_body(items: &[Item]) -> String {
    let mut out = String::with_capacity(items.iter().map(Item::size).sum());
    for item in items {
        let mut action = json!({"_index": item.target.index(), "_id": item.id});
        if let Some(version) = item.version {
            action["version"] = json!(version);
            action["version_type"] = json!("external_gte");
        }
        let action = json!({ "index": action });
        out.push_str(&action.to_string());
        out.push('\n');
        out.push_str(&item.body);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(id: &str) -> Parsed {
        Parsed::Doc {
            id: id.into(),
            source: format!("{{\"id\":\"{id}\"}}"),
            version: 7,
        }
    }

    // U2
    #[test]
    fn splits_by_doc_count() {
        let mut b = Batcher::new(2, usize::MAX);
        assert!(b.push(1, doc("a")).is_none());
        assert!(b.push(2, doc("b")).is_none());
        let first = b.push(3, Parsed::Blank).unwrap();
        assert!(b.push(4, doc("c")).is_none());
        let last = b.finish().unwrap();
        println!("first = {first:?}\nlast = {last:?}");
        assert_eq!(
            (first.first_line, first.last_line, first.items.len()),
            (1, 2, 2)
        );
        assert_eq!(
            (last.first_line, last.last_line, last.items.len()),
            (3, 4, 1)
        );
        assert_eq!(last.blank, 1);
        assert!(b.finish().is_none());
    }

    #[test]
    fn splits_by_byte_cap_and_keeps_line_ranges_contiguous() {
        // Each item is ~80 bytes; a 200-byte cap fits two.
        let mut b = Batcher::new(1000, 200);
        let mut batches = Vec::new();
        for line in 1..=5 {
            batches.extend(b.push(line, doc(&format!("id{line}"))));
        }
        batches.extend(b.finish());
        let ranges: Vec<_> = batches
            .iter()
            .map(|b| (b.first_line, b.last_line, b.items.len()))
            .collect();
        println!("{ranges:?}");
        assert_eq!(ranges, vec![(1, 2, 2), (3, 4, 2), (5, 5, 1)]);
    }

    #[test]
    fn one_oversized_item_still_gets_its_own_batch() {
        let mut b = Batcher::new(1000, 10);
        assert!(b.push(1, doc("big")).is_none());
        let first = b.push(2, doc("big2")).unwrap();
        assert_eq!(first.items.len(), 1);
        assert_eq!(b.finish().unwrap().items[0].id, "big2");
    }

    #[test]
    fn batch_size_one_never_holds_two_items() {
        let mut b = Batcher::new(1, 10);
        let mut batches: Vec<Batch> = (1..=3).filter_map(|l| b.push(l, doc("x"))).collect();
        batches.extend(b.finish());
        assert_eq!(batches.len(), 3);
        assert!(batches.iter().all(|b| b.items.len() == 1));
    }

    #[test]
    fn blank_only_batch_is_returned_by_finish() {
        let mut b = Batcher::new(10, 1000);
        assert!(b.push(1, Parsed::Blank).is_none());
        let only = b.finish().unwrap();
        assert_eq!((only.first_line, only.last_line, only.blank), (1, 1, 1));
        assert!(only.items.is_empty());
    }

    #[test]
    fn bulk_body_is_action_and_source_per_item() {
        let mut b = Batcher::new(10, usize::MAX);
        b.push(1, doc("0704.0001"));
        b.push(
            2,
            Parsed::Rogue {
                id: "f#L2".into(),
                body: json!({"rogue_reason": "bad"}),
            },
        );
        let body = bulk_body(&b.finish().unwrap().items);
        println!("{body}");
        assert_eq!(
            body,
            "{\"index\":{\"_id\":\"0704.0001\",\"_index\":\"arxiv\",\"version\":7,\"version_type\":\"external_gte\"}}\n\
             {\"id\":\"0704.0001\"}\n\
             {\"index\":{\"_id\":\"f#L2\",\"_index\":\"arxiv-rogue-v1\"}}\n\
             {\"rogue_reason\":\"bad\"}\n"
        );
    }
}
