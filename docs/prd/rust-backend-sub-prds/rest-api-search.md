# Sub-PRD #4: REST search API

> This is a sub-PRD and MUST be paired with the parent PRD: [rust-backend-overview.md](../rust-backend-overview.md)

| | |
|---|---|
| Hub row | §7 #4 (Priority 1) |
| Status | Done 2026-12-12. 120 tests pass (92 unit, 28 in `tests/`, incl. U1–U6, I1–I9); clippy clean; `curl` smoke on the full index (e.g. `q=quantum entanglement&category=quant-ph`: 155,454 hits, 357 ms) |
| Addition A1 | Done 2026-12-12: `q` operator `and` (default) / `or`, via `combined_fields` (hub Q18). 124 tests pass (95 unit, 29 in `tests/`, incl. I10). `q=quantum entanglement&category=quant-ph`: `and` 24,464 hits vs `or` 155,454 |
| Hub decisions | Q15 (path versioning), Q16 (Query DSL only), Q17 (`CORS_ORIGINS`), Q18 (`q` operator) |

## 1. Goal and users

- **Goal:** a read-only, versioned search API over the alias `arxiv` (`arxiv-v2`, ~3.25M papers).
- **Users:**
  - the Vue frontend (F0/F1)
  - direct callers: `curl` and scripts
- **v1 lets them:**
  - keyword search
  - filter by category, date range, author and license
  - page and sort the results
  - get facet counts
  - open one paper by id

## 2. Scope and non-goals

### In scope

| Item | Decision |
|---|---|
| Endpoints | `GET /api/v1/search`, `GET /api/v1/papers/{id}` |
| Fields searched by `q` | `title^3`, `abstract`, `authors`, `comments`, `journal-ref` |
| `q` operator (A1) | `and` (default) / `or`; words match across fields (`combined_fields`) |
| Filters | `category` (several values), `from`/`to` on `update_date`, `author`, `license` |
| Facets | counts per category and per year (`update_date`) |
| Paging | `page` + `size` (default 20, max 100), window capped at 10,000 hits |
| Sort | `relevance` (default when `q` is set), `date` (newest `update_date` first) |
| `/api/health` | unchanged, stays unversioned |

### Non-goals (future features, not in #4)

- Auth: the API stays localhost-only (hub Q3)
- Autocomplete / suggestions
- "More like this"
- Highlighting of matched terms
- Sort options other than `relevance` and `date`
- Cursor paging (`search_after`) beyond the 10k window
- Writes of any kind (ingest over HTTP is #6)

## 3. Inputs and outputs

### Paths (Q15)

- Versioned: `/api/v1/…`. A future `/api/v2/…` can change shapes without breaking v1 callers.
- `/api/health` stays where it is (it's an ops endpoint).

### `GET /api/v1/search`

| Param | Type | Default | Rule |
|---|---|---|---|
| `q` | string | – | optional, plain text (D1) |
| `category` | string, repeatable (`?category=cs.AI&category=cs.LG`) | – | exact match, OR across the values |
| `from`, `to` | `YYYY-MM-DD` | – | inclusive range on `update_date`; `from` ≤ `to` |
| `author` | string | – | `match` on `authors`, `operator: and` |
| `license` | string | – | exact match |
| `operator` (A1) | `and` \| `or` | `and` | lowercase only; only applies with `q` (E13, E14) |
| `sort` | `relevance` \| `date` | `relevance` with `q`, `date` without | – |
| `page` | int ≥ 1 | 1 | `page × size` ≤ 10,000 |
| `size` | int 1–100 | 20 | – |

Response `200`:

```json
{
  "total": 1234,
  "total_relation": "eq",
  "operator": "and",
  "page": 1,
  "size": 20,
  "hits": [
    {
      "id": "2101.00001",
      "title": "…",
      "authors": "…",
      "categories": ["cs.AI"],
      "update_date": "2021-01-04",
      "abstract_snippet": "first ~300 chars…"
    }
  ],
  "facets": {
    "categories": [{ "key": "cs.AI", "count": 120 }],
    "years": [{ "key": 2021, "count": 80 }]
  }
}
```

- `total_relation` comes from ES `hits.total.relation` (`eq` or `gte`). Set `track_total_hits: true` so it's always `eq`.
- `abstract_snippet` is cut at a character boundary (not mid-UTF-8) and gets `…` if cut.

### `GET /api/v1/papers/{id}`

- The `{*id}` route captures the rest of the path, so old-style ids like `math-ph/0002004` work (E8).
- `200`: the full `_source` plus `id`.
- `404` if not found (E9).

### Query DSL (D1, hub Q16)

- `q` is **never** passed to `query_string` or `simple_query_string`.
- A pure function `build_search(params) -> serde_json::Value` builds:

```json
{
  "query": { "bool": {
    "must":   [ { "combined_fields": { "query": "<q>", "operator": "<and|or>",
                  "fields": ["title^3", "abstract", "authors", "comments", "journal-ref"] } } ],
    "filter": [ { "terms": { "categories": ["…"] } },
                { "range": { "update_date": { "gte": "<from>", "lte": "<to>" } } },
                { "match": { "authors": { "query": "<author>", "operator": "and" } } },
                { "term":  { "license": "<license>" } } ] } },
  "from": 0, "size": 20,
  "sort": ["_score"],
  "track_total_hits": true,
  "_source": ["id", "title", "authors", "categories", "update_date", "abstract"],
  "aggs": {
    "categories": { "terms": { "field": "categories", "size": 50 } },
    "years": { "date_histogram": { "field": "update_date", "calendar_interval": "year", "format": "yyyy", "min_doc_count": 1 } }
  }
}
```

- No `q` → `must: [{ "match_all": {} }]`.
- A1: `q` uses `combined_fields`, which treats the five fields as one field. With `and`, every word must appear somewhere across them. Not `best_fields`: that needs every word in one field.
- Example, `q=quantum entanglement`:

  | Paper | `title` | `abstract` | `and` | `or` |
  |---|---|---|---|---|
  | A | Quantum entanglement of qubits | … | ✔ | ✔ |
  | B | Quantum gravity | …entanglement entropy… | ✔ (cross-field) | ✔ |
  | C | Spin chains | …entanglement in classical systems… | – | ✔ |
  | D | Quantum dots | …electron transport… | – | ✔ |

- `combined_fields` needs the same analyzer on every field: all five use the standard analyzer (`0002`).
- Response `operator`: the operator applied, `"and"` / `"or"`, or `null` without `q`.
- A filter is left out when its param isn't set.
- `sort=date` → `[{ "update_date": "desc" }, "_score"]`.

### Errors (E11)

- Shape for every error: `{"error": {"code": "<code>", "message": "<text>"}}`

| Code | HTTP | When |
|---|---|---|
| `bad_request` | 400 | validation failed (E2–E4, E6) |
| `not_found` | 404 | unknown paper id (E9) |
| `unavailable` | 503 | ES down, unreachable or timed out (E10) |
| `internal` | 500 | unexpected ES response |

## 4. Edge cases

| # | Case | Behaviour |
|---|---|---|
| E1 | `q` empty or missing | match all papers (filters still apply), facets included, default `sort=date` |
| E2 | `page × size` > 10,000 | 400; the message gives the max `page` for this `size` |
| E3 | `size` > 100 or < 1, `page` < 1, not an int | 400, no silent clamping |
| E4 | `from`/`to` not `YYYY-MM-DD`, or `from` > `to` | 400 |
| E5 | `category` / `license` value doesn't exist | 200, 0 hits |
| E6 | unknown query param (e.g. `qq=`) | 400 |
| E7 | Lucene syntax in `q` (`title:foo AND`, `"`, `*`) | treated as plain words by `combined_fields` (A1), never a parse error |
| E8 | old-style id with `/` in `/papers/{id}` | accepted (rest-of-path capture) |
| E9 | paper not found | 404 |
| E10 | ES down / timeout | 503, same error shape (matches `/api/health`) |
| E11 | any error | JSON error shape from §3 |
| E12 | the 67 pre-1991 dates in the year facet | counted as they are, no special handling |
| E13 | `operator` not `and`/`or` (incl. `AND`), or given twice (A1) | 400 |
| E14 | `operator` without `q` (A1) | accepted and ignored; response `operator: null` |

## 5. Constraints

| # | Constraint |
|---|---|
| C1 | CORS: `tower-http` `cors` layer allows the origins in `CORS_ORIGINS` (comma-separated, set in `.env`, e.g. `http://localhost:5173`). Unset → no CORS layer. Hub Q17 |
| C2 | ES request timeout 10 s per call → 503 |
| C3 | No performance target for #4 |
| C4 | Crates already in use: `axum`, `serde`, `elasticsearch` 8.19, `tower-http`. Only adds the `cors` feature of `tower-http` (plus `timeout` if needed) |
| C5 | Read-only, through the alias `arxiv` only |
| C6 | One `info` log line per request: path, hit count, time taken. `q` only at `debug` |
| C7 | Logic split for unit tests: param parsing, query building, response mapping and error mapping are pure functions; only the handler does I/O (AGENTS.md rule 4) |
| C8 | Module layout `api/v1.rs` + `api/v1/…` (no `mod.rs`, hub Q8) |

## 6. Test plan

### Unit tests (no ES)

| # | Test | Covers |
|---|---|---|
| U1 | params: defaults, `size`/`page` bounds, 10k window, date format, `from` > `to`, unknown param, repeated `category`; A1: `operator` default `and`, `or`, invalid / repeated → 400 | AC1, AC4 (E2–E4, E6, E13), AC8 |
| U2 | query builder: `combined_fields` fields + boosts + `operator` (A1), no `multi_match`; each filter alone and all combined; `match_all` without `q`; `sort` both ways; `from`/`size`; aggs | AC1, AC2, AC4 (E1), AC8 |
| U3 | Lucene syntax in `q` ends up only in `combined_fields.query`, unchanged; no `query_string` anywhere in the built body | AC2, AC4 (E7) |
| U4 | response mapping: hit → summary; `abstract_snippet` cut at a character boundary (multi-byte input); buckets → facets; `total_relation`; `operator` echo `and` / `or` / `null` (A1) | AC1, AC4 (E12, E14), AC8 |
| U5 | error mapping: validation → 400, not found → 404, ES transport/timeout → 503; JSON shape | AC4 (E9–E11), AC5 |
| U6 | `CORS_ORIGINS` parsing: unset, one, several, whitespace, invalid origin | AC5 |

### Integration tests (real ES + HTTP)

- Follow AGENTS.md [Test data in real indices](../../../AGENTS.md#test-data-in-real-indices):
  - Fixture: about 6 docs written through the alias `arxiv`, with `_id = zz-test-<uuid>-N`, all with a run-unique category `zz-test-<uuid>`. Each query filters on that category, so the full 3.25M index doesn't affect the results. Refresh after writing.
  - Refuse to run if any fixture id already exists.
  - Teardown: delete by `_id` in a drop guard (also on failure), reusing `tests/common/mod.rs`.
- Run the server in-process (`axum` router on a random port, or `tower::ServiceExt::oneshot`).

| # | Test | Covers |
|---|---|---|
| I1 | a keyword in a title ranks above the same keyword in an abstract | AC1, AC2 |
| I2 | each filter on its own, then combined | AC1 |
| I3 | category and year facet counts match the fixture | AC1 |
| I4 | paging (`page`/`size`, `total`) and `sort=date` order | AC1 |
| I5 | `/papers/{id}` with an old-style slash id → 200; unknown id → 404 | AC3 |
| I6 | 400 cases over HTTP (E2, E3, E4, E6), JSON error shape | AC4 |
| I7 | `--es-url` set to a dead port → 503 on search and papers | AC4 (E10), AC5 |
| I8 | CORS preflight from `http://localhost:5173` → allow header present; other origin → absent | AC5 |
| I9 | `/api/health` still 200 with ES up | AC6 |
| I10 | A1: `q="xylophonic spectroscopy"` `and` → doc 0 only, `or` → docs 0 + 1; `q="xylophonic branes"` `and` → docs 0 + 1 (doc 0 cross-field: title + abstract); `operator` echoed | AC8 |

### Output capture

- After `cargo fmt` / `clippy` / `cargo test` pass, run `scripts/test-output.sh`.

## 7. Acceptance criteria

1. `GET /api/v1/search` supports `q`, `category` (several values), `from`/`to`, `author`, `license`, `sort`, `page` and `size`, and returns summary hits, `total`, `page`, `size` and facets (categories, years).
2. `q` is searched only through the typed Query DSL `bool` query with `combined_fields` (D1, A1); no `query_string` / `simple_query_string`.
3. `GET /api/v1/papers/{id}` returns the full document, works with old-style slash ids (E8) and returns 404 when the id isn't found (E9).
4. E1–E12 behave as in §4; every error uses the JSON error shape.
5. CORS allows the `CORS_ORIGINS` origins (C1); an ES call longer than 10 s returns 503 (C2).
6. `/api/health` keeps working as before.
7. Tests U1–U6 and I1–I10 are written and passing; `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and `scripts/test-output.sh` are clean.
8. A1: `q` defaults to `and` (every word, across fields); `operator=or` matches any word; every search response echoes the `operator` applied (`null` without `q`).
