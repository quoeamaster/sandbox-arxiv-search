//! Typed Query DSL for `GET /api/v1/search` (sub-PRD #4 D1, hub Q16).
//! User input never reaches `query_string` / `simple_query_string`: `q` is only ever the
//! `query` text of a `combined_fields`, so Lucene syntax has no meaning (E7).
//! `combined_fields` treats the searched fields as one, so with `and` every word must
//! appear somewhere across them, not all in the same field (A1, hub Q18).

use serde_json::{Value, json};

use super::params::{SearchParams, Sort};

/// Fields searched by `q`; the title weighs most.
pub const SEARCH_FIELDS: [&str; 5] = ["title^3", "abstract", "authors", "comments", "journal-ref"];
/// Fields loaded for a summary hit (`abstract` is cut to a snippet afterwards).
pub const SUMMARY_SOURCE: [&str; 6] = [
    "id",
    "title",
    "authors",
    "categories",
    "update_date",
    "abstract",
];
/// Category buckets returned in the facets (the index has 176 distinct categories).
pub const CATEGORY_FACET_SIZE: u32 = 50;

pub fn build_search(p: &SearchParams) -> Value {
    let must = match &p.q {
        Some(q) => json!({
            "combined_fields": {
                "query": q,
                "operator": p.operator.as_str(),
                "fields": SEARCH_FIELDS
            }
        }),
        None => json!({ "match_all": {} }),
    };

    let mut filter = Vec::new();
    if !p.categories.is_empty() {
        filter.push(json!({ "terms": { "categories": p.categories } }));
    }
    if p.from.is_some() || p.to.is_some() {
        let mut range = serde_json::Map::new();
        if let Some(f) = &p.from {
            range.insert("gte".into(), json!(f));
        }
        if let Some(t) = &p.to {
            range.insert("lte".into(), json!(t));
        }
        range.insert("format".into(), json!("yyyy-MM-dd"));
        filter.push(json!({ "range": { "update_date": range } }));
    }
    if let Some(a) = &p.author {
        filter.push(json!({ "match": { "authors": { "query": a, "operator": "and" } } }));
    }
    if let Some(l) = &p.license {
        filter.push(json!({ "term": { "license": l } }));
    }

    let sort = match p.sort {
        Sort::Relevance => json!(["_score"]),
        Sort::Date => json!([{ "update_date": "desc" }, "_score"]),
    };

    json!({
        "query": { "bool": { "must": [must], "filter": filter } },
        "from": p.offset(),
        "size": p.size,
        "sort": sort,
        "track_total_hits": true,
        "_source": SUMMARY_SOURCE,
        "aggs": {
            "categories": { "terms": { "field": "categories", "size": CATEGORY_FACET_SIZE } },
            "years": {
                "date_histogram": {
                    "field": "update_date",
                    "calendar_interval": "year",
                    "format": "yyyy",
                    "min_doc_count": 1
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::v1::params::parse_query;

    fn build(raw: &str) -> Value {
        build_search(&parse_query(Some(raw)).unwrap())
    }

    fn filters(body: &Value) -> &Vec<Value> {
        body["query"]["bool"]["filter"].as_array().unwrap()
    }

    // U2: keyword query
    #[test]
    fn q_becomes_combined_fields_with_boosts_and_operator() {
        let b = build("q=dark+matter");
        let mm = &b["query"]["bool"]["must"][0]["combined_fields"];
        assert_eq!(mm["query"], "dark matter");
        assert_eq!(mm["operator"], "and", "A1: default and");
        assert!(!b.to_string().contains("multi_match"), "{b}");
        assert_eq!(
            mm["fields"],
            json!(["title^3", "abstract", "authors", "comments", "journal-ref"])
        );
        assert!(filters(&b).is_empty());
        assert_eq!(b["sort"][0], "_score");
    }

    // U2 / A1
    #[test]
    fn operator_or_is_passed_and_ignored_without_q() {
        let b = build("q=dark+matter&operator=or");
        assert_eq!(
            b["query"]["bool"]["must"][0]["combined_fields"]["operator"],
            "or"
        );
        // E14: no q → match_all, the operator appears nowhere
        let b = build("operator=or");
        assert_eq!(b["query"]["bool"]["must"][0], json!({"match_all": {}}));
        assert!(!b.to_string().contains("operator\":\"or"), "{b}");
    }

    // U2 / E1
    #[test]
    fn no_q_is_match_all_sorted_by_date() {
        let b = build("");
        assert_eq!(b["query"]["bool"]["must"][0], json!({"match_all": {}}));
        assert_eq!(b["sort"][0], json!({"update_date": "desc"}));
        assert!(b["aggs"]["categories"].is_object(), "facets with no q too");
    }

    #[test]
    fn each_filter_alone() {
        let f = build("category=cs.AI&category=cs.LG");
        assert_eq!(
            filters(&f)[0],
            json!({"terms": {"categories": ["cs.AI", "cs.LG"]}})
        );

        let f = build("from=2020-01-01");
        assert_eq!(
            filters(&f)[0],
            json!({"range": {"update_date": {"gte": "2020-01-01", "format": "yyyy-MM-dd"}}})
        );
        let f = build("to=2020-12-31");
        assert_eq!(
            filters(&f)[0],
            json!({"range": {"update_date": {"lte": "2020-12-31", "format": "yyyy-MM-dd"}}})
        );

        let f = build("author=Hawking");
        assert_eq!(
            filters(&f)[0],
            json!({"match": {"authors": {"query": "Hawking", "operator": "and"}}})
        );

        let f = build("license=http://creativecommons.org/licenses/by/4.0/");
        assert_eq!(
            filters(&f)[0],
            json!({"term": {"license": "http://creativecommons.org/licenses/by/4.0/"}})
        );
    }

    #[test]
    fn all_filters_combined() {
        let b = build(
            "q=x&category=hep-th&from=2019-01-01&to=2020-01-01&author=Witten&license=L&sort=date",
        );
        let kinds: Vec<&str> = filters(&b)
            .iter()
            .map(|f| f.as_object().unwrap().keys().next().unwrap().as_str())
            .collect();
        assert_eq!(kinds, ["terms", "range", "match", "term"]);
        assert_eq!(b["sort"][0], json!({"update_date": "desc"}));
        assert!(b["query"]["bool"]["must"][0]["combined_fields"].is_object());
    }

    #[test]
    fn paging_source_and_aggs() {
        let b = build("page=3&size=25");
        assert_eq!(b["from"], 50);
        assert_eq!(b["size"], 25);
        assert_eq!(b["track_total_hits"], true);
        assert_eq!(b["_source"], json!(SUMMARY_SOURCE));
        assert_eq!(b["aggs"]["categories"]["terms"]["field"], "categories");
        assert_eq!(b["aggs"]["categories"]["terms"]["size"], 50);
        let years = &b["aggs"]["years"]["date_histogram"];
        assert_eq!(years["field"], "update_date");
        assert_eq!(years["calendar_interval"], "year");
        assert_eq!(years["format"], "yyyy");
    }

    // U3 / E7: Lucene syntax stays plain text inside combined_fields only
    #[test]
    fn lucene_syntax_never_reaches_a_query_parser() {
        let raw = "title:foo AND \"bar* OR (baz";
        let b = build(&format!(
            "q={}",
            form_urlencoded::byte_serialize(raw.as_bytes()).collect::<String>()
        ));
        assert_eq!(
            b["query"]["bool"]["must"][0]["combined_fields"]["query"],
            raw
        );
        let text = b.to_string();
        assert!(!text.contains("query_string"), "{text}");
        assert!(!text.contains("simple_query_string"), "{text}");
    }
}
