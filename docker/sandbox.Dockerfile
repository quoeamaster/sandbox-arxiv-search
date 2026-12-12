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
