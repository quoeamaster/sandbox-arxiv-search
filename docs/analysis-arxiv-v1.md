# Analysis of `arxiv-v1` for the v2 schema

Per-field distinct values (on `.keyword`) and `versions.created` parse quality of the full load in `arxiv-v1`, run on 2026-12-08. Input for [PRD arxiv-index-schema-v2](prd/arxiv-index-schema-v2.md).

Supporting files:

| File | Purpose |
|------|---------|
| `resources/es-migrations/0001_create_arxiv-v1.json` | v1 mapping: every field `text` + `.keyword` (`ignore_above: 256`) |
| `resources/es-migrations/0002_create_arxiv-v2.json` | v2 mapping built from these results |
| `docs/prd/arxiv-index-schema-v2.md` | v2 decisions, acceptance criteria and test plan |

---

## 1. Aim / Goal

- Find, for every field, the number of distinct values, missing values and values too long for `.keyword`.
- Find how many `versions.created` values fail to parse.
- Use both to choose each field's v2 type.

| Item | Value |
|---|---|
| Index | `arxiv-v1`, full dump load of 2026-12-08 |
| Docs | 3,252,359 (rogue: 0) |
| Version entries | 5,193,184 |

> Note: distinct counts come from the `cardinality` aggregation (HyperLogLog). They're exact up to 40,000 and estimates above that (about 0.1% error: `id` reports 3,254,976 for 3,252,359 unique ids).

---

## 2. Plan

### Step 0: Prerequisites

- ES up, `arxiv-v1` loaded, `ES_URL` set (inside `dev`)

### Step 1: Per-field distinct values

- Run [§ 4.1](#41-per-field-distinct-values) for each `.keyword` field.
- `abstract` has no `.keyword` and isn't analysed.
- "> 256 chars" = docs where the text field exists but `.keyword` doesn't (`ignore_above: 256`).

| Field | Distinct | Docs with value | Docs null/missing | Docs > 256 chars | Top values |
|---|---|---|---|---|---|
| `id` | ~3.25M (unique) | 3,252,359 | 0 | 0 | each id once |
| `submitter` | ~666,500 | 3,237,174 | 15,185 | 0 | EPTCS 4,467 · The CMS Collaboration 1,200 · The ATLAS Collaboration 655 |
| `authors` | ~2.51M | 3,252,359 | 0 | 73,411 | CMS Collaboration 1,527 · ATLAS Collaboration 1,413 |
| `authors_parsed` | ~978,000 name parts | 3,252,359 | 0 | 0 | `""` in 3,251,789 docs · Wang 197k · Li 178k |
| `title` | ~3.24M | 3,252,359 | 0 | 26 | "Beyond the Standard Model" 11 |
| `comments` | ~1.36M | 2,331,630 | 920,729 | 35,978 | "10 pages" 9,362 · "12 pages" 8,351 |
| `journal-ref` | ~962,000 | 975,643 | 2,276,716 | 109 | "Mon Not R Astron Soc (2026)" 491 |
| `doi` | ~1.345M | 1,346,133 | 1,906,226 | 0 | 10.1145/1122445.1122456 18 |
| `report-no` | ~187,600 | 194,230 | 3,058,129 | 17 | CPH-SYM-DNRF92 341 |
| `categories` | 176 (exact) | 3,252,359 | 0 | 0 | cs.LG 299k · cs.CV 213k · cs.AI 213k · hep-ph 201k |
| `license` | 9 (exact) | 2,799,669 | 452,690 | 0 | see Step 2 |
| `update_date` | 5,803 (exact) | 3,252,359 | 0 | 0 | 2007-05-23 129,159; range 2007-05-23 → 2026-11-13 |
| `versions.version` | 187 (exact) | 3,252,359 | 0 | 0 | v1 3.25M · v2 1.29M · v3 420k · … v187 |
| `versions.created` | ~5.12M | 3,252,359 | 0 | 0 | 5,193,184 entries |

### Step 2: Low-cardinality value lists

- `license` (all 9):

| Docs | License |
|---|---|
| 1,951,002 | `http://arxiv.org/licenses/nonexclusive-distrib/1.0/` |
| 615,880 | `http://creativecommons.org/licenses/by/4.0/` |
| 93,545 | `http://creativecommons.org/licenses/by-nc-nd/4.0/` |
| 68,443 | `http://creativecommons.org/licenses/by-nc-sa/4.0/` |
| 31,805 | `http://creativecommons.org/licenses/by-sa/4.0/` |
| 22,739 | `http://creativecommons.org/publicdomain/zero/1.0/` |
| 7,912 | `http://creativecommons.org/licenses/by/3.0/` |
| 5,870 | `http://creativecommons.org/licenses/by-nc-sa/3.0/` |
| 2,473 | `http://creativecommons.org/licenses/publicdomain/` |

- `categories`: 176 values; the rarest are bayes-an 16, ao-sci 17, plasm-ph 38, acc-phys 49, atom-ph 123. Full list: [§ 4.2](#42-full-value-lists).
- `versions.version`: v1 3,252,359 · v2 1,288,923 · v3 420,391 · v4 135,283 · v5 48,119 · v10 1,982 · v20 235 · v50 33 · … up to v187.

### Step 3: `versions.created` parse quality

| Check | Result |
|---|---|
| Entries with `created_parse_error = true` | 0 of 5,193,184 |
| Docs with any parse error | 0 |
| Entries with `created_dt` | 5,193,184 (all) |
| `created` not ending in `GMT` | 0 |
| `created_dt` range | 1986-04-25 → 2026-11-12 |
| `created_dt` before arXiv started (1991-08-01) | 67 docs: real backdated papers (e.g. `hep-th/9108028` 1988, `math/9201205` 1989), not parse errors |
| `update_date` values that are valid `yyyy-MM-dd` dates | 5,803 of 5,803 |
| ES parses `created` with `EEE, d MMM yyyy HH:mm:ss z` | yes (range query with that `format`: 1 and 109 hits on exact timestamps) |

### Step 4: Decisions for v2

| v2 type | Fields | Why |
|---|---|---|
| `keyword` only | `id`, `categories`, `license`, `authors_parsed`, `versions.version` | identifiers or small closed sets; nobody full-text searches them |
| `text` + `.keyword` | `submitter` | search by name plus exact facets (666k distinct, none > 256) |
| `text` only | `authors`, `report-no`, `title`, `comments`, `journal-ref`, `doi`, `abstract` | free text or near-unique; `authors.keyword` misses 73k long lists |
| `date` | `update_date` (`strict_date`), `versions.created` | every value parses; replaces `created_dt` / `created_parse_error` |

---

## 3. Resources

### 3.1 `resources/es-migrations/0001_create_arxiv-v1.json`

- Real file: [`0001_create_arxiv-v1.json`](../resources/es-migrations/0001_create_arxiv-v1.json)
- Key line (repeated for every analysed field):

```json
"submitter": { "type": "text", "fields": { "keyword": { "type": "keyword", "ignore_above": 256 } } }
```

---

## 4. Scripts / Commands

All commands are run **inside the `dev` container**, from the repo root, with `ES_URL` set (`set -a; source .env; set +a`). All are read-only.

### 4.1 Per-field distinct values

```bash
for f in id submitter authors authors_parsed title comments journal-ref doi report-no categories license update_date versions.created versions.version; do
  curl -s -H 'Content-Type: application/json' "$ES_URL/arxiv-v1/_search" --data-binary "{\"size\":0,\"track_total_hits\":true,
    \"aggs\":{\"distinct\":{\"cardinality\":{\"field\":\"$f.keyword\",\"precision_threshold\":40000}},
      \"has_text\":{\"filter\":{\"exists\":{\"field\":\"$f\"}}},
      \"long\":{\"filter\":{\"bool\":{\"filter\":{\"exists\":{\"field\":\"$f\"}},\"must_not\":{\"exists\":{\"field\":\"$f.keyword\"}}}}},
      \"top\":{\"terms\":{\"field\":\"$f.keyword\",\"size\":5}}}}" \
  | jq -c --arg f "$f" '{field:$f, distinct:.aggregations.distinct.value, with_value:.aggregations.has_text.doc_count,
      missing:(.hits.total.value-.aggregations.has_text.doc_count), over_256:.aggregations.long.doc_count,
      top:[.aggregations.top.buckets[]|"\(.key)=\(.doc_count)"]}'
done
```

### 4.2 Full value lists

```bash
curl -s -H 'Content-Type: application/json' "$ES_URL/arxiv-v1/_search" \
  --data-binary '{"size":0,"aggs":{"t":{"terms":{"field":"categories.keyword","size":500}}}}' \
  | jq -r '.aggregations.t.buckets[] | "\(.doc_count)\t\(.key)"'      # same for license.keyword, versions.version.keyword
```

### 4.3 `created` parse checks

```bash
curl -s -H 'Content-Type: application/json' "$ES_URL/arxiv-v1/_search" --data-binary '{"size":0,"aggs":{
  "err_docs":{"filter":{"term":{"versions.created_parse_error":true}}},
  "err_sum":{"sum":{"field":"versions.created_parse_error"}},
  "dt_values":{"value_count":{"field":"versions.created_dt"}},
  "dt_min":{"min":{"field":"versions.created_dt"}},"dt_max":{"max":{"field":"versions.created_dt"}}}}' | jq .aggregations
curl -s -H 'Content-Type: application/json' "$ES_URL/arxiv-v1/_search" \
  --data-binary '{"size":0,"track_total_hits":true,"query":{"range":{"versions.created_dt":{"lt":"1991-08-01"}}}}' | jq .hits.total.value   # → 67
```
