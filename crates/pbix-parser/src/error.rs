//! Top-level error types for `pbix-parser`.

use thiserror::Error;

/// Result alias for `pbix-parser` operations.
pub type Result<T> = core::result::Result<T, Error>;

/// Unified error type returned by `pbix-parser`.
#[derive(Debug, Error)]
pub enum Error {
    /// Underlying I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// Outer `.pbix` / `.pbit` ZIP container error.
    #[error("PBIX ZIP container error: {0}")]
    Zip(#[from] zip::result::ZipError),
    /// XPress9 decompression error.
    #[error("XPress9 error: {0}")]
    Xpress9(#[from] xpress9::Error),
    /// ABF archive error.
    #[error("ABF error: {0}")]
    Abf(#[from] ms_abf::Error),
    /// VertiPaq decoding error.
    #[error("VertiPaq error: {0}")]
    Vertipaq(#[from] vertipaq::Error),
    /// Semantic model or `DataMashup` error.
    #[error("model extraction error: {0}")]
    Model(#[from] pbix_model::Error),
    /// Report layout error.
    #[error("report layout error: {0}")]
    Report(#[from] pbix_report::Error),
    /// Requested table does not exist or has no decodable VertiPaq storage columns.
    #[error("table not found or has no decodable VertiPaq columns: {0}")]
    TableNotFound(String),
    /// Requested column does not exist in the target VertiPaq table.
    #[error("column '{column}' not found in table '{table}'")]
    ColumnNotFound {
        /// Target table name.
        table: String,
        /// Missing column name.
        column: String,
    },
    /// Outer ZIP archive entry exceeded the configured maximum uncompressed size.
    #[error("ZIP entry '{name}' exceeded limit of {limit} bytes")]
    EntryTooLarge {
        /// Archive member path.
        name: String,
        /// Configured byte ceiling.
        limit: u64,
    },
    /// Arrow or Parquet conversion/serialization error.
    #[cfg(feature = "arrow")]
    #[error("Arrow/Parquet export error: {0}")]
    Arrow(String),
}
