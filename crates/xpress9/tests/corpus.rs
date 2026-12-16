//! Integration tests for pure-Rust `xpress9` decompression against real PBIX/ABF streams.

use std::path::Path;

use xpress9::{Decoder, FramingMode};

#[test]
fn decompresses_cache_abf_if_present() {
    let path = Path::new("../../fixtures/corpus/pbixray/data/cache.abf");
    if !path.exists() {
        return;
    }
    let raw = std::fs::read(path).expect("read cache.abf");
    let header = xpress9::FramingHeader::parse(&raw).expect("parse framing header");
    assert_eq!(header.mode, FramingMode::SingleThreaded);

    let decompressed = Decoder::new()
        .decompress_datamodel(&raw)
        .expect("decompress cache.abf");

    let abf_magic = xpress9::framing::decode_utf16le_lossy(&decompressed[2..72]);
    assert_eq!(abf_magic, "STREAM_STORAGE_SIGNATURE_)!@#$%^&*(");
    assert!(decompressed.len() > raw.len());
}
