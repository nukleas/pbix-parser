//! Error types for semantic model, SQLite, and `DataMashup` parsing.

use thiserror::Error;

/// Result alias for `pbix-model` operations.
pub type Result<T> = core::result::Result<T, Error>;

/// Errors returned while extracting Power BI semantic model metadata or M queries.
#[derive(Debug, Error)]
pub enum Error {
    /// Underlying I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// Embedded ZIP archive error (e.g., `DataMashup` OPC package).
    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),
    /// JSON parsing error (e.g., `DataModelSchema` or `model.bim`).
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
    /// Invalid SQLite 3 database format in `metadata.sqlitedb`.
    #[error("invalid SQLite database: {0}")]
    InvalidSqlite(String),
    /// Malformed `DataMashup` MS-QDEFF binary package.
    #[error("invalid DataMashup package: {0}")]
    InvalidMashup(String),
}
