//! Pure-Rust VertiPaq columnar storage decoder.
//!
//! Decodes `.idfmeta`, `.idf` (hybrid RLE + bit-packed vectors), hash-encoded
//! `.dictionary` files (including Huffman-compressed strings), and value-encoded
//! numeric columns into strongly typed columnar buffers.
//!
//! # Examples
//!
//! ```
//! use vertipaq::Dictionary;
//!
//! // Parse a 2-element 32-bit integer dictionary (`xm_type_long`).
//! let mut bytes = Vec::new();
//! bytes.extend_from_slice(&0i32.to_le_bytes());
//! bytes.extend_from_slice(&[0u8; 24]); // HashInfo
//! bytes.extend_from_slice(&2u64.to_le_bytes());
//! bytes.extend_from_slice(&4u32.to_le_bytes());
//! bytes.extend_from_slice(&10i32.to_le_bytes());
//! bytes.extend_from_slice(&20i32.to_le_bytes());
//!
//! assert_eq!(Dictionary::parse(&bytes)?, Dictionary::Int64(vec![10, 20]));
//! # Ok::<(), vertipaq::Error>(())
//! ```

pub mod decoder;
pub mod dictionary;
pub mod error;
pub mod huffman;
pub mod idf;
pub mod idfmeta;
pub mod types;

pub use decoder::{ColumnDecodeSpec, DecodedTable, decode_column, decode_table};
pub use dictionary::Dictionary;
pub use error::{Error, Result};
pub use idf::{XM_DATA_ID_NULL, XM_FIRST_DATA_ID};
pub use idfmeta::{IdfMeta, SegmentMeta};
pub use types::{ColumnEncoding, ColumnValues, DataType};
