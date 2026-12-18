
## before re-org | re-write, agentic file(s)

```bash
% tree .claude 

AGENTS.md
CLAUDE.md

compose.yml
docker
├── README.md
└── sandbox.Dockerfile

resources
└── es-migrations
    ├── 0001_create_arxiv-v1.json
    ├── 0002_create_arxiv-v2.json
    ├── 0003_swap-alias_arxiv-v2.json
    └── 0004_delete_arxiv-v1.json

docs
└── sandbox-setup.md

.claude
├── settings.json
└── skills
    ├── build-item
    │   └── SKILL.md
    ├── documentation-template
    │   ├── SKILL.md
    │   └── template.md
    ├── plan-retrofit
    │   └── SKILL.md
    └── project-kickoff
        ├── SKILL.md
        └── templates
            ├── claude-md-template.md
            └── plan-template.md

7 directories, 8 files
```

PRD(s) would be re-writen; hence can ignore. The important files include the AGENTS.md and corresponding skill file(s). That is the same for the docker related file(s) <- builds the sandbox image for vibe coding.

---

## AGENTS.md

points for re-creation

[workflow rules]
- plan mode first, no code creation or edit happens before a plan and a corresponding PRD is approved.
- interactive discussion on the planning for feature completness instead of adding missing features around the main objectives. reference the `project-kickoff` skill
- docs/prd/backend/overview.md stores the main objectives of the backend system. sub prd could be available for specific objective details
- docs/prd/frontend/overview.md stores the main objectives of the frontend system. sub prd could be available for specific objective details
- per PRD (typically sub prd) would have a `test plan` section (add a template for reference) which includes
    - unit test(s)
    - (at the very best) which acceptance criteria each test covers
    - (optional) integration tests (would have this written after all features are ready instead)
- in case a sub prd is created or edited, should make sure the parent prd (e.g. docs/prd/backend/overview.md OR docs/prd/frontend/overview.md) should be updated if necessary.
- code generation must match what the approved prd | sub-prd has written
- code change MUST be associated with its related unit test(s) which could be a new one or updating existing test on code behavior change.

--- 

[git]
- all git operations must be done manually; which means no LLM involvement
- instead LLM can suggest the corresponding git commands BUT no action
- Read-only git commands (`git status`, `git diff`, `git log`) are fine.

--- 

[Build, test and run]

All commands run **inside the `dev` sandbox container**.

{ Backend }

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
- **API endpoints** (`serve`): `GET /api/health`, `GET /api/v1/search` (`q`, `operator` = `and` (default) \| `or`, `category`, `from`, `to`, `author`, `license`, `sort`, `page`, `size`) and `GET /api/v1/papers/{id}`. `CORS_ORIGINS` (comma-separated, in `.env`) enables CORS; unset = off. 

{ frontend }

Run from `frontend/`. Tailwind runs as part of Vite's build, so there's no separate Tailwind command.

```bash
npm install                         # install dependencies (into the node-modules volume)
npm run dev -- --host 0.0.0.0       # dev server → http://localhost:5173 on the host
npm run build                       # production build into frontend/dist
npm run preview -- --host 0.0.0.0   # serve the production build locally
npm run lint                        # if defined in package.json
npm run test                        # unit tests (Vitest), required
```

- (optional for now) Unit tests run by `vitest`.
- `--host 0.0.0.0` is required: without it Vite only listens inside the container and the host can't reach it.
- Add packages with `npm install <pkg>` (or `npm install -D <pkg>` for dev tools) so `package.json` and `package-lock.json` stay in sync.

---

[ elasticsearch schema ]
- maintain the updates in a migration approach
- doesn't need to be fancy, updates are just `curl` commands accessing elasticsearch's rest api endpoints.
- the migration script's name suggested as `resources/es-migrations/{sequence-number}_{aim}.json`. sample filename(s):
    - 0001_create_arxiv-v1.json, 
    - 0002_create_arxiv-v2.json, 
    - 0003_swap-alias_arxiv-v2.json

---

[ documentation ]

For any task that creates or updates documentation (how-to guides, setup or runbook docs, workflow write-ups in `docs/`), follow the skill at
[`.claude/skills/documentation-template/SKILL.md`](.claude/skills/documentation-template/SKILL.md).

- Every doc uses four sections: **Aim / Goal**, **Plan**, **Resources**, **Scripts / Commands**.
- Start from the skeleton in [`.claude/skills/documentation-template/template.md`](.claude/skills/documentation-template/template.md).
- Reference example: [`docs/sandbox-setup.md`](docs/sandbox-setup.md).
- **Action points only**, going forward: new docs, and any section you add or update, are bullets, steps, tables and commands. In Resources, link to the real files and quote only the key lines.
- **`docs/thoughts-*.md` are the user's own notes:** never edit, trim or convert them.

--- 

## docker related files

Keep the 
- compose.yml, 
- docker/*

---

## resources (elasticsearch schema migrations)

Keep the
- resources/es-migration/*

---

## SKILL.md(s)

There are several skills inside .claude; ordered by logical sequnce as well as importance
- project-kickoff (has template)
- build-item 
- documentation-template (has template)
- `remove` plan-retrofit (should not be an issue if re-write is in progress)

### project-kickoff

|  |  |
| -------- | -------- |
| aim | Start a brand-new project by interviewing the user, then writing a PRD and a PR-sized item plan.<br/> Use when the user says "new project", "kickoff", or "let's start a project". |

in general, this skill creates a docs/plan.md with item(s) for vibe coding. Each item is treated as a PR (hence size should be managable).

The `build-item` skill should be able to pick up docs\plan.md 1 by 1.

templates are under the skill folder `/templates/*.md`
- prd-template.md : a filler for the PRD formation
- plan-template.md : a filler for the PR item's details

### build-item

the skill helps to build feature as a small PR sized operation. It reads docs/prd/backend/overview.md OR docs/prd/frontend/overview.md depending if the prd is for backend or frontend

# documentation-template

typically a skill to write documentation based on filling the template.

