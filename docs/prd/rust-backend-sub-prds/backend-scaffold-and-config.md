# Sub-PRD #1: Backend scaffold and config

> This is a sub-PRD and MUST be paired with the parent PRD: [rust-backend-overview.md](../rust-backend-overview.md)

| | |
|---|---|
| Hub row | §7 #1 |
| Status | Done 2026-12-06. The official `elasticsearch` 8.19.0-alpha.1 client passed I1 against ES 9.1.0, so no reqwest fallback is needed. |
| Date | 2026-12-06 |

## 1. Goal and users
**Goal:** a buildable, tested `arxiv-search` binary that every later sub-PRD can build on. It proves the whole chain works end to end: CLI, config, logging, the ES client and the HTTP server.

**Users:**
- developers: they run the CLI in the `dev` container
- later sub-PRDs, which add features on top of this skeleton

## 2. Scope and non-goals
**In scope:**
- **Crate:** `backend/`, crate `arxiv-search`, edition 2024, stable toolchain, no `rust-toolchain.toml`.
- **CLI:** subcommands `serve` and `ingest`, plus global arguments.
- **Config:** loading with a fixed precedence and validation.
- **Logging:** `tracing`.
- **Errors:** `thiserror` in library code, `anyhow` in the binary.
- **ES client:** official `elasticsearch` 8.x, plus a compatibility test against ES 9.1.
- **`serve`:** axum on `BIND_ADDR`, with only `GET /api/health`. Graceful shutdown on SIGINT/SIGTERM.
- **`ingest <file>`:** a stub. It validates the path, then exits with "not implemented".
- **`ES_URL` move:**
  - add it to `.env`, and to `.env.example` as a hint
  - in `compose.yml`, add `env_file: .env` and remove `ES_URL` from `environment`
  - recreate the container
  - update the docs
- **Docs:** `AGENTS.md` backend section (drop the "provisional" note for the backend), `docs/sandbox-setup.md`, the hub's §7 link and §6 decisions, and `docs/ongoing.md`.

**Non-goals:**
- ingest logic (#2), `migrate` (#3), search endpoints (#4), static files (#5)
- auth, CORS, compression (later sub-PRDs)

## 3. Inputs and outputs

### CLI
```
arxiv-search [GLOBAL OPTIONS] <COMMAND>

Global (accepted before or after the subcommand; clap `global = true`):
  --es-url <URL>        env ES_URL     (required, no default)
  --log-level <FILTER>  env RUST_LOG   (default "info"; any tracing EnvFilter, e.g. "arxiv_search=debug")
  --env-file <PATH>     no env var     (default: dotenvy search for .env from the current directory upwards; optional)

Commands:
  serve [--bind <ADDR>]   env BIND_ADDR (default 0.0.0.0:8080)
  ingest <FILE>           stub until sub-PRD #2
```

### Precedence (every option)
Values are taken in this order, highest first:
1. CLI flag
2. process environment variable
3. `.env` file
4. built-in default

dotenvy never overwrites a variable that is already set. `--env-file` is read in a first pass, before clap resolves the `env = …` fallbacks: the code pre-scans argv for `--env-file`, loads that file, then does the full parse.

### Logging
Logs go through `tracing-subscriber` `fmt`, as human-readable text on stderr. The filter comes from `--log-level` / `RUST_LOG`.

### `GET /api/health`
```json
{
  "api": { "status": "ok", "version": "0.1.0" },
  "elasticsearch": { "status": "ok", "cluster_status": "yellow", "version": "9.1.0" }
}
```

| ES state | `elasticsearch.status` | HTTP |
|---|---|---|
| cluster `green` or `yellow` | `ok` | 200 |
| cluster `red` | `error` | 503 |
| unreachable, or no answer within 2 s | `unavailable` (`cluster_status` and `version` are `null`) | 503 |

`api.status` is always `ok` when the server answers. `yellow` counts as ok, because unassigned replicas are normal on a single node.

### Exit codes
- `0`: success
- `1`: runtime or config error, with a one-line message on stderr
- `2`: CLI usage error (clap's default)

## 4. Edge cases
| Case | Behaviour |
|---|---|
| `ES_URL` missing everywhere | Exit 1: `ES_URL is not set: pass --es-url, set ES_URL, or add it to .env`. |
| `ES_URL` isn't a valid http(s) URL | Exit 1, with the bad value shown. |
| `--env-file` path doesn't exist | Exit 1. With no `--env-file` and no `.env`, there's no error: the env alone is used. |
| Invalid `--log-level` filter | Exit 1, with the parse error. |
| Invalid `--bind`, or port already in use | Exit 1, with the address and the OS error. |
| ES not up yet when `serve` starts (ES can take 10 s or more) | `serve` starts anyway and logs a `WARN`. A background task retries every 2 s and logs `INFO` once ES is reachable. If ES is still down after 60 s, it logs a `WARN` again and stops retrying. `/api/health` answers 503 in the meantime. |
| `ingest` with a missing or unreadable file | Exit 1: `cannot read <path>: <reason>`. |
| `ingest` with a readable file | Exit 1: `ingest is not implemented yet (sub-PRD #2)`. |
| SIGINT/SIGTERM during `serve` | Graceful shutdown: in-flight requests finish, then exit 0. |

## 5. Constraints
- **ES client:** the official `elasticsearch` crate, the newest 8.x on crates.io (Q1).
- **If the 8.x client fails the compatibility tests against ES 9.1:**
  - switch the `es` module to a thin `reqwest` client, sending the Query DSL as JSON
  - log this `WARN` once at every startup: `ES official crate 8.x not compatible to ES 9.x server, fall back to reqwest | QueryDSL directly`
  - record the change in hub §4 and §6

  The switch is made at development time, so only one client is ever compiled in.
- **Alias:** the backend talks to the alias `arxiv` only. The test-data rule in AGENTS.md applies.
- **Environment:** everything runs in the `dev` container, `/data` is read-only, and `ES_URL` is never hard-coded.
- **Container recreate:** this step stops the session that runs Claude. The user runs it from the host, and only after I ask for permission.

## 6. Crates (confirms hub §4 for this scope)
| Crates | Used for |
|---|---|
| `clap` (`derive`, `env`) | CLI |
| `dotenvy` | loading `.env` |
| `tokio` (`rt-multi-thread`, `macros`, `signal`, `net`, `time`, `fs`) | async runtime |
| `axum`, `tower-http` (`trace`) | HTTP server. The `timeout` layer isn't needed yet: the health check has its own 2 s timeout. |
| `serde` (`derive`), `serde_json` | JSON |
| `elasticsearch` (8.x) | ES client |
| `thiserror`, `anyhow` | errors |
| `tracing`, `tracing-subscriber` (`env-filter`, `fmt`) | logging |

**Dev-only:** `wiremock`, `tower` (`util`), `http-body-util`.

The newest stable version of each crate is pinned at scaffold time.

## 7. Test plan
**Unit tests** (no ES needed):

| # | Test | Covers |
|---|---|---|
| U1 | Precedence: CLI beats env, env beats `.env`, `.env` beats the default. Config is resolved by a pure function that takes CLI values and an env lookup, so the tests never touch the real process env. | AC2 |
| U2 | `ES_URL` missing or invalid gives the exact error message | AC3 |
| U3 | Invalid `--log-level` and invalid `--bind` are rejected | AC3 |
| U4 | Missing `--env-file` errors. No `.env` at all is fine. | AC3 |
| U5 | Mapping from cluster state to health: green and yellow → ok/200, red → error/503, transport error or timeout → unavailable/503 | AC4 |
| U6 | The `/api/health` handler, via `tower::ServiceExt::oneshot` with `wiremock` standing in for ES: the body shape matches §3 for an ok ES, a red cluster, and an unreachable ES | AC4 |
| U7 | CLI: global options are accepted before and after the subcommand. `ingest` with a missing file and with an existing file gives the right errors and exit code 1. | AC1, AC5 |

**Integration tests** (real ES from `ES_URL`, run by plain `cargo test`; if ES is missing they fail with a clear message):

| # | Test | Covers |
|---|---|---|
| I1 | ES client compatibility: `info` and `cluster.health` against ES 9.1 parse correctly. A `_search` on alias `arxiv` succeeds. A `_bulk` of 2 docs into `arxiv`, with ids `test-scaffold-compat-1` and `-2`, reports no errors, and the docs can then be read back. Test-data rule: the test refuses to run if those ids already exist, and the cleanup deletes exactly those 2 ids by `_id`. The test body runs in a spawned task so the cleanup still runs if it panics. | AC6 |
| I2 | End to end: start the real router on `127.0.0.1:0`, then `GET /api/health` returns 200 with `elasticsearch.status = "ok"` | AC4 |

## 8. Acceptance criteria
1. `arxiv-search --help` lists `serve` and `ingest`, plus the global options `--es-url`, `--log-level` and `--env-file`.
2. Option precedence is CLI > env > `.env` > default for every option (U1).
3. Every config error from §4 exits 1 with its message (U2–U4).
4. `cargo run -- serve` listens on `0.0.0.0:8080`, and `curl localhost:8080/api/health` from the host returns 200 with the §3 body. With ES stopped it returns 503 with `unavailable` (U5, U6, I2).
5. `ingest` behaves as §4 says (U7).
6. The ES 8.x client passes I1 against ES 9.1, or the reqwest fallback from §5 is in place, with its WARN log and the hub updated.
7. `ES_URL` exists only in `.env` (hint in `.env.example`). `compose.yml` has `env_file: .env` and no `ES_URL`. After the container is recreated, `env | grep ES_URL` shows the value, and `scripts/es-migrate.sh --status` still works.
8. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` all pass, and the tests are written and passing.
9. Docs are updated: `AGENTS.md` backend section, `docs/sandbox-setup.md`, the hub (§7 link and status, §6), and `docs/ongoing.md`.
