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

## To do
- [ ] Write the first PRD (e.g. bulk ingest CLI) in `docs/prd/`
- [ ] Define the Elasticsearch index mapping in [`resources/es-mappings.json`](../resources/es-mappings.json) (currently empty)
- [ ] Scaffold the Rust crate in `backend/` (`arxiv-search` with `ingest` and `serve`) and the Vue app in `frontend/`, then verify the AGENTS.md build commands
