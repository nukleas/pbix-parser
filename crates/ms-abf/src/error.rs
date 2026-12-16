//! Error types for MS-XLDM ABF archive parsing.

use thiserror::Error;

/// Result alias for `ms-abf` operations.
pub type Result<T> = core::result::Result<T, Error>;

/// Errors returned while reading an ABF archive.
#[derive(Debug, Error)]
pub enum Error {
    /// Underlying I/O error.
    #[error("I/O error while reading ABF archive: {0}")]
    Io(#[from] std::io::Error),
    /// Archive ended unexpectedly before a header or virtual file could be read.
    #[error("unexpected end of ABF stream")]
    UnexpectedEof,
    /// The ABF signature or header layout is invalid.
    #[error("invalid ABF header: {0}")]
    InvalidHeader(String),
    /// The `BackupLog` XML metadata could not be parsed.
    #[error("invalid ABF BackupLog XML: {0}")]
    InvalidBackupLog(String),
    /// Requested virtual file does not exist in the archive.
    #[error("virtual file not found in ABF archive: {0}")]
    FileNotFound(String),
}
