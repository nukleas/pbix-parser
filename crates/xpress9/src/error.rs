//! Error types for XPress9 framing and decompression.

use core::fmt;

/// Result alias for `xpress9` operations.
pub type Result<T> = core::result::Result<T, Error>;

/// Errors returned while parsing PBIX XPress9 framing or decompressing chunks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Input ended before the expected structure was complete.
    UnexpectedEof,
    /// The PBIX `DataModel` header did not match a known XPress9 signature.
    InvalidSignature,
    /// A chunk header or block header is malformed.
    InvalidChunkHeader,
    /// A Huffman decoding table is invalid or oversubscribed.
    InvalidHuffmanTable,
    /// An LZ77 backreference points before the start of the output window.
    InvalidBackreference {
        /// Requested backward distance.
        distance: usize,
        /// Available bytes in the output buffer.
        available: usize,
    },
    /// Decompressed output exceeded the declared or configured maximum size.
    OutputLimitExceeded {
        /// Maximum permitted bytes.
        limit: usize,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof => write!(f, "unexpected end of XPress9 input"),
            Self::InvalidSignature => write!(f, "invalid PBIX XPress9 stream signature"),
            Self::InvalidChunkHeader => write!(f, "malformed XPress9 chunk header"),
            Self::InvalidHuffmanTable => write!(f, "invalid XPress9 Huffman table"),
            Self::InvalidBackreference {
                distance,
                available,
            } => write!(
                f,
                "LZ77 backreference distance {distance} exceeds available output {available}"
            ),
            Self::OutputLimitExceeded { limit } => {
                write!(f, "decompressed output exceeded limit of {limit} bytes")
            }
        }
    }
}

impl core::error::Error for Error {}
