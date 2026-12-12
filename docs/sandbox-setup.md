# Sandbox Docker Image for Vibe Coding

How to build and run the `dev` sandbox container that Claude Code runs in for the arxiv-search monorepo (Rust backend + Vue/Vite frontend + Elasticsearch).

Supporting files:

| File | Purpose |
|------|---------|
| `compose.yml` | Defines the `dev` (sandbox) and `elasticsearch` services, mounts, ports and volumes |
| `docker/sandbox.Dockerfile` | Builds the sandbox image (Rust, Node.js, tooling, Claude Code, add a non-root user - application user) |
| `.env` | Host-specific settings: Compose reads them for substitution (e.g. `ARXIV_DATA_DIR`), and `env_file` passes them into the `dev` container (e.g. `ES_URL`). Copy from `.env.example`. |

---

## 1. Aim / Goal

Run Claude Code inside a **sandbox container** so it can only read and write files inside the container, and **cannot reach the host machine's other folders**.

The only host paths visible inside the container are the ones explicitly mounted in `compose.yml`:

| Host path | Container path | Access | Why |
|-----------|----------------|--------|-----|
| `./` (this repo) | `/workspace` | read-write | The project Claude works on. The **only** writable host folder. |
| `${ARXIV_DATA_DIR}` (arXiv dump, ~5 GB) | `/data` | **read-only** (`:ro`) | Input data. Claude can read it but cannot modify or delete it. |

Everything else (your home directory, SSH keys, other projects, cloud credentials, etc.) is not mounted, so it does not exist from the container's point of view. Additional safeguards:

- Claude runs as the non-root user `dev`, not `root`.
- Build caches, `node_modules` and Claude's login/config live in **Docker named volumes**, not on the host file system.
- Elasticsearch's port is bound to `127.0.0.1` only, so it is not exposed to your network.

> Note: anything inside `/workspace` (including `.env`) is visible to Claude. Do not keep secrets in the repo folder that Claude should not read.

---

## 2. Plan

### Step 0: Prerequisites

- Docker Desktop (or Docker Engine + Compose v2) installed and running.
- Docker Desktop VM memory: 8 GB.
  - Elasticsearch: `mem_limit: 6g`, 3 GB heap.
  - `dev`: about 1.7 GB left. If `cargo build --release` gets killed, lower ES to a 4g limit and a 2g heap, or raise the VM.
- The arXiv data dump downloaded somewhere on the host (default `~/data/arxiv`, check the `.env` file as well).

### Step 1: Write the sandbox Dockerfile

Create `docker/sandbox.Dockerfile` (full content in [Resources § 3.1](#31-dockersandboxdockerfile)). What it does, in order:

1. **Node stage**: `FROM node:24-bookworm-slim AS node` is used only as a source to copy Node.js/npm binaries from.
2. **Base image**: `FROM rust:1-bookworm` gives Rust + Cargo on Debian Bookworm (same Debian as the Node image, so the copied binaries are compatible).
3. **System tools**: `git curl jq ripgrep tmux pkg-config libssl-dev xdg-utils ca-certificates`. `tmux` keeps Claude sessions alive after you detach.
4. **Rust tooling**: `clippy` and `rustfmt`.
5. **Cargo on PATH for login shells**: `/etc/profile.d/cargo.sh` adds `/usr/local/cargo/bin` back to `PATH`. tmux starts a *login* shell, and Debian's `/etc/profile` overwrites `PATH` with a fixed value. Without this file, `cargo`, `rustc`, `cargo clippy` and `cargo fmt` are "not found" inside tmux, even though they are installed.
6. **Node.js + npm**: copied from stage 1, with `npm`/`npx` symlinks. Vue, Vite and Tailwind are *not* installed globally; they come from `frontend/package.json`.
7. **Non-root user `dev`**: owns the Cargo home and the mount points (`/target`, `/home/dev/.claude-config`, `/workspace`).
8. **Claude Code**: installed as user `dev` via the native installer into `~/.local/bin`.
9. **Environment**: `PATH`, `CARGO_TARGET_DIR=/target`, `CLAUDE_CONFIG_DIR=/home/dev/.claude-config`.
10. **Keep alive**: `CMD ["sleep", "infinity"]`, so the container stays up and you attach with `docker compose exec`.

### Step 2: Write the Compose file

Create `compose.yml` at the repo root (full content in [Resources § 3.2](#32-composeyml)). Key decisions:

- `build.context: docker` + `dockerfile: sandbox.Dockerfile`: the image is built automatically on the first `up`.
- **Bind mounts** (host → container): only `./` → `/workspace` (rw) and the data dir → `/data` (ro).
- **Named volumes** (Docker-managed, survive rebuilds):
  - `cargo-target` → `/target`, `cargo-registry` → `/usr/local/cargo/registry`: fast Rust builds, kept off the slow macOS bind mount.
  - `node-modules` → `/workspace/frontend/node_modules`: same reason, for npm.
  - `claude-config` → `/home/dev/.claude-config`: Claude login, settings and history survive container rebuilds.
  - `esdata`: Elasticsearch index data.
- **Ports**: `8080` (Rust API), `5173` (Vite dev server), `127.0.0.1:9200` (Elasticsearch, localhost only).
- `depends_on` with `condition: service_healthy`: `dev` only starts once Elasticsearch reports at least `yellow` health.

### Step 3: Create the `.env` file

Copy `.env.example` to `.env` at the repo root (see [Resources § 3.3](#33-env)):
- Set `ARXIV_DATA_DIR` to the data dump on **your** machine. If it's omitted, `~/data/arxiv` is used.
- Keep `ES_URL`. The `dev` container needs it, because `compose.yml` loads `.env` into the container with `env_file`, and Compose fails if `.env` is missing.

```dotenv
ARXIV_DATA_DIR=/absolute/path/to/your/arxiv/data
ES_URL=http://elasticsearch:9200
```

### Step 4: Build and start

```bash
docker compose up -d --build
```

### Step 5: Start Claude inside a tmux session and log in

```bash
docker compose exec dev tmux new -A -s claude-session
claude            # first run: use /login; the session is stored in the claude-config volume

# depends, I use email to login to Claude Code and get a `magic-link` to authorize, but for an organization account, SSO should be chosen instead.
```

### Step 6: Verify the sandbox

From inside the container:

```bash
whoami                 # → dev (not root)

ls /                   # no host home folders; only /workspace and /data come from the host; other folders are from the container OS instead

touch /data/x          # → "Read-only file system" (expected)

curl -s $ES_URL        # → Elasticsearch JSON banner; can check through `env | grep -i es_url`

cargo --version && node --version && claude --version
```

---

## 3. Resources

### 3.1 `docker/sandbox.Dockerfile`

```dockerfile
# Dev sandbox for the arxiv-search monorepo: Rust backend + Vue/Vite frontend.
# Stage 1 is only a source for the Node.js binaries (check nodejs.org for current LTS).
FROM node:24-bookworm-slim AS node

FROM rust:1-bookworm

RUN apt-get update && apt-get install -y --no-install-recommends \
      git curl jq ripgrep tmux pkg-config libssl-dev xdg-utils ca-certificates \
    && rm -rf /var/lib/apt/lists/*

RUN rustup component add clippy rustfmt

# Login shells (tmux starts one) reset PATH in /etc/profile; put Cargo back.
RUN echo 'export PATH="/usr/local/cargo/bin:$PATH"' > /etc/profile.d/cargo.sh

# Node.js + npm copied from the official image (same Debian base, no apt/nvm needed).
# Vue, Vite and Tailwind are NOT installed here: they live in frontend/package.json.
COPY --from=node /usr/local/bin/node /usr/local/bin/
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
    && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx \
    && node --version && npm --version

# Non-root user; give it ownership of the Cargo home and the volume mount points.
# /usr/local/cargo/registry must exist in the image so the cargo-registry volume starts out owned by dev.
RUN useradd -m -s /bin/bash dev \
    && mkdir -p /target /usr/local/cargo/registry /home/dev/.claude-config /workspace/frontend/node_modules \
    && chown -R dev:dev /target /usr/local/cargo /home/dev/.claude-config /workspace

USER dev
# Claude Code via the native installer (binary goes to ~/.local/bin, no npm needed).
# Log in interactively on first run (`claude` → /login); the session persists in CLAUDE_CONFIG_DIR.
RUN curl -fsSL https://claude.ai/install.sh | bash

ENV PATH="/home/dev/.local/bin:${PATH}" \
    CARGO_TARGET_DIR=/target \
    CLAUDE_CONFIG_DIR=/home/dev/.claude-config

WORKDIR /workspace

# Keep the container alive; you attach with `docker compose exec dev ...`
CMD ["sleep", "infinity"]
```

### 3.2 `compose.yml`

```yaml
services:
  dev:
    # build the image for vibe-coding (instruction from sandbox.Dockerfile)
    build:
      context: docker
      dockerfile: sandbox.Dockerfile      # built automatically on first `up`; use --build after edits
    container_name: arxiv-dev
    volumes:
      - ./:/workspace                                   # the ONLY writable host folder (this repo)
      - ${ARXIV_DATA_DIR:-~/data/arxiv}:/data:ro        # the 5 GB arXiv dump, read-only
      - cargo-target:/target                            # fast builds: keep target/ off the macOS bind mount
      - cargo-registry:/usr/local/cargo/registry
      - node-modules:/workspace/frontend/node_modules   # keep node_modules off the macOS bind mount
      - claude-config:/home/dev/.claude-config          # Claude Code login, settings, history: survives rebuilds
    env_file: .env                    # ES_URL and other app settings; .env is the single source of truth
    environment:
      CLAUDE_CONFIG_DIR: /home/dev/.claude-config
    ports:
      - "8080:8080"                   # Rust API: arxiv-search serve → http://localhost:8080
      - "5173:5173"                   # Vite dev server: npm run dev -- --host 0.0.0.0
    depends_on:
      elasticsearch:
        condition: service_healthy

  elasticsearch:
    image: docker.elastic.co/elasticsearch/elasticsearch:9.1.0   # bump to the current 9.x tag
    container_name: arxiv-es
    environment:
      - discovery.type=single-node
      - xpack.security.enabled=false  # local-only dev; never expose this port publicly
      # heap = 50% of mem_limit; heap dumps go to the data volume, not the repo
      - ES_JAVA_OPTS=-Xms3g -Xmx3g -XX:HeapDumpPath=/usr/share/elasticsearch/data
      - ES_LOG_STYLE=file             # server log to files in ./logs/es (not `docker logs`)
    mem_limit: 6g                     # OOM shows as OOMKilled=true in `docker inspect` (scripts/es-diagnose.sh)
    # no restart policy: a crash stays visible
    ulimits:
      memlock: { soft: -1, hard: -1 }
      nofile: { soft: 65536, hard: 65536 }
    volumes:
      - esdata:/usr/share/elasticsearch/data
      - ./logs/es:/usr/share/elasticsearch/logs  # server log, gc.log, hs_err_pid*.log; git-ignored
    ports:
      - "127.0.0.1:9200:9200"         # optional: curl ES from the Mac, bound to localhost only
    healthcheck:
      test: ["CMD-SHELL", "curl -fs http://localhost:9200/_cluster/health?wait_for_status=yellow&timeout=5s || exit 1"]
      interval: 10s
      timeout: 10s
      retries: 30

volumes:
  cargo-target: {}
  cargo-registry: {}
  node-modules: {}
  claude-config: {}
  esdata: {}
```

### 3.3 `.env`

```dotenv
# Absolute path on the HOST to the arXiv data dump; mounted read-only at /data.
# Falls back to ~/data/arxiv when unset.
ARXIV_DATA_DIR=/absolute/path/to/your/arxiv/data

# Elasticsearch URL for the backend and the scripts in scripts/ and tests/es/.
# compose.yml passes this file into the dev container (env_file: .env).
ES_URL=http://elasticsearch:9200
```

Docker Compose reads `.env` from the project root automatically, with no flag needed, and uses it in two ways:
- **Substitution:** `${ARXIV_DATA_DIR}` inside `compose.yml`.
- **Container environment:** `env_file: .env` passes every key into the `dev` container. That's how `ES_URL` reaches `scripts/es-migrate.sh`, the smoke tests and the backend.

The backend also reads `.env` itself (dotenvy), so a variable already set in the environment wins over the file. After changing `.env`, recreate the container with `docker compose up -d dev`.

---

## 4. Scripts / Commands

All commands are run **on the host**, from the repo root, unless stated otherwise.

### 4.1 Build the image and start the containers

```bash
docker compose up -d --build
```

Builds the sandbox image from `docker/sandbox.Dockerfile` (re-building only if it changed) and starts both `dev` and `elasticsearch` in the background (`-d`). Use `--build` whenever you edit the Dockerfile; without it Compose reuses the existing image.

```bash
docker compose build --no-cache dev
```

Rebuilds the sandbox image from scratch, ignoring cached layers. Useful for picking up a newer Rust/Node base image or the latest Claude Code installer.

**Rebuild after a Dockerfile change.** Run `docker compose up -d --build` on the **host**, never from inside the container. Compose rebuilds the image and recreates the `dev` container, so `docker compose down` beforehand is optional. Named volumes (Claude login, Cargo cache, `node_modules`, ES data) are kept. Recreating the container ends any tmux session and the Claude process in it. Reattach with § 4.2 and resume with `claude -c`.

Note: chain commands with `&&` (`docker compose down && docker compose up -d --build`), not `&`. A single `&` runs `down` in the background at the same time as `up`.

```bash
docker compose ps
docker compose logs -f elasticsearch
```

Shows container status (Elasticsearch should be `healthy`), and follows Elasticsearch's logs if `dev` is stuck waiting for it.

### 4.2 Start (or reattach to) a tmux session in the `dev` container

```bash
docker compose exec dev tmux new -A -s claude-session
```

Opens a tmux session named `claude-session` inside the sandbox, or reattaches if it already exists (`-A`). Use this **every time**: Claude runs inside tmux so it keeps working even after you close your terminal.

Then, inside tmux:

```bash
claude          # start a new Claude Code chat in /workspace
claude -c       # or: continue the last chat
```

The first time, run `/login` in Claude. The login is stored in the `claude-config` volume, so you won't need to log in again after a rebuild.

### 4.3 Detach from tmux (leave Claude running)

Press **`Ctrl+b`**, release, then press **`d`**.

This detaches your terminal from the session while Claude keeps running in the container. Don't type `exit` or press `Ctrl+d`: that ends the shell and the tmux session with it.

### 4.4 Reattach / list / kill tmux sessions

```bash
docker compose exec dev tmux attach -t claude-session
```

Reattaches to the running session from any terminal, so you can see Claude's progress. (`tmux new -A -s claude-session` from § 4.2 does the same and also creates the session if it's missing.)

```bash
docker compose exec dev tmux ls
```

Lists the sessions, e.g. `claude-session: 1 windows (created ...)`. Use it to check whether a session is still alive before attaching.

```bash
docker compose exec dev tmux kill-session -t claude-session
```

Ends the session for good, including any Claude process running inside it.

### 4.5 Open a plain shell (without tmux)

```bash
docker compose exec dev bash
```

Opens an interactive shell in `/workspace` as user `dev`. Fine for quick checks, but anything started here stops when you close the terminal.

### 4.6 Shut down: keep the volumes (data preserved)

```bash
docker compose down
```

Stops and removes the containers and network, but **keeps the named volumes**: Claude login/history (`claude-config`), Cargo caches, `node_modules` and the Elasticsearch index (`esdata`). Next `up` starts quickly with everything intact. Your repo files are on the host and are never affected.

### 4.7 Shut down: remove the volumes (data not preserved)

```bash
docker compose down -v
```

Stops the containers **and deletes all named volumes**. You will need to log in to Claude again, Rust and npm will rebuild from scratch, and Elasticsearch must be re-indexed. Use it for a clean slate or to free disk space. Files in the repo (`/workspace`) and the arXiv data on the host are **not** deleted.

### 4.8 Elasticsearch went down: diagnose

- PRD: [`docs/prd/es-memory-and-logging.md`](prd/es-memory-and-logging.md)
- On the **host**, from the repo root (the `dev` container has no `docker` CLI):

  ```bash
  scripts/es-diagnose.sh                # state + verdict, docker events (24h), memory, log tail
  SINCE=72h scripts/es-diagnose.sh      # wider events window
  ```

- Read the verdict:

  | ExitCode | OOMKilled | Meaning | Action |
  |---|---|---|---|
  | 137 | true | ES hit `mem_limit: 6g` | lower the load, or raise `mem_limit` and keep the heap at 50% |
  | 137 | false | killed from outside: Docker VM out of memory, or `docker kill` | stop other memory users (e.g. `cargo build --release`); raise the VM memory |
  | 143 | – | normal stop (`docker stop` / `compose down`) | none |
  | other | – | JVM crash | read `logs/es/hs_err_pid*.log` |

- The logs are in `logs/es/` (git-ignored), readable from the host and from `dev`:
  - `docker-cluster_server.json`: ES server log (`docker logs` no longer shows it, because `ES_LOG_STYLE=file`)
  - `docker-cluster.log`: the same log as plain text, easier to `grep`
  - `gc.log*`: GC pauses and heap use over time
  - `hs_err_pid*.log`: only written when the JVM crashes
- Heap dumps (`java_pid*.hprof`, about 3 GB) go to the `esdata` volume. Delete them after reading:

  ```bash
  docker exec arxiv-es sh -c 'ls -lh /usr/share/elasticsearch/data/*.hprof && rm /usr/share/elasticsearch/data/*.hprof'
  ```

- Start ES again and check it (in `dev`):

  ```bash
  docker compose up -d elasticsearch    # host
  tests/es/smoke-es-memory.sh           # dev: limit, heap, log files
  ```
