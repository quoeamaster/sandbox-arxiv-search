//! Shared helpers for tests that need the real Elasticsearch from `ES_URL`.

#![allow(dead_code)]
// `tests/common.rs` would be built as its own test crate, so this one stays `mod.rs`.
#![allow(clippy::mod_module_files)]

use arxiv_search::cli::GlobalArgs;
use arxiv_search::config::{self, EnvLayers};
use elasticsearch::Elasticsearch;
use elasticsearch::http::Url;

/// `ES_URL` resolved exactly like the binary does (env var, then `.env`).
/// Fails loudly instead of silently skipping when ES isn't configured.
pub fn es_url() -> Url {
    let env = EnvLayers::load(None).expect("cannot load .env");
    config::resolve(&GlobalArgs::default(), &env)
        .unwrap_or_else(|e| panic!("integration tests need a real Elasticsearch: {e}"))
        .es_url
}

pub fn es_client() -> Elasticsearch {
    arxiv_search::es::build_client(&es_url()).expect("cannot build ES client")
}
