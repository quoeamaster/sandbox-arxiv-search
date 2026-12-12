# PRD: Elasticsearch memory limit and crash logs that survive

| | |
|---|---|
| Branch | `feature/01-setup-elasticsearch-schema-for-arxiv` |
| Status | Approved 2026-12-08 |
| Date | 2026-12-08 |

## 1. Goal and users

- **Goal:** when the `arxiv-es` container dies, you can tell why: memory limit, an outside kill, or a JVM crash.
- **Users:** developers running loads in the sandbox, and agents working inside `dev` (which has no `docker` CLI).
- **Trigger:** ES went down once after the first full load (2026-12-08), with no log line.

## 2. Findings (2026-12-08, read-only)

| Check | Value |
|---|---|
| Docker VM RAM (`os.mem.total`) | 7.7 GiB, 96% used |
| ES container cgroup limit | `max` (no limit) |
| ES container memory use | 6.7 GB |
| JVM heap | 4 GiB max, 32% used |
| JVM working directory | `/usr/share/elasticsearch/logs`, so `hs_err_pid*.log`, `gc.log` and heap dumps go there by default |
| Logs dir | inside the container: lost on recreate, can't be read from `dev` |

- Most likely cause: the VM kernel's OOM-killer sent SIGKILL, so the JVM logged nothing. With no container limit, `docker inspect` leaves `OOMKilled=false`.

## 3. Scope and non-goals

**In scope:**
- `compose.yml`, service `elasticsearch`:
  - `mem_limit: 6g`
  - heap `-Xms3g -Xmx3g`
  - `-XX:HeapDumpPath=/usr/share/elasticsearch/data`
  - `ES_LOG_STYLE=file`
  - bind mount `./logs/es:/usr/share/elasticsearch/logs`
  - no `restart:` policy
- `.gitignore`: `logs/`
- `scripts/es-diagnose.sh`: host-side report on why ES stopped
- Tests:
  - `tests/es/test-es-diagnose.sh` (unit)
  - `tests/es/smoke-es-memory.sh` (integration)
- Docs: `docs/sandbox-setup.md`, `docs/ongoing.md`

**Non-goals:**
- Raising the Docker Desktop VM size (stays at 8 GB).
- A memory limit on `dev`.
- Ingest changes, e.g. detecting that ES died in the middle of a run.
- Shipping logs to an external system.

## 4. Decisions

| # | Decision | Reason |
|---|---|---|
| D1 | VM stays at 8 GB | your choice |
| D2 | `mem_limit: 6g`, heap 3g (50% of the limit) | Elastic's guidance on heap size; with a limit, an OOM becomes a cgroup OOM, so `OOMKilled=true` and a `docker events` `oom` event |
| D3 | Logs bind-mounted at `./logs/es`, git-ignored | survive a recreate; readable from `dev` |
| D4 | Heap dumps go to `/usr/share/elasticsearch/data` (`esdata` volume) | a 3 GB `.hprof` stays out of the repo |
| D5 | `ES_LOG_STYLE=file` | server logs go to files in `logs/es` instead of the console; `docker logs` keeps only entrypoint output |
| D6 | No auto-restart | a crash stays visible, and the ingest fails loudly |

## 5. Outputs

- `logs/es/` (host and `dev`):
  - `docker-cluster_server.json` (+ rotated files)
  - `gc.log*`
  - `hs_err_pid*.log` (JVM crash only)
- `scripts/es-diagnose.sh` (host) prints:
  - State: Status, ExitCode, OOMKilled, StartedAt, FinishedAt, RestartCount
  - a verdict from `classify_exit EXIT OOMKILLED`:

    | Exit code | OOMKilled | Verdict |
    |---|---|---|
    | 137 | true | container OOM: the 6g limit was hit |
    | 137 | false | SIGKILL from outside: VM OOM or `docker kill` |
    | 143 | any | stopped normally (SIGTERM) |
    | 0 | any | clean exit |
    | other | any | crash: see `hs_err` / server log |
    | `running` | – | ES is running |

  - `docker events` for the last 24 h (`oom`, `die`, `kill`)
  - `docker stats --no-stream`
  - the last 50 lines of the server log, plus the names of any `hs_err` files and heap dumps

## 6. Edge cases

- Container doesn't exist: the script says so and exits 1.
- `logs/es` is missing on the host: Docker creates it, and the folder is also created up front.
- No log files yet: the script prints "none".
- A heap dump fills the data volume: noted in the docs; delete `*.hprof` after reading it.
- `dev` OOM: `dev` has about 1.7 GB left. If `cargo build --release` gets killed, lower ES to a 4g limit and 2g heap.

## 7. Acceptance criteria

1. The ES cgroup memory limit is 6 GiB (`_nodes/stats` `os.cgroup.memory.limit_in_bytes`).
2. The JVM heap max is 3 GiB.
3. The JVM args include `-XX:HeapDumpPath=/usr/share/elasticsearch/data`.
4. `logs/es/` on the host and in `dev` holds the server log and `gc.log` after ES starts.
5. The logs survive `docker compose up -d --force-recreate elasticsearch`.
6. `scripts/es-diagnose.sh` prints the state, a verdict, events, stats and log tail; `classify_exit` maps every row in §5.
7. `logs/` is git-ignored.
8. Existing checks still pass: `scripts/es-migrate.sh --status`, `tests/es/smoke-arxiv-v1.sh`, `cargo test`.
9. Tests written and passing.

## 8. Test plan

### Unit tests (no Docker, no ES)
- `tests/es/test-es-diagnose.sh`: sources `scripts/es-diagnose.sh` (its `main` doesn't run when sourced) and asserts `classify_exit` for:
  - U1: `137 true` → container OOM
  - U2: `137 false` → outside SIGKILL
  - U3: `143 false` → stopped normally
  - U4: `0 false` → clean exit
  - U5: `1 false` → crash
  - U6: `running` → running

### Integration tests (real ES over HTTP, run in `dev`)
- `tests/es/smoke-es-memory.sh` (read-only, writes no docs):
  - I1: cgroup limit = 6442450944
  - I2: `heap_max_in_bytes` = 3221225472
  - I3: JVM args contain the `HeapDumpPath`
  - I4: `logs/es/` has `*_server.json` and `gc.log`
- Manual on the host: `scripts/es-diagnose.sh` with ES running shows `running` and `OOMKilled=false`.

### Coverage

| AC | Covered by |
|---|---|
| 1 | I1 |
| 2 | I2 |
| 3 | I3 |
| 4 | I4 |
| 5 | I4, re-run after a recreate |
| 6 | U1–U6, manual host run |
| 7 | `git check-ignore logs/es/x` |
| 8 | existing smoke tests, `cargo test` |
| 9 | all of the above |
