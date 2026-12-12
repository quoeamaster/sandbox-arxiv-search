//! `arxiv-search` library: everything except the process entry point lives here,
//! so unit and integration tests can use it directly.

pub mod api;
pub mod cli;
pub mod commands;
pub mod config;
pub mod es;
pub mod ingest;
pub mod logging;
