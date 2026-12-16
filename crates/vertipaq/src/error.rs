//! Error types for VertiPaq columnar decoding.

use thiserror::Error;

/// Result alias for `vertipaq` operations.
pub type Result<T> = core::result::Result<T, Error>;

/// Errors returned while decoding VertiPaq segments or dictionaries.
#[derive(Debug, Error)]
pub enum Error {
    /// Error from the underlying ABF archive.
    #[error("ABF archive error: {0}")]
    Abf(#[from] ms_abf::Error),
    /// Binary segment or dictionary ended unexpectedly.
    #[error("unexpected end of VertiPaq stream")]
    UnexpectedEof,
    /// Invalid or unsupported metadata/segment format.
    #[error("malformed VertiPaq structure: {0}")]
    Malformed(String),
}
