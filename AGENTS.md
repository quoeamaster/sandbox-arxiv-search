# AGENTS.md

Rules for AI coding agents working in this repository. `CLAUDE.md` imports this file, so this is the single source of truth.

## Workflow rules

1. **Plan first.** Before writing any code or creating or updating any documentation, enter plan mode. Explore the relevant files, write down the plan, and wait for the user to approve it. Don't edit files until the plan is approved.
2. **PRD before code.** For code changes, write a PRD (product requirements document) during planning, before writing any code:
   - Ask the user questions one topic at a time (goal and users, scope and non-goals, inputs and outputs, edge cases, constraints, acceptance criteria). Don't guess missing requirements.
   - Summarize the answers as a PRD, save it as `docs/prd/<feature-kebab-case>.md`, and get the user's approval.
   - The implementation plan must follow from the approved PRD.
3. **No changes before verification.** While planning, only run read-only commands. Don't edit files, rebuild images, or start, stop or restart containers or services until the user has reviewed and approved the plan. Ask for permission again before each action that is destructive or hard to undo.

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

> These commands are provisional: `backend/` and `frontend/` aren't scaffolded yet. Update this section once they are.

### Backend (Rust, `backend/`)

Run from `backend/`. Build output goes to `/target` (`CARGO_TARGET_DIR`), not `backend/target`.

```bash
cargo build                         # debug build
cargo run -- serve                  # API on 0.0.0.0:8080 → http://localhost:8080 on the host
cargo run -- ingest /data/arxiv-metadata-oai-snapshot.json   # bulk-load the dump into Elasticsearch
cargo test                          # unit + integration tests
cargo fmt                           # format code
cargo clippy --all-targets -- -D warnings   # lint; warnings count as errors
```

- Elasticsearch URL: read it from the `ES_URL` env var (`http://elasticsearch:9200` in the sandbox). Don't hard-code it.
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
npm run test                        # if defined in package.json (e.g. Vitest)
```

- `--host 0.0.0.0` is required: without it Vite only listens inside the container and the host can't reach it.
- Add packages with `npm install <pkg>` (or `npm install -D <pkg>` for dev tools) so `package.json` and `package-lock.json` stay in sync.

### Before finishing a task

Run the checks for every part you changed, and report the results:
- Backend: `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`
- Frontend: `npm run build`, plus `npm run lint` and `npm run test` if they exist

## Documentation

For any task that creates or updates documentation (how-to guides, setup or runbook docs, workflow write-ups in `docs/`), follow the skill at
[`.claude/skills/documentation-template/SKILL.md`](.claude/skills/documentation-template/SKILL.md).

- Every doc uses four sections: **Aim / Goal**, **Plan**, **Resources**, **Scripts / Commands**.
- Start from the skeleton in [`.claude/skills/documentation-template/template.md`](.claude/skills/documentation-template/template.md).
- Reference example: [`docs/sandbox-setup.md`](docs/sandbox-setup.md).
