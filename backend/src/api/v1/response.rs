//! Maps an ES `_search` / `_doc` body to the API response (sub-PRD #4 §3). Pure.

use serde::Serialize;
use serde_json::Value;

use super::params::SearchParams;
use crate::api::error::ApiError;

/// Characters kept in `abstract_snippet`.
pub const SNIPPET_CHARS: usize = 300;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SearchResponse {
    pub total: u64,
    pub total_relation: String,
    /// Operator applied to `q` (`and` / `or`); `None` (JSON `null`) without `q` (A1, E14).
    pub operator: Option<&'static str>,
    pub page: u32,
    pub size: u32,
    pub hits: Vec<Hit>,
    pub facets: Facets,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    pub id: String,
    pub title: Option<String>,
    pub authors: Option<String>,
    pub categories: Vec<String>,
    pub update_date: Option<String>,
    pub abstract_snippet: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Facets {
    pub categories: Vec<Bucket<String>>,
    pub years: Vec<Bucket<i32>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Bucket<K> {
    pub key: K,
    pub count: u64,
}

fn unexpected(what: &str) -> ApiError {
    ApiError::Internal(format!("unexpected Elasticsearch response: {what}"))
}

pub fn map_search(body: &Value, p: &SearchParams) -> Result<SearchResponse, ApiError> {
    let total = &body["hits"]["total"];
    let hits = body["hits"]["hits"]
        .as_array()
        .ok_or_else(|| unexpected("no hits.hits"))?
        .iter()
        .map(map_hit)
        .collect::<Result<_, _>>()?;
    Ok(SearchResponse {
        total: total["value"]
            .as_u64()
            .ok_or_else(|| unexpected("no hits.total.value"))?,
        total_relation: total["relation"].as_str().unwrap_or("eq").to_owned(),
        operator: p.q.as_ref().map(|_| p.operator.as_str()),
        page: p.page,
        size: p.size,
        hits,
        facets: map_facets(&body["aggregations"])?,
    })
}

fn map_hit(hit: &Value) -> Result<Hit, ApiError> {
    let id = hit["_id"]
        .as_str()
        .ok_or_else(|| unexpected("hit without _id"))?;
    let src = &hit["_source"];
    let text = |k: &str| src[k].as_str().map(str::to_owned);
    Ok(Hit {
        id: id.to_owned(),
        title: text("title"),
        authors: text("authors"),
        categories: categories(&src["categories"]),
        update_date: text("update_date"),
        abstract_snippet: src["abstract"].as_str().map(|a| snippet(a, SNIPPET_CHARS)),
    })
}

/// `categories` is an array in v2; a space-separated string is accepted too.
fn categories(v: &Value) -> Vec<String> {
    match v {
        Value::Array(items) => items
            .iter()
            .filter_map(|c| c.as_str().map(str::to_owned))
            .collect(),
        Value::String(s) => s.split_whitespace().map(str::to_owned).collect(),
        _ => Vec::new(),
    }
}

fn map_facets(aggs: &Value) -> Result<Facets, ApiError> {
    let buckets = |name: &str| {
        aggs[name]["buckets"]
            .as_array()
            .ok_or_else(|| unexpected(&format!("no aggregations.{name}.buckets")))
    };
    let count = |b: &Value| b["doc_count"].as_u64().unwrap_or(0);
    let categories = buckets("categories")?
        .iter()
        .filter_map(|b| {
            Some(Bucket {
                key: b["key"].as_str()?.to_owned(),
                count: count(b),
            })
        })
        .collect();
    // E12: every year is counted as it is, pre-1991 included.
    let years = buckets("years")?
        .iter()
        .filter_map(|b| {
            Some(Bucket {
                key: b["key_as_string"].as_str()?.parse().ok()?,
                count: count(b),
            })
        })
        .collect();
    Ok(Facets { categories, years })
}

/// The full `_source` of one paper, with `id` set from `_id`.
pub fn map_paper(doc: &Value) -> Result<Value, ApiError> {
    let id = doc["_id"]
        .as_str()
        .ok_or_else(|| unexpected("doc without _id"))?;
    let mut source = doc["_source"]
        .as_object()
        .cloned()
        .ok_or_else(|| unexpected("doc without _source"))?;
    source.insert("id".into(), Value::String(id.to_owned()));
    Ok(Value::Object(source))
}

/// First `max` characters (never mid-UTF-8), whitespace-trimmed, `…` appended if cut.
pub fn snippet(text: &str, max: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(max) {
        None => text.to_owned(),
        Some((cut, _)) => format!("{}…", text[..cut].trim_end()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::v1::params::parse_query;
    use serde_json::json;

    fn es_body() -> Value {
        json!({
            "hits": {
                "total": {"value": 2, "relation": "eq"},
                "hits": [
                    {"_id": "2101.00001", "_source": {
                        "id": "2101.00001", "title": "A title", "authors": "A. Author",
                        "categories": ["cs.AI", "cs.LG"], "update_date": "2021-01-04",
                        "abstract": "  Short abstract.  "
                    }},
                    {"_id": "math-ph/0002004", "_source": {"categories": "math-ph math.MP"}}
                ]
            },
            "aggregations": {
                "categories": {"buckets": [{"key": "cs.AI", "doc_count": 1}]},
                "years": {"buckets": [
                    {"key": 631152000000_i64, "key_as_string": "1990", "doc_count": 3},
                    {"key": 1609459200000_i64, "key_as_string": "2021", "doc_count": 1}
                ]}
            }
        })
    }

    // U4: hit → summary, buckets → facets
    #[test]
    fn maps_hits_totals_and_facets() {
        let p = parse_query(Some("q=x&page=2&size=5")).unwrap();
        let r = map_search(&es_body(), &p).unwrap();
        assert_eq!((r.total, r.total_relation.as_str()), (2, "eq"));
        assert_eq!((r.page, r.size), (2, 5));
        assert_eq!(
            r.hits[0],
            Hit {
                id: "2101.00001".into(),
                title: Some("A title".into()),
                authors: Some("A. Author".into()),
                categories: vec!["cs.AI".into(), "cs.LG".into()],
                update_date: Some("2021-01-04".into()),
                abstract_snippet: Some("Short abstract.".into()),
            }
        );
        assert_eq!(r.hits[1].id, "math-ph/0002004");
        assert_eq!(r.hits[1].categories, ["math-ph", "math.MP"]);
        assert_eq!(r.hits[1].title, None);
        assert_eq!(
            r.facets.categories,
            [Bucket {
                key: "cs.AI".to_owned(),
                count: 1
            }]
        );
        // E12: a pre-1991 year is kept as it is
        assert_eq!(
            r.facets.years,
            [
                Bucket {
                    key: 1990,
                    count: 3
                },
                Bucket {
                    key: 2021,
                    count: 1
                }
            ]
        );
    }

    // U4 / A1: operator echo
    #[test]
    fn operator_is_echoed_and_null_without_q() {
        let echo = |raw: &str| {
            map_search(&es_body(), &parse_query(Some(raw)).unwrap())
                .unwrap()
                .operator
        };
        assert_eq!(echo("q=x"), Some("and"));
        assert_eq!(echo("q=x&operator=or"), Some("or"));
        assert_eq!(echo("operator=or"), None);
        let json =
            serde_json::to_value(map_search(&es_body(), &parse_query(None).unwrap()).unwrap())
                .unwrap();
        assert_eq!(
            json["operator"],
            Value::Null,
            "serialized as null, not omitted"
        );
    }

    #[test]
    fn gte_relation_is_passed_through() {
        let mut b = es_body();
        b["hits"]["total"]["relation"] = json!("gte");
        let r = map_search(&b, &parse_query(None).unwrap()).unwrap();
        assert_eq!(r.total_relation, "gte");
    }

    #[test]
    fn malformed_es_body_is_internal() {
        let p = parse_query(None).unwrap();
        for body in [json!({}), json!({"hits": {"hits": []}})] {
            assert!(matches!(map_search(&body, &p), Err(ApiError::Internal(_))));
        }
        let mut no_aggs = es_body();
        no_aggs.as_object_mut().unwrap().remove("aggregations");
        assert!(matches!(
            map_search(&no_aggs, &p),
            Err(ApiError::Internal(_))
        ));
    }

    #[test]
    fn snippet_cuts_on_char_boundary() {
        assert_eq!(snippet("short", 300), "short");
        assert_eq!(snippet("abcdef", 3), "abc…");
        assert_eq!(snippet("abc def", 4), "abc…", "trailing space trimmed");
        // Multi-byte input: 'é' is 2 bytes and '量' is 3 bytes; a byte cut would panic.
        assert_eq!(snippet("éééé", 2), "éé…");
        assert_eq!(snippet("量子力学の理論", 4), "量子力学…");
        assert_eq!(snippet("exactly", 7), "exactly", "no cut at exact length");
        let long = "x".repeat(SNIPPET_CHARS + 50);
        assert_eq!(
            snippet(&long, SNIPPET_CHARS).chars().count(),
            SNIPPET_CHARS + 1
        );
    }

    #[test]
    fn paper_gets_id_from_underscore_id() {
        let doc = json!({"_id": "math-ph/0002004", "found": true, "_source": {"title": "T"}});
        assert_eq!(
            map_paper(&doc).unwrap(),
            json!({"title": "T", "id": "math-ph/0002004"})
        );
        assert!(matches!(
            map_paper(&json!({"_id": "x"})),
            Err(ApiError::Internal(_))
        ));
    }
}
