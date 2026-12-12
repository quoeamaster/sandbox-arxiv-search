# PRD: Elasticsearch index schema `arxiv-v1` (sqlite-style migrations)

| | |
|---|---|
| Issue | #1, branch `feature/01-setup-elasticsearch-schema-for-arxiv` |
| Status | Approved 2026-12-06 |
| Date | 2026-12-06 |

## 1. Goal and users

**Goal:** define the first Elasticsearch schema for the arXiv metadata dump. It must ingest every record losslessly, and every field must support full-text search, filtering and distinct-value analysis. That analysis then decides the v2 schema.

**Users:**
- The Rust backend: the future `ingest` CLI writes to the index, and `serve` queries it.
- Developers: they run the analysis on v1 and later write the v2 migration.

**Approach:** the schema evolves through numbered migration files, like sqlite3 migrations. The backend only ever talks to the alias `arxiv`. Moving to v2 means a new migration, a reindex and an alias swap, with no backend code change.

## 2. Scope and non-goals

**In scope:**
- Migration `resources/es-migrations/0001_create_arxiv-v1.json`, which creates:
  - the ingest pipeline `arxiv-v1-pipeline`
  - the index `arxiv-v1`
  - the rogue index `arxiv-rogue-v1`
  - the alias `arxiv` → `arxiv-v1`
- `scripts/es-migrate.sh`: a bash, curl and jq migration runner that records applied migrations in the ES index `arxiv-migrations`.
- `tests/es/smoke-arxiv-v1.sh`: a smoke test on a 1,000-line sample that deletes its own test data.
- Docs:
  - new `docs/es-migrations.md`
  - updates to `docs/ongoing.md`, `README.md` and `AGENTS.md`
  - removal of the empty `resources/es-mappings.json`

**Non-goals:**
- The Rust migration runner and the Rust bulk-ingest CLI. These come with the backend scaffold.
- Ingesting the full dump.
- Analysing the data, and writing the v2 schema.
- Tuning analyzers, synonyms or relevance.

## 3. Inputs and outputs

**Input:** `/data/arxiv-metadata-oai-snapshot.json`, NDJSON of about 5.7 GB, mounted read-only. Each record has 14 keys:

| Field | Shape | Sample observations (first 20k lines) |
|---|---|---|
| `id` | string | always present, e.g. `0704.0009` |
| `submitter` | string | |
| `authors` | string | free text; can contain LaTeX escapes and `\n` |
| `title` | string | contains `\n` plus indentation |
| `comments` | string or null | null in 12% |
| `journal-ref` | string or null | null in 47% |
| `doi` | string or null | null in 37% |
| `report-no` | string or null | null in 91% |
| `categories` | string separated by spaces | 1 to 10 categories, e.g. `math.CO cs.CG` |
| `license` | URL string or null | null in 93%; about 8 distinct URLs |
| `abstract` | string | long; leading spaces and `\n` |
| `versions` | `[{version, created}]` | `created` uses RFC-1123, e.g. `Mon, 2 Apr 2007 19:41:34 GMT` |
| `update_date` | string `yyyy-MM-dd` | |
| `authors_parsed` | `[[last, first, suffix], ...]` | |

**Output, created by migration 0001:**

`arxiv-v1-pipeline` is the default pipeline of `arxiv-v1`. Its processors run in this order:
1. **`categories`:** `trim`, then `split` on `\s+`, so the value becomes an array: `"math.CO cs.CG"` → `["math.CO","cs.CG"]`.
2. **`versions[]`:** for each entry, set `created_parse_error = false`, then parse `created` into `created_dt` (a date) with the format `EEE, d MMM yyyy HH:mm:ss z`, locale `en`, UTC. If parsing fails, set `created_parse_error = true` and leave `created_dt` out.
3. **Unknown keys:** any key at the root, or inside a `versions[]` entry, that isn't on the allowlist reroutes the doc to `arxiv-rogue-v1`, with `rogue_reason = "unknown fields: [...]"`.
4. **Pipeline `on_failure`:** any other processor error reroutes the doc to `arxiv-rogue-v1`, with `rogue_reason` set to the failure message.

The `arxiv-v1` index:
- Settings: 1 shard, 0 replicas (single-node cluster), `default_pipeline: arxiv-v1-pipeline`.
- `_meta: {schema_version: 1, migration: "0001"}`.
- `dynamic: strict`.
- Field mappings:
  - `text` with `.keyword` (`ignore_above: 256`): `id`, `submitter`, `authors`, `title`, `comments`, `journal-ref`, `doi`, `report-no`, `categories` (an array, so `.keyword` is an array of exact categories), `license`, `update_date`, `authors_parsed`
  - `text` only: `abstract`
  - `versions` (object): `version` and `created` are text with keyword, `created_dt` is `date`, `created_parse_error` is `boolean`

The `arxiv-rogue-v1` index:
- 1 shard, 0 replicas, no pipeline.
- `dynamic: false`, so any shape is kept in `_source`.
- Mapped fields: `rogue_reason` (text), `id` (text with keyword).

The alias `arxiv` points to `arxiv-v1`, with `is_write_index: true`.

The `arxiv-migrations` index is created by the runner, not by a migration. It holds one doc per applied migration: `id`, `file`, `checksum` (sha256), `description`, `applied_at`.

## 4. Edge cases

| Case | Behaviour |
|---|---|
| `versions[].created` can't be parsed or is missing | The doc is still indexed. `created_parse_error: true`, no `created_dt`, and the original `created` string is kept. |
| `versions` null or missing | The foreach is skipped (`ignore_missing`). |
| `categories` with extra or leading spaces | `trim`, then split on `\s+`, so there are no empty tokens. |
| `categories` null or missing | The split is skipped (`ignore_missing`). |
| Unknown field in the doc | The doc goes to `arxiv-rogue-v1` with `rogue_reason`. |
| Mapping error at index time (e.g. `title` is an object) | **The pipeline can't catch this**, because it happens after the pipeline has run. The future ingest CLI must resend failed bulk items to `arxiv-rogue-v1`, with the bulk error as `rogue_reason`. |
| Keyword value longer than 256 chars (e.g. huge author lists) | The text is still indexed, but `.keyword` skips that value. Acceptable for v1, and the analysis will show it. |
| Re-ingest of the same record | Recommendation for the ingest CLI: `_id = id`, so a re-ingest overwrites the doc instead of duplicating it. |
| Migration run twice | Applied ids are skipped. If an applied file's checksum has changed, the runner prints a warning. |
| Migration step fails | The runner stops at once and prints the ES response. The migration isn't recorded, so the user fixes the problem and reruns it. |

## 5. Constraints

- Elasticsearch 9.1, single node, security off. The URL comes only from `ES_URL`.
- `/data` is read-only. Samples go to a temp dir.
- Tools: bash, curl, jq and sha256sum, all present in the sandbox image.
- Never edit an applied migration file. Add a new numbered one instead.
- Test data rule: any test that writes to a real ES index deletes exactly the docs it inserted, by `_id`, never with match_all. The cleanup runs in a trap or teardown, so it also runs when the test fails.
- `_source.categories` is an array in v1, so the backend models it as `Vec<String>`.

## 6. Acceptance criteria

1. On a clean cluster, `scripts/es-migrate.sh` applies 0001. The pipeline, both indices and the alias then exist, and `arxiv-migrations` has the record.
2. A second run of `scripts/es-migrate.sh` applies nothing. `--status` lists 0001 as applied.
3. `tests/es/smoke-arxiv-v1.sh` passes. It bulk-loads 1,000 dump lines plus three test docs: two with bad dates and one with an unknown field. It then checks:
   - (Updated 2026-12-08) All ids are run-unique: `zz-test-smoke-<uuid>-<original id>`. Every check is scoped to the test's own docs, so it passes on an empty or a fully loaded index.
   - The bulk response has 0 errors, and `arxiv` resolves to `arxiv-v1`.
   - A `match` on `abstract` returns hits.
   - `term categories.keyword: "cs.CG"` matches `<run>-0704.0002`.
   - `_source.categories` is an array.
   - A `terms` aggregation on `categories.keyword` returns no values containing spaces.
   - Sample docs have `versions.created_dt`.
   - The bad-date docs have `created_parse_error: true` and no `created_dt`.
   - The unknown-field doc is in `arxiv-rogue-v1` with a `rogue_reason`.
4. After the smoke test, the doc counts of `arxiv-v1` and `arxiv-rogue-v1` equal their values from before the test, whether the test passed or failed.
5. The docs are updated:
   - `docs/es-migrations.md` follows the four-section template.
   - `docs/ongoing.md`, `README.md` (alias `arxiv`) and `AGENTS.md` (migration rule and test-data rule) are updated.
   - `resources/es-mappings.json` is removed.
