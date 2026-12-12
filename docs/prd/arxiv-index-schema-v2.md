# PRD: Elasticsearch index schema `arxiv-v2` (typed fields)

| | |
|---|---|
| Branch | `feature/01-setup-elasticsearch-schema-for-arxiv` |
| Status | Approved 2026-12-08; 0002 applied (reindexed), 0003 applied (alias `arxiv` → `arxiv-v2`); 0004 applied (`arxiv-v1`, `arxiv-v1-pipeline` deleted) |
| Date | 2026-12-08 |
| Input | [docs/analysis-arxiv-v1.md](../analysis-arxiv-v1.md) |

## 1. Goal and users

- **Goal:** replace v1's "every field text + `.keyword`" with one type per field, chosen from the v1 analysis.
- **Users:**
  - the Rust backend: ingest and serve via the alias `arxiv`; no code change
  - developers: faceting, filtering and date ranges on the right fields

## 2. Scope and non-goals

**In scope:**
- Migration `resources/es-migrations/0002_create_arxiv-v2.json`:
  1. pipeline `arxiv-v2-pipeline`
  2. index `arxiv-v2`
  3. `_reindex` `arxiv-v1` → `arxiv-v2` with `version_type: external`
  4. restore `refresh_interval`
- After the checks pass and you approve: migration `0003` (atomic alias swap `arxiv` → `arxiv-v2`) and `0004` (delete `arxiv-v1` and `arxiv-v1-pipeline`; `tests/es/smoke-arxiv-v1.sh` removed).
- Tests:
  - `tests/es/test-arxiv-v2-pipeline.sh` (unit)
  - `tests/es/smoke-arxiv-v2.sh` (integration)
  - `tests/es/smoke-arxiv-v1.sh` writes to `arxiv-v1` directly, so it isn't affected by the swap
- Docs: `docs/analysis-arxiv-v1.md`, `docs/es-migrations.md`, `docs/ongoing.md`

**Non-goals:**
- Backend code changes.
- A new rogue index: v2 reuses `arxiv-rogue-v1`.
- Making `versions` `nested`; derived fields (`first_created`, `version_count`, "First Last" author keyword).
- Analyzer or relevance tuning.

## 3. Field types (v1 → v2)

| Field | v1 | v2 |
|---|---|---|
| `id`, `categories`, `license`, `authors_parsed`, `versions.version` | text + `.keyword` | `keyword` (`ignore_above` 256) |
| `submitter` | text + `.keyword` | text + `.keyword` (`ignore_above` 256) |
| `authors`, `report-no`, `title`, `comments`, `journal-ref`, `doi` | text + `.keyword` | `text` |
| `abstract` | text | `text` |
| `update_date` | text + `.keyword` | `date`, format `strict_date` |
| `versions.created` | text + `.keyword` (+ `created_dt` date, `created_parse_error` boolean) | `date`, format `EEE, d MMM yyyy HH:mm:ss z\|\|strict_date_optional_time`, locale `en` |
| `versions.created_dt`, `versions.created_parse_error` | present | removed |

## 4. Decisions

| # | Decision | Reason |
|---|---|---|
| D1 | Types as in § 3 | your choice, from the analysis |
| D2 | An unparsable `versions.created` is rejected by the mapping (400) | the ingest CLI already resends 400 rejects to `arxiv-rogue-v1` with a `rogue_reason`; v1 had 0 parse errors |
| D3 | `created` also accepts ISO-8601 (`strict_date_optional_time`) | range queries can use ISO dates without a `format` |
| D4 | The pipeline drops `created_dt` / `created_parse_error` and splits `categories` only `if` it's a string | one pipeline serves both raw dump lines and the reindex of v1 docs (whose `categories` is already an array) |
| D5 | `_reindex` with `version_type: external` | keeps the Q13 newest-copy-wins versions |
| D6 | `refresh_interval: -1` during the reindex, then `null` | faster reindex |
| D7 | Alias swap and v1 deletion only after the checks pass, each with your OK | rollback = keep the alias on v1 |
| D8 | `authors`, `report-no` text only; `doi` text only (exact lookup by `match_phrase`) | your choice |

## 5. Edge cases

- Raw dump line: `categories` string → split into an array.
- v1 doc being reindexed: `categories` array kept; `created_dt` / `created_parse_error` removed.
- Unknown top-level or `versions.*` field → `arxiv-rogue-v1` with `rogue_reason`.
- `created` = "not a date" → bulk item 400 → the CLI stores it in `arxiv-rogue-v1`.
- A `keyword` value > 256 chars is left out of the index, and the doc is listed in `_ignored`. Found after the reindex: 22 docs (`authors_parsed` name parts).
- 67 docs with `created` before 1991-08: real backdated papers, kept as they are.

## 6. Acceptance criteria

1. `0002` applied; `arxiv-v2` mapping is exactly the one in the migration (§ 3).
2. Count v2 = count v1 = 3,252,359; rogue count unchanged (0).
3. `_version` matches v1 for sampled ids (`math-ph/0002004`, `0704.0001`, `math-ph/0509047`).
4. Cardinality on v2: `categories` 176, `license` 9, `versions.version` 187; `versions.created` values 5,193,184.
5. No v2 doc has `versions.created_dt` or `versions.created_parse_error`.
6. `arxiv-v2` `refresh_interval` restored (`null`); alias `arxiv` still → `arxiv-v1` until 0003.
7. After 0003: alias `arxiv` → `arxiv-v2` (write index), and `cargo test` plus every smoke test passes.
8. Tests written and passing.

## 7. Test plan

### Unit tests (no index writes)
- `tests/es/test-arxiv-v2-pipeline.sh`: `_ingest/pipeline/_simulate` with the pipeline taken inline from 0002.
  - P1: raw line → `categories` split, stays in v2
  - P2: v1-shaped doc → array kept, `versions[]` keys = `created`, `version`
  - P3: unknown top-level field → rogue, reason names it
  - P4: unknown `versions.*` field → rogue, reason names it
  - P5: `created_dt` in raw input → removed, not rogue

### Integration tests (real ES; ids `zz-test-smoke2-<uuid>-…`, deleted by `_id` in a trap; refuses to run if ids exist)
- `tests/es/smoke-arxiv-v2.sh` (`INDEX=arxiv-v2` before the swap, alias `arxiv` after), on 1,000 dump lines + 3 test docs:
  - S1: mapping types
  - S2: `term` on `id`, `categories`, `versions.version`, `license`, `submitter.keyword`
  - S3: `match` on `title`, `match_phrase` on `doi`
  - S4: `range` on `update_date` and `versions.created`
  - S5: bad `created` → 400, not stored; ISO `created` stored
  - S6: unknown field → `arxiv-rogue-v1`
  - counts restored afterwards
- Reindex checks (§ 6, AC 2–6): read-only queries, listed in `docs/es-migrations.md`.
- After 0003: `cargo test` (ingest I-tests go through the alias), `smoke-arxiv-v1.sh`, `smoke-prune-by-id.sh`, `smoke-es-memory.sh`.

### Coverage

| AC | Covered by |
|---|---|
| 1 | S1, `es-migrate.sh --status` |
| 2–6 | reindex checks |
| 3 | `_version` comparison |
| 5 | P2, P5, reindex check |
| 7 | post-swap run |
| 8 | all of the above |
