# Ongoing work

Progress tracker for arxiv-search. Last updated: 2026-12-06.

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

## To do
- [ ] Frontend hub PRD `docs/prd/vue-frontend-overview.md`: same parent/sub-PRD rule (`docs/prd/vue-frontend-sub-prds/`), and a Vitest + `@vue/test-utils` Test plan in each sub-PRD
- [ ] PRD + Rust bulk ingest CLI (`_id = id`; send bulk mapping failures to `arxiv-rogue-v1`); ingest the full dump
- [ ] Analyse v1 (distinct values per field, `created_parse_error` count, rogue docs) and write migration `0002` for `arxiv-v2`
- [ ] Port `scripts/es-migrate.sh` to a Rust `migrate` command, using the same file format and tracking index
- [ ] Scaffold the Vue app in `frontend/`, then verify the AGENTS.md frontend build commands
