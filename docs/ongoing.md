# Ongoing work

Progress tracker for arxiv-search. Last updated: 2026-12-12.

## Done

### Sandbox dev environment
- [x] Sandbox image for vibe coding: [`docker/sandbox.Dockerfile`](../docker/sandbox.Dockerfile), with Rust, Node.js 24, tmux, Claude Code and a non-root `dev` user
- [x] [`compose.yml`](../compose.yml): `dev` sandbox and Elasticsearch 9; only the repo (read-write) and the arXiv dump (read-only) are mounted from the host
- [x] Fixed `cargo` / `rustc` / `clippy` / `rustfmt` "not found" in tmux: login shells reset `PATH`, so `/etc/profile.d/cargo.sh` adds Cargo back (image rebuilt and verified)
- [x] `.env` ignored by git; [`.env.example`](../.env.example) added as a template
- [x] `node_modules/` ignored by git

### Agent setup
- [x] [`CLAUDE.md`](../CLAUDE.md) imports [`AGENTS.md`](../AGENTS.md) (`@AGENTS.md`), which holds all the rules
- [x] AGENTS.md workflow rules: plan mode first, PRD before code (asked interactively), no changes before the user approves
- [x] AGENTS.md git rule: agents don't run `git add` / `commit` / `push` / PRs; they suggest the commands for the user
- [x] [`.claude/settings.json`](../.claude/settings.json): every session starts in plan mode (`defaultMode: plan`)
- [x] Documentation skill: [`.claude/skills/documentation-template/`](../.claude/skills/documentation-template/SKILL.md), with a four-section template (Aim / Goal, Plan, Resources, Scripts / Commands), linked from AGENTS.md
- [x] AGENTS.md "Build, test and run": separate Backend (Rust, `backend/`) and Frontend (Vue + Vite + Tailwind, `frontend/`) sections, plus checks to run before finishing a task (provisional until the projects are scaffolded)

### Documentation
- [x] [`docs/sandbox-setup.md`](sandbox-setup.md): how to build, run and use the sandbox
- [x] [`README.md`](../README.md): project overview, planned features, architecture, quick start

### Repo layout
- [x] `.gitkeep` placeholders in `scripts/`, `tests/` and `frontend/`
- [x] Removed `ui/` (the Vue app lives in `frontend/`)

### Elasticsearch schema v1 (issue #1)
- [x] First PRD: [`docs/prd/arxiv-index-schema-v1.md`](prd/arxiv-index-schema-v1.md)
- [x] The schema is a series of migrations in [`resources/es-migrations/`](../resources/es-migrations/), replacing the empty static `resources/es-mappings.json`. Migration `0001` creates `arxiv-v1`, `arxiv-v1-pipeline`, `arxiv-rogue-v1` and the alias `arxiv`.
- [x] Migration runner [`scripts/es-migrate.sh`](../scripts/es-migrate.sh) (tracking index `arxiv-migrations`) and smoke test [`tests/es/smoke-arxiv-v1.sh`](../tests/es/smoke-arxiv-v1.sh)
- [x] How-to: [`docs/es-migrations.md`](es-migrations.md)

### Rust backend planning
- [x] Hub PRD [`docs/prd/rust-backend-overview.md`](prd/rust-backend-overview.md): modules, crates, decisions log, sub-PRD roadmap. Sub-PRDs go in `docs/prd/rust-backend-sub-prds/`.
- [x] AGENTS.md rule 4: every code change adds unit tests. Every PRD has a Test plan section. Frontend `npm run test` (Vitest) is now required.

### Rust backend sub-PRD #1: scaffold and config
- [x] Sub-PRD [`backend-scaffold-and-config.md`](prd/rust-backend-sub-prds/backend-scaffold-and-config.md)
- [x] Crate `backend/` (`arxiv-search`):
  - global `--es-url` / `--log-level` / `--env-file`
  - `serve` with `GET /api/health`
  - `ingest` stub
  - official `elasticsearch` 8.19 client
- [x] `ES_URL` moved from `compose.yml` to `.env` (hint in `.env.example`); `compose.yml` uses `env_file: .env`
- [x] Recreated the containers after dropping the root-owned cache volumes. The Dockerfile now creates `/usr/local/cargo/registry` owned by `dev`. Verified: `ES_URL` comes from `.env`, and `scripts/es-migrate.sh --status` works.
- [x] Checks: `cargo fmt`, `clippy -D warnings` and `cargo test` all pass (31 tests, including the 8.x client against ES 9.1). `/api/health` returns 200 when ES is up and 503 when it's unreachable.

### Backend module layout
- [x] `foo.rs` + `foo/` instead of `foo/mod.rs` (`api.rs`, `commands.rs`, `es.rs` split into `es/client.rs` + `es/health.rs`); enforced by `clippy::mod_module_files`; hub decision Q8

### Rust backend sub-PRD #2: bulk ingest
- [x] Sub-PRD [`bulk-ingest-cli.md`](prd/rust-backend-sub-prds/bulk-ingest-cli.md); hub decisions Q9–Q12
- [x] Ingest core `backend/src/ingest.rs` + `ingest/` (line, batch, response, retry, progress, refresh, report); CLI `ingest` with `--limit`, `--skip`, `--light`, `--batch-size`, `--concurrency`, `--json`
- [x] Checks: `cargo fmt`, `clippy -D warnings`, `cargo test` pass (77 tests: 59 unit, 18 in `tests/`, incl. real-ES I1–I4); per-test output in `backend/tests/output/` (git-ignored)
- [x] Sample load (10,000 lines, heavy): 10,000 indexed, 1.2 s; pruned by `_id` afterwards (both indices back to 0)
- [x] First full load 2026-12-08: 3,252,452 indexed in 138 s; found 81 duplicated ids (93 extra copies) → Q13
- [x] Q13 newest copy wins: external version `yyyymmdd(update_date) × 10^9 + line` (`external_gte`); report field `overwrite`
- [x] Fixed two test bugs found on the way: `i2` asserted the pre-Q13 counts; the fixture drop guard reused a client tied to a dead runtime and hung (now a fresh client + 30 s timeout)
- [x] Checks: `cargo fmt`, `clippy -D warnings`, 82 tests pass (63 unit, 19 in `tests/`, incl. real-ES I1–I5), no warnings; per-test output in `backend/tests/output/`
- [x] Previous load pruned by `_id` (3,252,359 deleted), waited 65 s, full load re-run 2026-12-08 (heavy, `--release`): read 3,252,452, indexed 3,252,359, overwrite 93, rogue 0, failed 0, warnings 0, 144 s (~22,500 docs/s); `refresh_interval` restored; spot checks keep the newest copy (e.g. `math-ph/0002004` → 2026-06-03, `math-ph/0509047` → latest of 3 same-date lines)
- [x] Helper scripts moved to `scripts/`: `test-output.sh` (per-test output capture; keeps `cli-*.out`) and `prune-by-id.py` (prune a load by `_id`, asks before deleting); smoke test `tests/es/smoke-prune-by-id.sh` passes
- [x] `tests/es/smoke-arxiv-v1.sh` uses run-unique ids (`zz-test-smoke-<uuid>-…`) and scoped checks: passes on the loaded index (2 runs, counts restored)
- [x] ES container went down once after the first full load, with no log message. Found: Docker VM 7.7 GiB at 96% used, no container memory limit, ES using 6.7 GB with its heap only 32% used ⇒ most likely the VM's OOM-killer (SIGKILL)

### ES memory limit and crash logs
- [x] PRD [`es-memory-and-logging.md`](prd/es-memory-and-logging.md)
- [x] `compose.yml`: `mem_limit: 6g`, heap 3g, heap dumps to `esdata`, `ES_LOG_STYLE=file`, logs bind-mounted at `./logs/es` (git-ignored), no restart policy
- [x] [`scripts/es-diagnose.sh`](../scripts/es-diagnose.sh) (host): state, verdict, events, memory, log tail; unit test `tests/es/test-es-diagnose.sh` passes (U1–U6)
- [x] How-to: [`sandbox-setup.md` §4.8](sandbox-setup.md)
- [x] Host run of `scripts/es-diagnose.sh` after the full load: `running`, `OOMKilled=false`
- [x] ES recreated 2026-12-08. Passing: `tests/es/smoke-es-memory.sh` (I1–I4), `es-migrate.sh --status`, `smoke-arxiv-v1.sh` (counts restored: `arxiv-v1`=3,252,359) and `cargo test` (82 tests). Index kept
- [x] Full heavy load under the 6g limit, 2026-12-08: pruned the previous load by `_id` (3,252,359 deleted), waited 65 s, then `--release` heavy: read 3,252,452, indexed 3,252,359, overwrite 93, rogue 0, failed 0, 139 s (~23,400 docs/s). Exit 0, cluster green
  - ES memory (28 samples, 5 s apart): cgroup use 4.2–6.44 GB, so it reached the 6 GiB limit, but no OOM kill (that figure includes page cache, which the kernel can reclaim). Heap peak 83%, average 57%, 0 old-gen GCs. No `hs_err` or heap dump; no WARN/ERROR in the server log from the load

### Elasticsearch schema v2
- [x] Analysis of v1: [`docs/analysis-arxiv-v1.md`](analysis-arxiv-v1.md): distinct values per field, 0 `created` parse errors, 0 rogue docs, 67 real pre-1991 dates
- [x] PRD [`arxiv-index-schema-v2.md`](prd/arxiv-index-schema-v2.md); migration `0002`: `arxiv-v2` typed fields, `update_date` / `versions.created` as `date`
- [x] 0002 applied 2026-12-08: reindex v1 → v2 in 373 s; counts equal (3,252,359), `_version` kept, cardinalities equal (176 / 9 / 187), no leftover `created_dt`; v2 4.7 GB vs v1 5.9 GB; 22 docs list `authors_parsed` in `_ignored` (a name part > 256 chars)
- [x] Tests: `test-arxiv-v2-pipeline.sh` (P1–P5) and `INDEX=arxiv-v2 smoke-arxiv-v2.sh` (S1–S6) pass; `smoke-arxiv-v1.sh` now writes to `arxiv-v1` directly and passes
- [x] Migration `0003` applied 2026-12-08: alias `arxiv` → `arxiv-v2` (write index)
- [x] Fixed after the swap: `scripts/prune-by-id.py`, `tests/es/smoke-prune-by-id.sh` and the backend test fixture (`tests/common/mod.rs` `MAIN_INDEX`) hard-coded `arxiv-v1`, so test docs written through the alias stayed in v2. They now use the alias / its write index. The 2 + 39 leftover test docs were deleted by `_id`
- [x] Checks after the swap: `cargo fmt`, `clippy -D warnings`, `cargo test` 82/82, `scripts/test-output.sh` 82/82; `smoke-arxiv-v2.sh`, `smoke-arxiv-v1.sh`, `smoke-prune-by-id.sh`, `smoke-es-memory.sh`, `test-arxiv-v2-pipeline.sh`, `test-es-diagnose.sh` pass; counts v2 = v1 = 3,252,359, rogue 0
- [x] Migration `0004` applied 2026-12-08: `arxiv-v1` and `arxiv-v1-pipeline` deleted (5.9 GB freed); `tests/es/smoke-arxiv-v1.sh` removed. Left: `arxiv-v2` (3,252,359 docs, 4.7 GB) behind the alias, `arxiv-rogue-v1` (0), cluster green

### Rust backend sub-PRD #4: REST search API
- [x] Sub-PRD [`rest-api-search.md`](prd/rust-backend-sub-prds/rest-api-search.md); hub decisions Q15 (`/api/v1`), Q16 (Query DSL only), Q17 (`CORS_ORIGINS`)
- [x] `GET /api/v1/search` (keyword, filters, paging, `sort`, facets) and `GET /api/v1/papers/{*id}`; one JSON error shape; 10 s ES timeout → 503; optional CORS
- [x] Code: `backend/src/api/error.rs`, `backend/src/api/v1.rs` + `v1/` (`params`, `query`, `response` are pure; `search`, `papers` do I/O); `CORS_ORIGINS` in `config.rs`
- [x] Tests: `cargo fmt`, `clippy -D warnings`, 120 tests pass (92 unit, 28 in `tests/`, incl. U1–U6 and I1–I9 in `tests/search_api.rs`); `scripts/test-output.sh` 120/120
- [x] Test data: `SearchFixture` (6 docs, run-unique ids/category, deleted by `_id`, drop guard); after the run `arxiv` = 3,252,359, rogue 0, no `zz-test-*` left
- [x] `curl` smoke on the full index: search 155,454 hits in 357 ms, browse 3,252,359 in 65 ms, `papers/math-ph/0002004` 200, Lucene syntax in `q` → 200, `size=101` → 400, unknown id → 404
- [x] Addition A1 (hub Q18): `q` uses `combined_fields`, default `operator=and` (every word, across fields), `operator=or` opt-in, response echoes `operator` (`null` without `q`); invalid → 400
- [x] A1 checks: `cargo fmt`, `clippy -D warnings`, 124 tests pass (95 unit, 29 in `tests/`, new I10), `scripts/test-output.sh` 124/124; no `zz-test-*` left, `arxiv` = 3,252,359
- [x] A1 `curl` smoke: `q=quantum entanglement&category=quant-ph` `and` 24,464 (295 ms) vs `or` 155,454; without category `and` 28,566 vs `or` 340,656; Lucene-style `q` → 200 with 0 hits (was 3,152,293)

### Roadmap priority
- [x] Re-prioritised 2026-12-12 (hub [Q14](prd/rust-backend-overview.md)): B4 first, then the frontend (F0 + F1), then B5 → B6 → B7 → B3. B3 and B6 are deferred.

## To do
In priority order (hub Q14, §7):
1. [x] **B4** REST search API: sub-PRD [`rest-api-search.md`](prd/rust-backend-sub-prds/rest-api-search.md) Done 2026-12-12
2. [ ] **F0** Frontend hub PRD `docs/prd/vue-frontend-overview.md`: same parent/sub-PRD rule (`docs/prd/vue-frontend-sub-prds/`), and a Vitest + `@vue/test-utils` Test plan in each sub-PRD
3. [ ] **F1** Scaffold the Vue app in `frontend/`, then verify the AGENTS.md frontend build commands
4. [ ] **B5** Static file serving: `static-file-serving.md`
5. [ ] **B6** Upload ingest API: `ingest-upload-api.md` (deferred; use the CLI `ingest` for now)
6. [ ] **B7** Admin tooling: `admin-tooling.md`
7. [ ] **B3** Port `scripts/es-migrate.sh` to a Rust `migrate` command, using the same file format and tracking index (least urgent; use the script for now)
