# PRD: Rust backend overview (hub)

| | |
|---|---|
| Issue | TBD |
| Status | Draft, awaiting review |
| Date | 2026-12-06 |

This is a **hub** document. It lists what the backend provides, how it's split into modules, and which crates each module plans to use. Each module gets its own detailed PRD (§7) before any code is written. Crate choices here are proposals, and the detailed PRDs confirm them.

## 0. Parent / sub-PRD rule

This hub PRD is **always the parent** of every backend sub-PRD. It's a living document that is updated over time.

- **The first rule of every sub-PRD**, at the top just under its title, is always exactly:
  > This is a sub-PRD and MUST be paired with the parent PRD: [rust-backend-overview.md](../rust-backend-overview.md)
- **Location:** the hub is `docs/prd/rust-backend-overview.md`. Every backend sub-PRD lives in `docs/prd/rust-backend-sub-prds/`. Frontend PRDs follow the same pattern later, with a `vue-frontend-overview.md` hub and a `vue-frontend-sub-prds/` folder. That includes the Test plan rule below, with Vitest as the test runner.
- **Test plan:** every sub-PRD has a **Test plan** section (AGENTS.md rule 2) that lists its unit and integration tests. A sub-PRD is marked Done only when those tests pass.
- **Linking:** when a sub-PRD is created, its row in §7 here gets a link to the file and its status (Draft / Approved / Done). The sub-PRD links back through the rule above. Links go both ways, so you can always get from one document to the other.
- **Keeping them in sync:** when a sub-PRD changes something this hub states (a crate choice, a command, a config key, an answered open question), the same change updates the hub. §4 and §6 here then reflect the latest decision, and the sub-PRD holds the detail.
- **Conflicts:** if the hub and a sub-PRD disagree, the more recently approved one wins, and the other is fixed in the same change.

## 1. Goal and users

**Goal:** a single Rust binary, `arxiv-search`, that:
- serves the search REST API and the compiled Vue frontend on port **8080**
- bulk-ingests the arXiv dump (~5 GB NDJSON) into Elasticsearch, so v1 can be analysed and the v2 schema designed
- has room for admin tooling later, such as migrations, reindex and alias swaps

**Users:**
- end users of the web UI, through the REST API and the static files
- developers and operators, through the CLI subcommands

## 2. Scope and non-goals

**In scope (this hub):** the module list, the CLI shape, the crate choices, cross-cutting rules (config, errors, logging, testing) and the order of the detailed PRDs.

**Non-goals (this hub):** endpoint payloads, query DSL, bulk tuning numbers and UI. These belong in the detailed PRDs.

## 3. Modules and features

### M1. CLI (`clap`)
One binary with subcommands:

| Command | Purpose | Phase |
|---|---|---|
| `arxiv-search serve` | REST API and static files on `0.0.0.0:8080` | 1 |
| `arxiv-search ingest <file>` | stream the NDJSON dump into ES through the alias `arxiv` | 1 |
| `arxiv-search migrate [--status]` | Rust port of `scripts/es-migrate.sh`, with the same file format and the same `arxiv-migrations` tracking index. Lowest priority (Q14); until then use `scripts/es-migrate.sh`. | later |
| `arxiv-search admin …` | admin tooling, e.g. reindex v1→v2, alias swap, index stats | later |

Each option can come from a CLI flag, an env var, `.env` or a default, in that order of precedence. clap's `env` feature handles this: `#[arg(long, env = "ES_URL")]`.

**Global options**, which every subcommand inherits (`global = true`):
- `--es-url` (`ES_URL`)
- `--log-level` (`RUST_LOG`)
- `--env-file` (path)

See sub-PRD #1.

**Port:** 8080 is correct. It's the one mapped in `compose.yml`. The bind address is set by `BIND_ADDR` (default `0.0.0.0:8080`). Inside the container it must bind `0.0.0.0`, or the host can't reach it.

### M2. Config (`.env`)
- At startup, `dotenvy` loads `.env` if it exists. Real env vars win over `.env`. Then a typed `Config` struct is built and validated, and the binary fails fast with a clear message if anything is missing.
- Planned keys: `ES_URL`, `BIND_ADDR`, `STATIC_DIR`, `RUST_LOG`, `CORS_ORIGINS` (#4, Q17). Ingest settings (`INGEST_BATCH_SIZE`, `INGEST_CONCURRENCY`) are added by the ingest PRD.
- **Where `ES_URL` lives today:** in `compose.yml`, under `services.dev.environment`. It isn't in a script or in `.env`. `scripts/es-migrate.sh` and `tests/es/smoke-arxiv-v1.sh` read it from the container environment.
- **Decided move (Q4):** `compose.yml` stops naming `ES_URL`. The value lives only in `.env`:
  1. add `ES_URL=http://elasticsearch:9200` to `.env`. Also add it to `.env.example` as a hint, because `.env.example` is the only env file kept in git.
  2. in `compose.yml`, remove `ES_URL` from `services.dev.environment`, and add `env_file: .env` to the `dev` service. Without that line, Compose reads `.env` only for `${…}` substitution and never passes it into the container. With it, `scripts/es-migrate.sh` and the smoke test keep working.
  3. recreate the `dev` container, and update `docs/sandbox-setup.md`
  
  `.env` is then the single source of truth for the container and the backend. This is done in sub-PRD #1, with its own approval before the container is touched.
- Never hard-code `ES_URL` in Rust.

### M3. Elasticsearch client layer (`es`)
- Uses the official `elasticsearch` crate, **8.x line**, pinned to the latest 8.x on crates.io (Q1). The project uses no 9.x-only features.
  - Caveat: the Rust client has mostly been published with `-alpha` version tags, even on 8.x, so "final" here means the newest published 8.x.
  - The cluster is ES **9.1**. Sub-PRD #1 must prove that the 8.x client works against 9.1, using a health call plus a `_bulk` and `_search` on a sample. If it doesn't, the fallback is a thin `reqwest` client.
- One shared client, built from `ES_URL` and cloned into the API state and the ingest workers.
- It always targets the alias `arxiv`. The rogue index `arxiv-rogue-v1` is only used for bulk mapping failures.
- It has typed `serde` models of the `arxiv-v1` `_source` (`categories: Vec<String>`, `versions[]` with `created_dt`).
- A health check (`GET /`, cluster health) runs at startup and backs `/api/health`.

### M4. REST API (`serve`, `axum`)
- Every route sits under the `/api` prefix, so API routes never collide with static paths.
- Endpoints (detail: sub-PRD #4):
  - `GET /api/health` (unversioned, ops)
  - `GET /api/v1/search?q=&operator=&category=&from=&to=&author=&license=&sort=&page=&size=`: results include facets (categories, years), so there's no separate `/facets` endpoint
  - `GET /api/v1/papers/{id}`
- Versioned paths `/api/v1/…` (Q15); `q` goes through a typed Query DSL only (Q16).
- Middleware (`tower-http`): request tracing, gzip/br compression, request-size limits, timeouts (10 s on ES calls), and CORS from `CORS_ORIGINS` (Q17).
- Graceful shutdown on SIGTERM/SIGINT.

### M5. Static file serving (`serve`, `tower-http::services::ServeDir`)
- Serves the production build of the Vue/Vite app from disk, at `/` (Q2). `STATIC_DIR` is the **absolute path** of the build output folder, e.g. `/workspace/frontend/dist`. At startup the backend fails fast if `STATIC_DIR` isn't absolute or has no `index.html`.
- SPA fallback: any non-`/api` path that isn't a file returns `index.html`, so client-side routing works.
- Cache headers: hashed `assets/*` are long-lived and immutable, and `index.html` is `no-cache`.
- During development, Vite (`:5173`) proxies `/api` to `:8080`, so the backend doesn't need to serve the frontend.
- No embedding: the frontend is never compiled into the binary.

### M6. Bulk ingest (`ingest`)
- Streams `/data/arxiv-metadata-oai-snapshot.json` (read-only) line by line. Memory stays bounded and the file is never fully loaded.
- Batches docs into `_bulk` requests to the alias `arxiv` with `_id = id`, so a re-ingest overwrites instead of duplicating. Several batches are in flight at once, and 429s and transport errors are retried with backoff.
- Any bulk item that fails with a mapping error is resent to `arxiv-rogue-v1` with the bulk error as `rogue_reason` (see `docs/prd/arxiv-index-schema-v1.md` §4).
- `--limit N` for sample runs, a progress bar, and a final summary (read / indexed / rogue / failed / elapsed).
- Load mode (Q9): Heavy (CLI default) sets `refresh_interval: -1` on the write index during the load and restores it at the end, also on abort and interrupt. Light (`--light`, or `--limit`) leaves settings alone. A stale `-1` at start is reset to `1s` with a warning. Detail: sub-PRD #2.
- Duplicate ids (Q13): main docs carry an external version (`update_date`, then line number), so the newest copy wins; the report counts the other copies as `overwrite`.
- **Later:** a configurable id field (`--id-field`) for datasets without `id`. Out of scope for #2.
- **Later:** a file-upload API (`POST /api/admin/ingest`, streamed body) reuses the same ingest core, which reads from any `AsyncBufRead`, either a file or a request body. The job runs in the background and the client polls its status.
  - Priority (Q14): lowest; until then use the CLI `ingest`.
  - Scope (Q3): uploads can be the full ~5 GB dump. The body is streamed to the ingest core and never buffered in memory or saved whole to disk.
  - Security (Q3): no auth, because the API only runs locally. Auth is required before the API is exposed beyond localhost.

### M7. Cross-cutting
- **Errors:** `thiserror` for typed errors in the library modules, and `anyhow` at the binary/CLI edge. API errors map to JSON `{error, message}` with the right status codes.
- **Logging:** `tracing` and `tracing-subscriber`, filtered by `RUST_LOG`.
- **Layout:** a single crate in `backend/` with `src/main.rs` (CLI) and `src/lib.rs` (modules `config`, `es`, `api`, `static_files`, `ingest`, later `migrate` and `admin`). Split into a Cargo workspace only if it grows.
- **Module files (Q8):** a module with submodules is `foo.rs` + `foo/`, never `foo/mod.rs`. A module without submodules stays a single `foo.rs`. Enforced by `clippy::mod_module_files = "deny"` in `Cargo.toml`. Only exception: `tests/common/mod.rs`, because a `tests/common.rs` would be built as its own test crate.

## 4. Crates per module (proposal)

| Module | Crates |
|---|---|
| CLI | `clap` (features `derive`, `env`) |
| Config | `dotenvy`, plus clap `env` for typed values |
| Async runtime | `tokio` (`full`, or `rt-multi-thread`, `macros`, `signal`, `fs`, `io-util`) |
| ES client | `elasticsearch` (official, latest 8.x), with `reqwest` as the fallback (see M3) |
| REST API | `axum`, `tower`, `tower-http` (`trace`, `compression-gzip`, `compression-br`, `cors`, `limit`, `timeout`) |
| Static files | `tower-http` (`fs`: `ServeDir` and a `ServeFile` fallback) |
| Serialization | `serde` (`derive`), `serde_json` |
| Ingest | `tokio` (`io-util` line streaming), `futures` (`buffer_unordered` for concurrency), `indicatif` (progress), hand-written retry, `tokio-util` (`CancellationToken`) (confirmed in #2); dev: `uuid` for test ids |
| Upload (later) | `axum` streamed `Body` (`tokio-util` `StreamReader` to adapt it to `AsyncBufRead`) |
| Migrate | `sha2` (checksum, same as `sha256sum` in the bash runner), `serde_json` |
| Errors and logging | `thiserror`, `anyhow`, `tracing`, `tracing-subscriber` (`env-filter`, `fmt`) |
| Testing | `tokio::test`, `tower::ServiceExt::oneshot` for handlers, `wiremock` for ES-less unit tests, and real-ES integration tests that follow the AGENTS.md test-data rule |

Versions are pinned to the latest stable releases when the crate is scaffolded.

## 5. Constraints
- Everything runs inside the `dev` container. Build output goes to `/target` (`CARGO_TARGET_DIR`).
- `/data` is read-only. Sample files go to a temp dir.
- The backend uses the alias `arxiv` only, never versioned index names. The rogue index is the one exception, and only for ingest failures.
- Any test that writes to a real ES index deletes exactly the docs it inserted, by `_id`, in a teardown.
- Every code change adds or updates unit tests (AGENTS.md rule 4):
  - Pure logic is unit-tested without ES: parsing, query building, bulk-response handling and config validation.
  - ES and HTTP paths get integration tests.
- Before a task is finished: `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`.

## 6. Decisions log

Answered 2026-12-06. New questions are added here as they come up.

| # | Question | Decision |
|---|---|---|
| Q1 | ES client | Official `elasticsearch` crate, latest 8.x. No 9.x features are needed. Compatibility with ES 9.1 is verified in sub-PRD #1. |
| Q2 | Static files | Served from disk. `STATIC_DIR` is the absolute path of the build folder. No embedding. |
| Q3 | Upload ingest | The full ~5 GB dump is allowed, and the upload is streamed. Localhost only, no auth for now. Auth is needed before any wider exposure. |
| Q4 | `ES_URL` location | Only in `.env` (hint in `.env.example`). `compose.yml` stops naming it and uses `env_file: .env`. |
| Q5 | Rust `migrate` port | The bash runner `scripts/es-migrate.sh` stays. The port gets its own sub-PRD (#3), now the lowest priority (Q14, 2026-12-12) instead of "right after #2". |
| Q6 | Global CLI options | `--es-url`, `--log-level` and `--env-file` are global. The precedence is CLI > env > `.env` > default. (#1) |
| Q7 | `/api/health` shape | Two statuses: `api` and `elasticsearch` (`ok`, `unavailable` or `error`). ES `yellow` counts as ok. HTTP 200 only when ES is ok, otherwise 503. `serve` starts even when ES is down. (#1) |
| Q8 | Module file layout | `foo.rs` + `foo/` (Rust 2018+ style), no `mod.rs`. Large modules are split by concern (e.g. `es/client.rs`, `es/health.rs`). Enforced by `clippy::mod_module_files`. Exception: `tests/common/mod.rs`. |
| Q9 | Ingest load mode | Heavy (CLI default): `refresh_interval: -1` during the load, restored at the end. Light: settings untouched. Every run resets a stale `-1` to `1s`, logs a WARN and adds it to the report `warnings: {count, context}`. (#2) |
| Q10 | Bad input lines | Invalid JSON or no string `id` → `arxiv-rogue-v1`, `_id = <source>#L<N>`, raw line in `raw`. Any non-retryable bulk item error also goes to rogue. (#2) |
| Q11 | Ingest exit codes | 0 completed (rogue allowed), 1 failed docs / abort, 2 usage, 130 interrupted. (#2) |
| Q12 | Ingest resume | `--skip N`; the report prints `last_acked_line`. Re-ingest is safe because `_id = id`. (#2) |
| Q13 | Duplicate ids in the input | Newest copy wins: `version = yyyymmdd(update_date) × 10^9 + line`, `version_type: external_gte`; missing date → 0. Report field `overwrite` = copies that replaced or lost to a doc with the same id (93 in today's dump). (#2) |
| Q14 | Roadmap priority (2026-12-12) | Order: #4 REST search API → frontend hub PRD (F0) + Vue scaffold (F1) → #5 → #6 → #7 → #3. #3 and #6 are deferred: `scripts/es-migrate.sh` and the CLI `ingest` cover them meanwhile. |
| Q15 | API path versioning (2026-12-12) | Public routes live under `/api/v1/…`; `/api/health` stays unversioned. Breaking shape changes go to a new `/api/vN`. (#4) |
| Q16 | Search query building (2026-12-12) | User input `q` is never passed to `query_string` / `simple_query_string`. A pure builder makes a typed Query DSL `bool` query (`combined_fields` + `filter` clauses + `aggs`). (#4, A1) |
| Q17 | CORS (2026-12-12) | `CORS_ORIGINS` in `.env` (comma-separated). Unset → no CORS layer. Same-origin in production (#5). (#4) |
| Q18 | `q` operator (2026-12-12) | Default `and`: every word must match, across the searched fields (`combined_fields`, not `best_fields`). `operator=or` is opt-in. The response echoes `operator` (`null` without `q`). (#4 A1) |

## 7. Sub-PRDs (roadmap)

Each row becomes a link once the sub-PRD file exists (§0).

| # | Sub-PRD file | Covers | Depends on | Priority | Status |
|---|---|---|---|---|---|
| 1 | [`backend-scaffold-and-config.md`](rust-backend-sub-prds/backend-scaffold-and-config.md) | crate scaffold, CLI skeleton, config / `.env` (incl. `ES_URL` move), ES 8.x client vs 9.1 check, logging, errors | – | – | Done 2026-12-06 |
| 2 | [`bulk-ingest-cli.md`](rust-backend-sub-prds/bulk-ingest-cli.md) | M6 ingest CLI and the full-dump load for v2 analysis | 1 | – | Done 2026-12-08 |
| 4 | [`rest-api-search.md`](rust-backend-sub-prds/rest-api-search.md) | M4 endpoints, query DSL, pagination, facets | 1 | 1 (most urgent) | Done 2026-12-12 |
| 5 | `static-file-serving.md` | M5 static serving, SPA fallback, caching | 1, frontend scaffold | 3 | Not started |
| 6 | `ingest-upload-api.md` | streamed file-upload ingest, background jobs; until then use the CLI `ingest` | 2 | 4 | Not started |
| 7 | `admin-tooling.md` | admin commands (reindex, alias swap, stats) | 3 | 5 | Not started |
| 3 | `rust-migrate.md` | `migrate` port of `scripts/es-migrate.sh`; until then use the script | 2 | 6 (least urgent) | Not started |

- `#` is a stable ID; **Priority** gives the order (Q14).
- Priority 2 is the frontend: hub `docs/prd/vue-frontend-overview.md` (F0) + Vue scaffold in `frontend/` (F1).
- All backend sub-PRD files live in `docs/prd/rust-backend-sub-prds/`.

## 8. Acceptance criteria (for this hub)
1. Every module listed above has a planned sub-PRD in §7. Each sub-PRD opens with the §0 parent rule, and its §7 row links to it.
2. The crate choices in §4 are confirmed or replaced in each detailed PRD.
3. Any new open question is added to §6 and answered before the sub-PRD that depends on it is approved.
4. Each sub-PRD has a Test plan, and its tests run in `cargo test`.
