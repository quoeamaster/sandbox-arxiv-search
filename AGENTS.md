# AGENTS.md

Rules for AI coding agents working in this repository. `CLAUDE.md` imports this file, so this is the single source of truth.

## Workflow rules

1. **Plan first.** Before writing any code or creating or updating any documentation, enter plan mode. Explore the relevant files, write down the plan, and wait for the user to approve it. Don't edit files until the plan is approved.
2. **PRD before code.** For code changes, write a PRD (product requirements document) during planning, before writing any code:
   - Ask the user questions one topic at a time (goal and users, scope and non-goals, inputs and outputs, edge cases, constraints, acceptance criteria). Don't guess missing requirements.
   - Summarize the answers as a PRD, save it in the right place below, and get the user's approval:
     - Backend feature: a sub-PRD in `docs/prd/rust-backend-sub-prds/<feature-kebab-case>.md`. Its first line under the title is the parent rule from [`docs/prd/rust-backend-overview.md`](docs/prd/rust-backend-overview.md) §0. In the same change, update the hub: link the sub-PRD in its roadmap (§7) and record new decisions (§4, §6).
     - Frontend feature: the same pattern, with the hub `docs/prd/vue-frontend-overview.md` and the folder `docs/prd/vue-frontend-sub-prds/`.
     - Anything else (e.g. Elasticsearch schema, environment): a standalone PRD in `docs/prd/<feature-kebab-case>.md`.
   - Every PRD has a **Test plan** section with three parts:
     - the unit tests
     - the integration tests (against ES or HTTP, following [Test data in real indices](#test-data-in-real-indices))
     - which acceptance criteria each test covers

     The acceptance criteria include "tests written and passing".
   - **Action points only:** write new PRDs, and any PRD section being added or updated, as bullets, tables and numbered criteria, with no background paragraphs. Leave approved text that isn't being changed as it is.
   - The implementation plan must follow from the approved PRD.
3. **No changes before verification.** While planning, only run read-only commands. Don't edit files, rebuild images, or start, stop or restart containers or services until the user has reviewed and approved the plan. Ask for permission again before each action that is destructive or hard to undo.
4. **Tests are part of every change.** Every code change adds or updates unit tests for the logic it touches: new behaviour, bug fixes (with a test that reproduces the bug), and the edge cases listed in the PRD. A task isn't finished until those tests pass. If code is hard to unit-test (I/O, Elasticsearch calls), split it so the logic can be tested on its own, and cover the rest with integration tests.

## Git

The user reviews every change before it goes into git. By default, agents don't run git commands that change the repository:

- Don't run `git add` (including `git add .`), `git commit` (including `git commit -am "..."`), `git push`, or create branches or pull requests.
- When work is ready, list the changed files and **suggest** the commands for the user to run, for example:
  ```bash
  git add <files>
  git commit -m "<suggested message>"
  ```
- Read-only git commands (`git status`, `git diff`, `git log`) are fine.
- Run a git command that changes the repository only when the user explicitly asks for it in the current task.

## Build, test and run

All commands run **inside the `dev` sandbox container** (see [docs/sandbox-setup.md](docs/sandbox-setup.md)).

> The frontend commands are provisional: `frontend/` isn't scaffolded yet. Update that section once it is.

### Backend (Rust, `backend/`)

Run from `backend/`. Build output goes to `/target` (`CARGO_TARGET_DIR`), not `backend/target`.

```bash
cargo build                         # debug build
cargo run -- --help                 # subcommands and global options
cargo run -- serve                  # API on 0.0.0.0:8080 → http://localhost:8080/api/health on the host
cargo run --release -- ingest /data/arxiv-metadata-oai-snapshot.json   # full load (heavy mode)
cargo run -- ingest /tmp/sample.json --light --json            # sample load, JSON report
cargo test                          # unit + integration tests (integration tests need the real ES)
cargo fmt                           # format code
cargo clippy --all-targets -- -D warnings   # lint; warnings count as errors
```

- **Global options** (all subcommands): `--es-url` (`ES_URL`), `--log-level` (`RUST_LOG`, default `info`) and `--env-file` (default: `.env` found from the current directory upwards). The precedence is CLI flag > env var > `.env` > default. `serve` also takes `--bind` (`BIND_ADDR`, default `0.0.0.0:8080`).
- **API endpoints** (`serve`): `GET /api/health`, `GET /api/v1/search` (`q`, `operator` = `and` (default) \| `or`, `category`, `from`, `to`, `author`, `license`, `sort`, `page`, `size`) and `GET /api/v1/papers/{id}`. `CORS_ORIGINS` (comma-separated, in `.env`) enables CORS; unset = off. Detail: [sub-PRD #4](docs/prd/rust-backend-sub-prds/rest-api-search.md).
- **Elasticsearch URL:** `ES_URL` is set only in the repo-root `.env` (template: `.env.example`). `compose.yml` passes it into the container with `env_file`. Don't hard-code it.
- **Design:** see the hub PRD [docs/prd/rust-backend-overview.md](docs/prd/rust-backend-overview.md) and its sub-PRDs.
- **Ingest flags:** `--limit N` (implies `--light`), `--skip N` (resume from the report's `last acked line`), `--light`, `--batch-size` (1000), `--concurrency` (4), `--json`. Exit codes: 0 done (rogue docs allowed), 1 failed docs or abort, 130 interrupted. Detail: [sub-PRD #2](docs/prd/rust-backend-sub-prds/bulk-ingest-cli.md).
- **Helper scripts** (run from the repo root):
  - `scripts/test-output.sh`: run every backend test on its own and keep stdout + stderr in `backend/tests/output/<test-file.rs>-<test-fn-name>.out`. Run it as the last step of a backend change, after `cargo fmt` / `clippy` / `cargo test` pass. Needs ES up. Not for edit–test loops.
  - `scripts/prune-by-id.py FILE [--yes]`: delete exactly the docs that ingesting FILE created, by `_id`, from the alias `arxiv` (its write index) and `arxiv-rogue-v1`. Run it when a load of FILE failed or warned (before the next run), when a re-run of FILE needs a clean baseline, or after a manual sample load. Wait 60 s before re-ingesting the same ids. Not for test fixtures, not to reset the index. Smoke test: `tests/es/smoke-prune-by-id.sh`.
- **Module files:** use `foo.rs` + `foo/bar.rs`, never `foo/mod.rs`. Clippy (`mod_module_files`) rejects `mod.rs`. Only exception: `tests/common/mod.rs`.
- The data in `/data` is read-only. Never write there.
- Ingesting the full dump (~5 GB) is slow. Test with a small sample first, e.g. `head -n 1000 /data/arxiv-metadata-oai-snapshot.json > /tmp/sample.json`.

### Frontend (Vue + Vite + Tailwind CSS, `frontend/`)

Run from `frontend/`. Tailwind runs as part of Vite's build, so there's no separate Tailwind command.

```bash
npm install                         # install dependencies (into the node-modules volume)
npm run dev -- --host 0.0.0.0       # dev server → http://localhost:5173 on the host
npm run build                       # production build into frontend/dist
npm run preview -- --host 0.0.0.0   # serve the production build locally
npm run lint                        # if defined in package.json
npm run test                        # unit tests (Vitest), required
```

- Unit tests are required for the frontend too (rule 4). When the frontend is scaffolded, set up **Vitest** with `@vue/test-utils` and `jsdom`, and define `"test": "vitest run"` in `package.json`.

- `--host 0.0.0.0` is required: without it Vite only listens inside the container and the host can't reach it.
- Add packages with `npm install <pkg>` (or `npm install -D <pkg>` for dev tools) so `package.json` and `package-lock.json` stay in sync.

### Elasticsearch schema

The schema (mappings, ingest pipelines, aliases) is a series of numbered migrations in `resources/es-migrations/`. See [docs/es-migrations.md](docs/es-migrations.md).

```bash
scripts/es-migrate.sh               # apply pending migrations (tracked in the `arxiv-migrations` index)
scripts/es-migrate.sh --status      # list applied / pending migrations
tests/es/smoke-arxiv-v2.sh          # smoke test the live schema (v2, via alias arxiv) on a 1000-line sample
tests/es/test-arxiv-v2-pipeline.sh  # v2 pipeline unit test (_simulate, no writes)
```

- Never edit an applied migration file. Add a new one with the next number (`NNNN_<action>_<index>.json`).
- Backend code reads and writes through the alias `arxiv`, never a versioned index name.

### Test data in real indices

Any test or script that writes to a real Elasticsearch index must delete **exactly** the documents it inserted. Delete them by `_id`, never with `match_all` or delete-by-query on the whole index. Run the cleanup in a `trap` or teardown so it also runs when the test fails, and refuse to run if the test ids already exist. This prevents duplicates and unexpected query results.

### Before finishing a task

Run the checks for every part you changed, and report the results:
- Backend: `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`. Any new or changed logic must have unit tests (rule 4).
- Frontend: `npm run build` and `npm run test`, plus `npm run lint` if it exists. Any new or changed logic or component must have unit tests (rule 4).
- Elasticsearch schema: `scripts/es-migrate.sh`, then the matching smoke test in `tests/es/`

## Documentation

For any task that creates or updates documentation (how-to guides, setup or runbook docs, workflow write-ups in `docs/`), follow the skill at
[`.claude/skills/documentation-template/SKILL.md`](.claude/skills/documentation-template/SKILL.md).

- Every doc uses four sections: **Aim / Goal**, **Plan**, **Resources**, **Scripts / Commands**.
- Start from the skeleton in [`.claude/skills/documentation-template/template.md`](.claude/skills/documentation-template/template.md).
- Reference example: [`docs/sandbox-setup.md`](docs/sandbox-setup.md).
- **Action points only**, going forward: new docs, and any section you add or update, are bullets, steps, tables and commands. In Resources, link to the real files and quote only the key lines.
- **`docs/thoughts-*.md` are the user's own notes:** never edit, trim or convert them.
