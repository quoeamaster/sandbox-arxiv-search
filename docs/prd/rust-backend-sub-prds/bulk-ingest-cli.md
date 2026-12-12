# Sub-PRD #2: Bulk ingest CLI

> This is a sub-PRD and MUST be paired with the parent PRD: [rust-backend-overview.md](../rust-backend-overview.md)

| | |
|---|---|
| Hub row | §7 #2 |
| Status | Done 2026-12-08. Full load: indexed 3,252,359, overwrite 93, rogue 0, failed 0, 144 s. |
| Date | 2026-12-08 |

## 1. Goal and users
- Bulk-load NDJSON arXiv records into Elasticsearch through a reusable library core.
- `arxiv-search ingest <FILE>` is a thin CLI wrapper around that core.
- Users:
  - developer / admin: full load, sample loads, reloads
  - later: the upload API (#6), which calls the same core

## 2. Scope and non-goals
**In scope:**
- Ingest core: `src/ingest.rs` + `src/ingest/*`, reading any line source (`AsyncBufRead`)
- CLI flags (§3)
- Heavy / Light load mode
- Rogue routing, retry with backoff, graceful stop
- Run report, as text or JSON
- One full load of `/data/arxiv-metadata-oai-snapshot.json` (3,252,452 lines, 5.7 GB)

**Non-goals:**
- Upload API (#6)
- gzip input
- Configurable id field (`--id-field`): later item in the hub
- Writing to any index other than alias `arxiv` and `arxiv-rogue-v1`
- v1 analysis and the v2 schema

## 3. Inputs and outputs

### CLI
```
arxiv-search ingest <FILE> [--limit N] [--skip N] [--light]
                           [--batch-size 1000] [--concurrency 4] [--json]
```
- Plus the global options `--es-url`, `--log-level`, `--env-file` (sub-PRD #1).

| Flag | Default | Meaning |
|---|---|---|
| `--limit N` | none | Read at most N lines (after `--skip`). Implies Light mode. |
| `--skip N` | 0 | Skip the first N lines (resume after a crash). |
| `--light` | off | Light mode: index settings are left alone. |
| `--batch-size` | 1000 | Docs per `_bulk` request; each request is also capped at ~10 MB. |
| `--concurrency` | 4 | `_bulk` requests in flight. |
| `--json` | off | Print the run report as JSON instead of text. |

### Input
- Plain NDJSON, one record per line. The core takes a line source plus a `source` name (the file name).

### Routing per line
| Line | Target | `_id` | Counted as |
|---|---|---|---|
| JSON object with string `id` | alias `arxiv` | `id` | per bulk result below |
| Invalid JSON, missing `id`, or non-string `id` | `arxiv-rogue-v1` | `<source>#L<N>` | rogue |
| Empty / whitespace only | not sent | – | skipped |

- Rogue docs for bad lines carry `rogue_reason` (with the line number) and the original line in `raw`.

### Duplicate ids: newest copy wins (Q13, added 2026-12-08)
- Every doc sent to alias `arxiv` carries `version` and `version_type: external_gte`. Rogue docs carry no version.

| Part | Value |
|---|---|
| version | `yyyymmdd(update_date) × 1,000,000,000 + line number` |
| `update_date` missing or not `yyyy-MM-dd` | date part = 0 (oldest) |
| Newer `update_date` | wins |
| Same `update_date` | later line wins |

- The result does not depend on the order in which batches finish.

### Bulk item results
| Item result | Action | Counted as |
|---|---|---|
| 2xx, `_index` = `arxiv-v1`, `result: created` | – | indexed |
| 2xx, `_index` = `arxiv-v1`, `result: updated` (the id existed; this copy replaced it) | – | overwrite |
| 409 `version_conflict_engine_exception` (a newer copy is already stored; this one is dropped) | – | overwrite |
| 2xx, `_index` = `arxiv-rogue-v1` (pipeline reroute, e.g. unknown field) | – | rogue |
| 429 or 5xx | retried with the batch backoff | – |
| Any other error (mapping error or other 4xx) | resent to `arxiv-rogue-v1`, `rogue_reason` = ES error | rogue |
| Resend to rogue also fails | – | failed |

### Load mode
| Mode | When | Behaviour |
|---|---|---|
| Heavy | CLI default | Set the alias write index's `refresh_interval` to `-1`; restore the previous value at the end, on abort and on interrupt. |
| Light | `--light`, or `--limit` given; API callers pass the mode explicitly | Index settings untouched. |

- **Every run, both modes:** if the write index's `refresh_interval` is `-1` at start (left over from a killed run):
  - reset it to the default (`1s`)
  - log a WARN
  - add it to the report's `warnings`

### Run report
- Text by default; `--json` prints it as JSON. Future API wrappers return the same JSON.
```json
{
  "source": "arxiv-metadata-oai-snapshot.json",
  "read": 0, "indexed": 0, "overwrite": 0, "rogue": 0, "failed": 0, "skipped": 0,
  "elapsed_ms": 0, "last_acked_line": 0,
  "mode": "heavy", "outcome": "completed", "error": null,
  "warnings": { "count": 1, "context": ["refresh_interval = -1, reset to default (1s)"] }
}
```
- `indexed`: new docs. `overwrite`: a doc with that id already existed (replaced, or kept because it is newer).
- `indexed + overwrite + rogue + failed = read − skipped` for a completed run.
- Re-ingesting a file into an index that already holds its docs reports those docs as `overwrite`.
- `outcome`: `completed`, `aborted` or `interrupted`.
- `error`: why the run aborted, else `null`.
- `last_acked_line`: highest line N such that every line ≤ N is acknowledged by ES. Batches finish out of order, so this is a contiguous watermark. Resume with `--skip <last_acked_line>`.

### Progress
- stderr is a TTY: indicatif bar with lines, docs/s and ETA (by bytes read).
- Otherwise: an INFO log line every 100,000 lines.

### Exit codes
| Code | When |
|---|---|
| 0 | Completed; rogue docs allowed |
| 1 | Any failed doc, ES abort, unreadable file, config error |
| 2 | CLI usage error (clap) |
| 130 | Interrupted (SIGINT / SIGTERM) |

## 4. Edge cases
| Case | Behaviour |
|---|---|
| Invalid JSON / missing or non-string `id` | Rogue, `_id = <source>#L<N>`, counted rogue |
| Empty or whitespace-only line | Not sent, counted skipped |
| Mapping error or other non-retryable item error | Resent to rogue with the ES error as `rogue_reason` |
| Unknown field | Rerouted by `arxiv-v1-pipeline`; counted rogue via the item's `_index` |
| 429 / 5xx / transport error | 1 try + 5 retries after 1, 2, 4, 8, 16 s (~31 s of backoff, ~1 min with request time), then abort |
| Whole `_bulk` request rejected with another 4xx (e.g. 413) | Abort at once (not retryable) |
| Abort | Stop reading, drain in-flight batches, restore refresh, print report, exit 1 |
| SIGINT / SIGTERM | Stop reading, drain in-flight batches (≤ 30 s), restore refresh, print report, exit 130 |
| Second SIGINT / SIGTERM | Exit at once; the next run's stale-refresh reset fixes the setting |
| Stale `refresh_interval: -1` at start | Reset to `1s`, WARN log, report warning |
| Same file ingested again | `_id = id` and `<source>#L<N>` overwrite; no duplicates; counted overwrite |
| Duplicate `id` in the input | Newest copy stored (§3 Q13); every other copy counted overwrite |
| Older copy arrives after a newer one | 409 version conflict; dropped; counted overwrite (not rogue) |
| Missing / invalid `update_date` | Version date part 0; any dated copy wins |
| Re-ingest within 60 s of deleting the same ids | May get version conflicts (ES keeps delete versions for `index.gc_deletes`, 60 s); wait 60 s after a prune |
| `--skip` beyond end of file | Report with 0 sent, exit 0 |
| File missing, unreadable or a directory | Exit 1 with `cannot read <path>: <reason>` (existing check) |

## 5. Constraints
- Writes only to alias `arxiv` and `arxiv-rogue-v1`. Heavy mode resolves the alias's write index only to read, change and restore `refresh_interval`.
- `/data` is read-only. Samples go to a temp dir.
- Crates (confirms hub §4):
  - `futures` (`buffer_unordered`), `indicatif`, `tokio` feature `io-util`
  - `tokio-util` (`CancellationToken` for Ctrl-C / SIGTERM)
  - retry is hand-written, with injectable delays so tests run fast
  - dev: `uuid` (v4) for test ids
- Module files: `foo.rs` + `foo/` (hub Q8).

## 6. Test plan

### Unit tests (no real ES)
- wiremock = an in-process fake ES HTTP server; the real index is never touched.

| # | Test | AC |
|---|---|---|
| U1 | Line parse: valid → doc; bad JSON, no `id`, non-string `id` → rogue with reason and `<source>#L<N>`; blank → skipped; `doc_version`: date × factor + line, same date → later line higher, missing / invalid date → 0 + line | 2, 13 |
| U2 | Batcher splits by count and by byte cap; `_bulk` NDJSON body format (main action has `version` + `version_type`, rogue action has neither) | 2, 13 |
| U3 | Bulk response classification: indexed / rogue by `_index` / overwrite on `result: updated` and 409 version conflict / retry on 429 and 5xx / resend non-retryable | 2, 3, 13 |
| U4 | Backoff: 5 attempts, delay sequence, then abort | 4 |
| U5 | `last_acked_line` watermark with out-of-order completion; `--skip` / `--limit` accounting | 5 |
| U6 | Report: counts, outcome → exit code (0 / 1 / 130), JSON shape incl. `overwrite` and `warnings` | 6 |
| U7 | wiremock: Heavy sets `-1`, sends bulks, restores; restores after a bulk error | 7 |
| U8 | wiremock: stale `-1` → reset to `1s` + warning in the report | 7 |
| U9 | wiremock: Light sends no `_settings` request | 7 |
| U10 | wiremock: every bulk returns 503 → `aborted`, exit 1, refresh restored | 4, 7 |
| U11 | CLI parsing of `--limit`, `--skip`, `--light`, `--batch-size`, `--concurrency`, `--json` | 1 |

### Integration tests (real ES, Light mode)
- Follow the AGENTS.md test-data rule:
  - Fixture written per run to a temp file whose name contains a run UUID.
  - Ids: `zz-test-ingest-<run-uuid>-<row>`, where `<row>` is the fixture row number.
  - Fixture rows: 5 good, 1 bad JSON, 1 without `id`, 1 mapping error (`title` as an object), 1 unknown field.
  - Before: `mget` every planned id (incl. the `<source>#L<N>` rogue ids) in `arxiv-v1` and `arxiv-rogue-v1`; refuse to run if any exists.
  - After: a drop guard deletes exactly those ids in both indices, also when the test fails.

| # | Test | AC |
|---|---|---|
| I1 | Ingest the fixture → indexed 5, rogue 4, failed 0; each doc in the right index, rogue docs have `rogue_reason` | 2, 3 |
| I2 | Ingest the fixture twice → doc counts unchanged | 8 |
| I3 | CLI end to end: `ingest <fixture> --light --json` → exit 0, the JSON report parses | 1, 6 |
| I4 | Doc counts of both indices are the same before and after the tests | 9 |
| I5 | Duplicate fixture (id D: 2020 / 2024 / 2022 copies; id E: two copies with the same date), `batch_size 1`, `concurrency 4` → indexed 2, overwrite 3; D holds the 2024 copy, E the later line | 13 |

### Output capture
- After the code and tests are done, run every test on its own with `--nocapture`, and save stdout + stderr to `backend/tests/output/<test-file.rs>-<test-fn-name>.out`.
  - Integration tests: the test file name, e.g. `ingest_es.rs-<fn>.out`.
  - Unit tests: the source path with `/` → `-`, e.g. `src-ingest-line.rs-<fn>.out`.
- CLI runs: `tests/output/cli-ingest-sample.out`, `tests/output/cli-ingest-full.out`.
- `backend/tests/output/` is git-ignored.

## 7. Acceptance criteria
1. `ingest --help` lists the §3 flags (U11, I3).
2. Lines are routed as in §3 (U1–U3, I1).
3. Non-retryable item errors land in `arxiv-rogue-v1` with `rogue_reason` (U3, I1).
4. Retry and abort behave as in §4 (U4, U10).
5. `last_acked_line` and `--skip` resume work (U5).
6. Report text / JSON and exit codes match §3 (U6, I3).
7. Heavy / Light and the stale-refresh reset with its warning match §3 (U7–U9).
8. Re-ingesting creates no duplicates (I2).
9. Integration tests leave both indices unchanged (I4).
10. Full load: `cargo run --release -- ingest /data/arxiv-metadata-oai-snapshot.json` completes.
    - Summary (counts, elapsed, docs/s) is recorded in `docs/ongoing.md`.
    - Run into an empty index: `arxiv-v1` count = `indexed`; `indexed + overwrite + rogue + failed = read − skipped`; `overwrite` = 93 (81 duplicated ids in today's dump).
    - Duplicated ids hold their newest copy (spot checks).
    - `refresh_interval` is restored afterwards.
11. `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and `cargo test` pass; tests written and passing; per-test `.out` files produced.
12. Docs updated: hub (§3 M6, §4, §6, §7), `AGENTS.md` (ingest no longer a stub, new flags), `docs/ongoing.md`.
13. Duplicate ids resolve to the newest copy whatever the batch order (U1–U3, I5).
