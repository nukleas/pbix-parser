//! Pure-Rust XPress9 decompressor and Power BI `DataModel` chunk framing.
//!
//! This crate has zero dependencies, forbids `unsafe` code, and supports
//! `#![no_std]` with `alloc`.
//!
//! # Examples
//!
//! ```
//! use xpress9::framing::UNCOMPRESSED_SIGNATURE;
//! use xpress9::{Decoder, FramingHeader, FramingMode};
//!
//! // Uncompressed ABF streams carry the UTF-16LE MS-XLDM signature and pass straight through.
//! let mut raw_stream = vec![0xFFu8, 0xFEu8];
//! for u in UNCOMPRESSED_SIGNATURE.encode_utf16() {
//!     raw_stream.extend_from_slice(&u.to_le_bytes());
//! }
//! let header = FramingHeader::parse(&raw_stream)?;
//! assert_eq!(header.mode, FramingMode::Uncompressed);
//!
//! let decoder = Decoder::new().with_max_output_bytes(1024);
//! let decoded = decoder.decompress_datamodel(&raw_stream)?;
//! assert_eq!(decoded, raw_stream);
//! # Ok::<(), xpress9::Error>(())
//! ```

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub mod bitstream;
pub mod crc32;
pub mod decoder;
pub mod error;
pub mod framing;
pub mod huffman;

pub use decoder::{BlockHeader, Decoder, Session, XPRESS9_MAGIC};
pub use error::{Error, Result};
pub use framing::{FramingHeader, FramingMode};
