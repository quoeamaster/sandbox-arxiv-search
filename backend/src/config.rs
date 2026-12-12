//! Configuration: CLI flag > process env var > `.env` file > built-in default.
//!
//! The `.env` file is read into a map and never written into the process
//! environment, so resolution is a pure function of (CLI values, env lookup).

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use axum::http::HeaderValue;
use elasticsearch::http::Url;
use tracing_subscriber::EnvFilter;

use crate::cli::GlobalArgs;

pub const ENV_ES_URL: &str = "ES_URL";
pub const ENV_LOG_LEVEL: &str = "RUST_LOG";
pub const ENV_BIND_ADDR: &str = "BIND_ADDR";
pub const ENV_CORS_ORIGINS: &str = "CORS_ORIGINS";

pub const DEFAULT_LOG_LEVEL: &str = "info";
pub const DEFAULT_BIND_ADDR: &str = "0.0.0.0:8080";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("ES_URL is not set: pass --es-url, set ES_URL, or add it to .env")]
    MissingEsUrl,
    #[error("invalid ES_URL `{value}`: {reason}")]
    InvalidEsUrl { value: String, reason: String },
    #[error("invalid log level `{value}`: {reason}")]
    InvalidLogLevel { value: String, reason: String },
    #[error("invalid bind address `{value}`: {reason}")]
    InvalidBindAddr { value: String, reason: String },
    #[error("invalid CORS_ORIGINS entry `{value}`: {reason}")]
    InvalidCorsOrigin { value: String, reason: String },
    #[error("cannot load env file {path}: {reason}")]
    EnvFile { path: PathBuf, reason: String },
}

/// Looks up one variable in the process environment (injectable for tests).
type ProcessLookup = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Env lookup in two layers: the process environment first, then the `.env` file.
pub struct EnvLayers {
    process: ProcessLookup,
    file: HashMap<String, String>,
}

impl EnvLayers {
    /// Real process env plus `env_file` (if given) or the `.env` found by searching
    /// from the current directory upwards (if any).
    pub fn load(env_file: Option<&Path>) -> Result<Self, ConfigError> {
        let file = match env_file {
            Some(path) => read_env_file(path)?,
            None => match dotenvy::dotenv_iter() {
                Ok(iter) => collect(iter, Path::new(".env"))?,
                Err(e) if is_not_found(&e) => HashMap::new(),
                Err(e) => {
                    return Err(ConfigError::EnvFile {
                        path: PathBuf::from(".env"),
                        reason: e.to_string(),
                    });
                }
            },
        };
        Ok(Self::new(|key| std::env::var(key).ok(), file))
    }

    /// Build from explicit layers (used by tests).
    pub fn new(
        process: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
        file: HashMap<String, String>,
    ) -> Self {
        Self {
            process: Box::new(process),
            file,
        }
    }

    /// Process env wins over the `.env` file. Empty values count as unset.
    pub fn get(&self, key: &str) -> Option<String> {
        (self.process)(key)
            .filter(|v| !v.is_empty())
            .or_else(|| self.file.get(key).filter(|v| !v.is_empty()).cloned())
    }
}

fn read_env_file(path: &Path) -> Result<HashMap<String, String>, ConfigError> {
    let iter = dotenvy::from_path_iter(path).map_err(|e| ConfigError::EnvFile {
        path: path.to_path_buf(),
        reason: e.to_string(),
    })?;
    collect(iter, path)
}

fn collect(
    iter: impl Iterator<Item = dotenvy::Result<(String, String)>>,
    path: &Path,
) -> Result<HashMap<String, String>, ConfigError> {
    iter.collect::<Result<_, _>>()
        .map_err(|e| ConfigError::EnvFile {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })
}

fn is_not_found(e: &dotenvy::Error) -> bool {
    matches!(e, dotenvy::Error::Io(io) if io.kind() == ErrorKind::NotFound)
}

/// CLI value if given, otherwise the env layers.
fn pick(cli: Option<&str>, env: &EnvLayers, key: &str) -> Option<String> {
    cli.filter(|v| !v.is_empty())
        .map(str::to_owned)
        .or_else(|| env.get(key))
}

/// Settings every subcommand needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub es_url: Url,
    pub log_level: String,
}

pub fn resolve(args: &GlobalArgs, env: &EnvLayers) -> Result<Config, ConfigError> {
    let es_url = pick(args.es_url.as_deref(), env, ENV_ES_URL).ok_or(ConfigError::MissingEsUrl)?;
    let es_url = parse_es_url(&es_url)?;

    let log_level = pick(args.log_level.as_deref(), env, ENV_LOG_LEVEL)
        .unwrap_or_else(|| DEFAULT_LOG_LEVEL.to_owned());
    EnvFilter::try_new(&log_level).map_err(|e| ConfigError::InvalidLogLevel {
        value: log_level.clone(),
        reason: e.to_string(),
    })?;

    Ok(Config { es_url, log_level })
}

pub fn resolve_bind(cli: Option<&str>, env: &EnvLayers) -> Result<SocketAddr, ConfigError> {
    let value = pick(cli, env, ENV_BIND_ADDR).unwrap_or_else(|| DEFAULT_BIND_ADDR.to_owned());
    value
        .parse()
        .map_err(|e: std::net::AddrParseError| ConfigError::InvalidBindAddr {
            value: value.clone(),
            reason: e.to_string(),
        })
}

/// `CORS_ORIGINS` from the env layers (hub Q17). Empty list = no CORS layer.
pub fn resolve_cors(env: &EnvLayers) -> Result<Vec<HeaderValue>, ConfigError> {
    parse_cors_origins(env.get(ENV_CORS_ORIGINS).as_deref())
}

/// Comma-separated `http(s)://host[:port]` origins; whitespace and empty entries are ignored.
pub fn parse_cors_origins(raw: Option<&str>) -> Result<Vec<HeaderValue>, ConfigError> {
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    raw.split(',')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(parse_cors_origin)
        .collect()
}

fn parse_cors_origin(value: &str) -> Result<HeaderValue, ConfigError> {
    let invalid = |reason: &str| ConfigError::InvalidCorsOrigin {
        value: value.to_owned(),
        reason: reason.to_owned(),
    };
    let url = Url::parse(value).map_err(|e| invalid(&e.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid("scheme must be http or https"));
    }
    if url.host_str().is_none() {
        return Err(invalid("missing host"));
    }
    // An origin is scheme://host[:port] only: `Url` normalises "http://a" to path "/".
    let bare = url.path() == "/" && url.query().is_none() && url.fragment().is_none();
    if !bare || value.trim_end_matches('/') != value {
        return Err(invalid("an origin has no path, query or trailing slash"));
    }
    HeaderValue::from_str(value).map_err(|e| invalid(&e.to_string()))
}

fn parse_es_url(value: &str) -> Result<Url, ConfigError> {
    let invalid = |reason: String| ConfigError::InvalidEsUrl {
        value: value.to_owned(),
        reason,
    };
    let url = Url::parse(value).map_err(|e| invalid(e.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid(format!(
            "scheme must be http or https, got `{}`",
            url.scheme()
        )));
    }
    if url.host_str().is_none() {
        return Err(invalid("missing host".to_owned()));
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn layers(process: &[(&str, &str)], file: &[(&str, &str)]) -> EnvLayers {
        let process = map(process);
        EnvLayers::new(move |k| process.get(k).cloned(), map(file))
    }

    fn args(es_url: Option<&str>, log_level: Option<&str>) -> GlobalArgs {
        GlobalArgs {
            es_url: es_url.map(str::to_owned),
            log_level: log_level.map(str::to_owned),
            env_file: None,
        }
    }

    // U1: precedence CLI > env > .env > default
    #[test]
    fn cli_beats_env_beats_file_beats_default() {
        let env = layers(
            &[
                ("ES_URL", "http://env:9200"),
                ("RUST_LOG", "warn"),
                ("BIND_ADDR", "127.0.0.1:1"),
            ],
            &[
                ("ES_URL", "http://file:9200"),
                ("RUST_LOG", "error"),
                ("BIND_ADDR", "127.0.0.1:2"),
            ],
        );
        let c = resolve(&args(Some("http://cli:9200"), Some("debug")), &env).unwrap();
        assert_eq!(c.es_url.as_str(), "http://cli:9200/");
        assert_eq!(c.log_level, "debug");
        assert_eq!(resolve_bind(Some("127.0.0.1:3"), &env).unwrap().port(), 3);

        let c = resolve(&args(None, None), &env).unwrap();
        assert_eq!(c.es_url.as_str(), "http://env:9200/");
        assert_eq!(c.log_level, "warn");
        assert_eq!(resolve_bind(None, &env).unwrap().port(), 1);

        let file_only = layers(
            &[],
            &[
                ("ES_URL", "http://file:9200"),
                ("RUST_LOG", "error"),
                ("BIND_ADDR", "127.0.0.1:2"),
            ],
        );
        let c = resolve(&args(None, None), &file_only).unwrap();
        assert_eq!(c.es_url.as_str(), "http://file:9200/");
        assert_eq!(c.log_level, "error");
        assert_eq!(resolve_bind(None, &file_only).unwrap().port(), 2);

        let defaults = layers(&[("ES_URL", "http://env:9200")], &[]);
        let c = resolve(&args(None, None), &defaults).unwrap();
        assert_eq!(c.log_level, DEFAULT_LOG_LEVEL);
        assert_eq!(
            resolve_bind(None, &defaults).unwrap(),
            DEFAULT_BIND_ADDR.parse::<SocketAddr>().unwrap()
        );
    }

    #[test]
    fn empty_values_count_as_unset() {
        let env = layers(&[("ES_URL", "")], &[("ES_URL", "http://file:9200")]);
        let c = resolve(&args(Some(""), None), &env).unwrap();
        assert_eq!(c.es_url.as_str(), "http://file:9200/");
    }

    // U2: ES_URL missing or invalid
    #[test]
    fn missing_es_url_has_exact_message() {
        let err = resolve(&args(None, None), &layers(&[], &[])).unwrap_err();
        assert_eq!(err, ConfigError::MissingEsUrl);
        assert_eq!(
            err.to_string(),
            "ES_URL is not set: pass --es-url, set ES_URL, or add it to .env"
        );
    }

    #[test]
    fn invalid_es_url_is_rejected_with_value() {
        for bad in ["not a url", "ftp://es:9200", "elasticsearch:9200"] {
            let err = resolve(&args(Some(bad), None), &layers(&[], &[])).unwrap_err();
            assert!(
                matches!(err, ConfigError::InvalidEsUrl { .. }),
                "{bad}: {err}"
            );
            assert!(err.to_string().contains(bad), "{err}");
        }
    }

    // U3: invalid log level and bind address
    #[test]
    fn invalid_log_level_is_rejected() {
        let err = resolve(
            &args(Some("http://es:9200"), Some("info,[[[")),
            &layers(&[], &[]),
        )
        .unwrap_err();
        assert!(matches!(err, ConfigError::InvalidLogLevel { .. }), "{err}");
    }

    #[test]
    fn invalid_bind_is_rejected() {
        let err = resolve_bind(Some("localhost"), &layers(&[], &[])).unwrap_err();
        assert!(
            matches!(err, ConfigError::InvalidBindAddr { ref value, .. } if value == "localhost")
        );
    }

    // U6 (sub-PRD #4): CORS_ORIGINS parsing
    #[test]
    fn cors_unset_or_empty_gives_no_origins() {
        assert!(parse_cors_origins(None).unwrap().is_empty());
        assert!(parse_cors_origins(Some("")).unwrap().is_empty());
        assert!(parse_cors_origins(Some(" , ")).unwrap().is_empty());
        assert!(resolve_cors(&layers(&[], &[])).unwrap().is_empty());
    }

    #[test]
    fn cors_one_and_several_origins_with_whitespace() {
        let one = parse_cors_origins(Some("http://localhost:5173")).unwrap();
        assert_eq!(one, vec![HeaderValue::from_static("http://localhost:5173")]);

        let env = layers(
            &[],
            &[(
                "CORS_ORIGINS",
                " http://localhost:5173 ,https://example.org,, ",
            )],
        );
        let many = resolve_cors(&env).unwrap();
        assert_eq!(
            many,
            vec![
                HeaderValue::from_static("http://localhost:5173"),
                HeaderValue::from_static("https://example.org"),
            ]
        );
    }

    #[test]
    fn cors_invalid_origins_are_rejected() {
        for bad in [
            "localhost:5173",
            "ftp://host",
            "http://host/path",
            "http://host/",
            "http://host?x=1",
            "not a url",
        ] {
            let err = parse_cors_origins(Some(bad)).unwrap_err();
            assert!(
                matches!(err, ConfigError::InvalidCorsOrigin { ref value, .. } if value == bad),
                "{bad}: {err}"
            );
        }
    }

    // U4: env file handling
    #[test]
    fn missing_env_file_is_an_error() {
        let err = EnvLayers::load(Some(Path::new("/nonexistent/arxiv.env")))
            .err()
            .unwrap();
        assert!(matches!(err, ConfigError::EnvFile { .. }), "{err}");
        assert!(err.to_string().contains("/nonexistent/arxiv.env"));
    }

    #[test]
    fn env_file_values_are_loaded() {
        let path =
            std::env::temp_dir().join(format!("arxiv-search-test-{}.env", std::process::id()));
        std::fs::write(&path, "ARXIV_TEST_ONLY_KEY=from-file\n").unwrap();
        let env = EnvLayers::load(Some(&path));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            env.unwrap().get("ARXIV_TEST_ONLY_KEY").as_deref(),
            Some("from-file")
        );
    }

    #[test]
    fn no_dotenv_found_is_not_an_error() {
        let not_found = dotenvy::Error::Io(std::io::Error::from(ErrorKind::NotFound));
        assert!(is_not_found(&not_found));
        let denied = dotenvy::Error::Io(std::io::Error::from(ErrorKind::PermissionDenied));
        assert!(!is_not_found(&denied));
    }
}
