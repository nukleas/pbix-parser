//! Error types for Power BI report layout parsing.

use thiserror::Error;

/// Result alias for `pbix-report` operations.
pub type Result<T> = core::result::Result<T, Error>;

/// Errors returned while parsing legacy `Report/Layout` or PBIR reports.
#[derive(Debug, Error)]
pub enum Error {
    /// Invalid UTF-16LE or UTF-8 text encoding.
    #[error("invalid report text encoding: {0}")]
    InvalidEncoding(String),
    /// Malformed JSON inside `Report/Layout` or a PBIR file.
    #[error("report JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
}
