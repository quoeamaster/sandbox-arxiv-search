//! `tracing` setup: human-readable logs on stderr, filtered by `--log-level` / `RUST_LOG`.

use std::io::IsTerminal;

use tracing_subscriber::EnvFilter;

/// Install the global subscriber. `filter` was already validated by [`crate::config::resolve`].
/// Calling it twice (e.g. from tests) is a no-op.
pub fn init(filter: &str) {
    let filter = EnvFilter::try_new(filter).unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        // Colors only on a terminal: no escape codes in log files or captured test output.
        .with_ansi(std::io::stderr().is_terminal())
        .try_init();
}
