# arxiv-search

A self-hosted search engine for arXiv papers: full-text search over titles, abstracts and authors from the arXiv metadata dump, served by a Rust API with a Vue frontend.

It is also a **vibe coding playground**: the whole project is built with Claude Code running inside a sandboxed Docker container. Claude can only reach this repo and a read-only copy of the data, never the rest of the host machine. See [docs/sandbox-setup.md](docs/sandbox-setup.md).

> **Status:** early stage. The development environment is ready; the features below are planned.

## Features (planned)

- **Full-text search**: search titles and abstracts with relevance ranking (Elasticsearch BM25).
- **Filters & facets**: filter by category, author and publication date range, with facet counts.
- **Bulk ingest CLI**: a Rust command that streams the Kaggle JSON dump into Elasticsearch with the bulk API.
- **Paper detail + links**: abstract, authors and versions, with links to the arXiv abstract page and PDF.

## Architecture

```
 arXiv metadata dump (Kaggle, ~5 GB JSON lines)
        │  read-only at /data
        ▼
 ┌────────────────────────┐   bulk index    ┌─────────────────────┐
 │ Rust: arxiv-search     │ ──────────────▶ │ Elasticsearch 9     │
 │  • ingest (CLI)        │                 │  alias: arxiv       │
 │  • serve  (API :8080)  │ ◀────────────── │  (:9200, localhost) │
 └────────────────────────┘   search query  └─────────────────────┘
        ▲  JSON / HTTP
        │
 ┌────────────────────────┐
 │ Vue + Vite + Tailwind  │  dev server :5173
 │  frontend/             │
 └────────────────────────┘
```

The Elasticsearch schema is managed as numbered migrations in `resources/es-migrations/`. The backend only uses the alias `arxiv`, which currently points to `arxiv-v1`. See [docs/es-migrations.md](docs/es-migrations.md).

### Tech stack

| Layer | Technology |
|-------|------------|
| Backend API + ingest CLI | Rust (stable toolchain, `clippy`, `rustfmt`) |
| Search engine | Elasticsearch 9.x (single node, security disabled for local dev) |
| Frontend | Vue, Vite, Tailwind CSS, on Node.js 24 |
| Data | [arXiv Dataset on Kaggle](https://www.kaggle.com/datasets/Cornell-University/arxiv): `arxiv-metadata-oai-snapshot.json` |
| Dev environment | Docker Compose: `dev` sandbox container + `elasticsearch`, Claude Code in tmux |

## Quick start

Requires Docker (Compose v2), about 6 GB of free RAM for Docker, and the Kaggle arXiv dump downloaded on your machine.

```bash
# 1. Point Compose at the data dump on your machine
cp .env.example .env          # then edit ARXIV_DATA_DIR

# 2. Build the sandbox image and start the dev + Elasticsearch containers
docker compose up -d --build

# 3. Open a tmux session in the sandbox and start Claude Code
docker compose exec dev tmux new -A -s claude-session
claude                        # first run: /login
```

Detach from tmux with **Ctrl+b**, then **d**. Shut down with `docker compose down` (keeps volumes).
Full guide, including how the sandbox isolates the host: [docs/sandbox-setup.md](docs/sandbox-setup.md).

Working with AI agents in this repo: rules are in [AGENTS.md](AGENTS.md).
