//! Client construction and the shared error type.

use std::time::Duration;

use elasticsearch::Elasticsearch;
use elasticsearch::http::Url;
use elasticsearch::http::transport::{SingleNodeConnectionPool, TransportBuilder};

/// The backend reads and writes through this alias only, never a versioned index.
pub const ALIAS: &str = "arxiv";

#[derive(Debug, thiserror::Error)]
pub enum EsError {
    #[error(transparent)]
    Client(#[from] elasticsearch::Error),
    #[error("cannot build the Elasticsearch transport: {0}")]
    Build(#[from] elasticsearch::http::transport::BuildError),
    #[error("Elasticsearch did not answer within {0:?}")]
    Timeout(Duration),
}

/// Build the shared client. Cheap to clone (the transport is reference-counted).
pub fn build_client(url: &Url) -> Result<Elasticsearch, EsError> {
    let pool = SingleNodeConnectionPool::new(url.clone());
    let transport = TransportBuilder::new(pool).disable_proxy().build()?;
    Ok(Elasticsearch::new(transport))
}
