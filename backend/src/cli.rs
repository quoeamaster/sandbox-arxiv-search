//! Command-line interface (clap). clap only parses the command line; env vars and
//! `.env` are layered on top in [`crate::config`], so precedence is testable
//! without touching the real process environment.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(
    name = "arxiv-search",
    version,
    about = "Self-hosted arXiv search: REST API server and Elasticsearch tooling"
)]
pub struct Cli {
    #[command(flatten)]
    pub global: GlobalArgs,

    #[command(subcommand)]
    pub command: Command,
}

/// Options shared by every subcommand. Precedence: flag > env var > `.env` > default.
#[derive(Debug, Default, Clone, Args)]
pub struct GlobalArgs {
    /// Elasticsearch URL [env: ES_URL] (required)
    #[arg(long, global = true, value_name = "URL")]
    pub es_url: Option<String>,

    /// Log filter, e.g. `info` or `arxiv_search=debug` [env: RUST_LOG] [default: info]
    #[arg(long, global = true, value_name = "FILTER")]
    pub log_level: Option<String>,

    /// Load this env file instead of searching for `.env` from the current directory upwards
    #[arg(long, global = true, value_name = "PATH")]
    pub env_file: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Run the REST API server
    Serve(ServeArgs),
    /// Bulk-ingest an arXiv NDJSON dump into Elasticsearch (not implemented yet: sub-PRD #2)
    Ingest(IngestArgs),
}

#[derive(Debug, Clone, Args)]
pub struct ServeArgs {
    /// Address to listen on [env: BIND_ADDR] [default: 0.0.0.0:8080]
    #[arg(long, value_name = "ADDR")]
    pub bind: Option<String>,
}

#[derive(Debug, Clone, Args)]
pub struct IngestArgs {
    /// Path to the NDJSON dump, e.g. /data/arxiv-metadata-oai-snapshot.json
    pub file: PathBuf,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_options_are_accepted_before_and_after_the_subcommand() {
        let before =
            Cli::try_parse_from(["arxiv-search", "--es-url", "http://a:9200", "serve"]).unwrap();
        let after =
            Cli::try_parse_from(["arxiv-search", "serve", "--es-url", "http://a:9200"]).unwrap();
        assert_eq!(before.global.es_url.as_deref(), Some("http://a:9200"));
        assert_eq!(after.global.es_url.as_deref(), Some("http://a:9200"));

        let ingest = Cli::try_parse_from([
            "arxiv-search",
            "ingest",
            "/tmp/x.json",
            "--log-level",
            "debug",
            "--env-file",
            "/tmp/e",
        ])
        .unwrap();
        assert_eq!(ingest.global.log_level.as_deref(), Some("debug"));
        assert_eq!(ingest.global.env_file, Some(PathBuf::from("/tmp/e")));
        assert!(
            matches!(ingest.command, Command::Ingest(ref a) if a.file == std::path::Path::new("/tmp/x.json"))
        );
    }

    #[test]
    fn serve_bind_is_parsed() {
        let cli =
            Cli::try_parse_from(["arxiv-search", "serve", "--bind", "127.0.0.1:9000"]).unwrap();
        assert!(
            matches!(cli.command, Command::Serve(ref a) if a.bind.as_deref() == Some("127.0.0.1:9000"))
        );
    }

    #[test]
    fn missing_subcommand_is_a_usage_error() {
        assert!(Cli::try_parse_from(["arxiv-search"]).is_err());
    }
}
