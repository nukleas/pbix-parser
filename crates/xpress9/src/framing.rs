//! PBIX `DataModel` XPress9 framing headers (uncompressed, single-threaded, and multi-threaded).

use alloc::string::String;
use alloc::vec::Vec;

use crate::error::{Error, Result};

/// Signature text for single-threaded XPress9 PBIX `DataModel` streams (UTF-16LE).
pub const SINGLE_THREADED_SIGNATURE: &str = "This backup was created using XPress9 compression.";

/// Signature text for multi-threaded XPress9 PBIX `DataModel` streams (UTF-16LE).
pub const MULTI_THREADED_SIGNATURE: &str = "This backup was created using multithreaded XPrs9.";

/// Signature prefix for uncompressed MS-XLDM `DataModel` / `.abf` streams (UTF-16LE with BOM).
pub const UNCOMPRESSED_SIGNATURE: &str = "STREAM_STORAGE_SIGNATURE_)!@#$%^&*(";

/// Framing mode used by a PBIX `DataModel` or `.abf` stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FramingMode {
    /// Raw uncompressed ABF stream (`STREAM_STORAGE_SIGNATURE_...`).
    Uncompressed,
    /// Single-threaded XPress9 chunk framing.
    SingleThreaded,
    /// Multi-threaded XPress9 chunk framing (per-thread chunk groups).
    MultiThreaded,
}

/// Parsed PBIX `DataModel` stream framing header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FramingHeader {
    /// Compression and framing mode of the stream.
    pub mode: FramingMode,
    /// Byte offset where the framed payload begins (`0` for uncompressed).
    pub payload_offset: usize,
}

impl FramingHeader {
    /// Inspects the leading bytes of a `DataModel` stream and parses its framing header.
    pub fn parse(input: &[u8]) -> Result<Self> {
        // Check for uncompressed ABF stream first (UTF-16LE BOM + STREAM_STORAGE_SIGNATURE).
        let mut uncomp_bytes = Vec::with_capacity(2 + UNCOMPRESSED_SIGNATURE.len() * 2);
        uncomp_bytes.extend_from_slice(&[0xFF, 0xFE]);
        uncomp_bytes.extend_from_slice(&encode_utf16le(UNCOMPRESSED_SIGNATURE));
        if input.len() >= uncomp_bytes.len() && input.starts_with(&uncomp_bytes) {
            return Ok(Self {
                mode: FramingMode::Uncompressed,
                payload_offset: 0,
            });
        }

        let single_bytes = encode_utf16le(SINGLE_THREADED_SIGNATURE);
        if input.starts_with(&single_bytes) {
            let mut offset = single_bytes.len();
            if input.get(offset..offset + 2) == Some(&[0, 0]) {
                offset += 2;
            }
            return Ok(Self {
                mode: FramingMode::SingleThreaded,
                payload_offset: offset,
            });
        }

        let multi_bytes = encode_utf16le(MULTI_THREADED_SIGNATURE);
        if input.starts_with(&multi_bytes) {
            let mut offset = multi_bytes.len();
            if input.get(offset..offset + 2) == Some(&[0, 0]) {
                offset += 2;
            }
            return Ok(Self {
                mode: FramingMode::MultiThreaded,
                payload_offset: offset,
            });
        }

        if input.len() < single_bytes.len() {
            return Err(Error::UnexpectedEof);
        }

        Err(Error::InvalidSignature)
    }

    /// Returns the human-readable signature string for this framing mode.
    #[must_use]
    pub const fn signature_text(&self) -> &'static str {
        match self.mode {
            FramingMode::Uncompressed => UNCOMPRESSED_SIGNATURE,
            FramingMode::SingleThreaded => SINGLE_THREADED_SIGNATURE,
            FramingMode::MultiThreaded => MULTI_THREADED_SIGNATURE,
        }
    }
}

/// Encodes an ASCII/UTF-8 string to UTF-16LE bytes (helper for framing detection & tests).
#[must_use]
pub fn encode_utf16le(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() * 2);
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

/// Decodes a UTF-16LE byte slice into a Rust `String`, stripping trailing NUL code units.
#[must_use]
pub fn decode_utf16le_lossy(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    String::from_utf16_lossy(&units)
        .trim_end_matches('\0')
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_single_threaded_header() {
        let mut buf = encode_utf16le(SINGLE_THREADED_SIGNATURE);
        buf.extend_from_slice(&[0, 0, 0xAA, 0xBB]);
        let header = FramingHeader::parse(&buf).expect("valid single-threaded header");
        assert_eq!(header.mode, FramingMode::SingleThreaded);
        assert_eq!(header.payload_offset, 102);
    }

    #[test]
    fn parses_multi_threaded_header() {
        let mut buf = encode_utf16le(MULTI_THREADED_SIGNATURE);
        buf.extend_from_slice(&[0, 0, 0x01, 0x02]);
        let header = FramingHeader::parse(&buf).expect("valid multi-threaded header");
        assert_eq!(header.mode, FramingMode::MultiThreaded);
        assert_eq!(header.payload_offset, 102);
    }

    #[test]
    fn parses_uncompressed_header() {
        let mut buf = vec![0xFF, 0xFE];
        buf.extend_from_slice(&encode_utf16le(UNCOMPRESSED_SIGNATURE));
        let header = FramingHeader::parse(&buf).expect("valid uncompressed header");
        assert_eq!(header.mode, FramingMode::Uncompressed);
        assert_eq!(header.payload_offset, 0);
    }

    #[test]
    fn rejects_invalid_signature() {
        let buf = vec![0u8; 256];
        assert_eq!(FramingHeader::parse(&buf), Err(Error::InvalidSignature));
    }
}
