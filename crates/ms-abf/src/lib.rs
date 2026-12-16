//! Pure-Rust reader for Microsoft Analysis Services Backup Format (`.abf`, MS-XLDM).
//!
//! Supports lazy virtual-file enumeration and extraction from decompressed PBIX
//! `DataModel` streams, standalone `.abf` backups, `.pbip` cache files, and
//! PowerPivot `.xlsx` models.
//!
//! # Examples
//!
//! ```
//! use ms_abf::xpress8::decompress_chunked;
//!
//! // Decode an uncompressed XPress8 stored chunk: (uncomp=4, comp=4, "test").
//! let mut chunk = Vec::new();
//! chunk.extend_from_slice(&4u16.to_le_bytes());
//! chunk.extend_from_slice(&4u16.to_le_bytes());
//! chunk.extend_from_slice(b"test");
//!
//! let bytes = decompress_chunked(&chunk, Some(4))?;
//! assert_eq!(bytes, b"test");
//! # Ok::<(), ms_abf::Error>(())
//! ```

pub mod error;
pub mod header;
pub mod virtual_dir;
pub mod xpress8;

pub use error::{Error, Result};
pub use header::{BackupLogHeader, PAGE_SIZE};
pub use virtual_dir::{AbfArchive, VirtualFileEntry};
