//! Core pure-Rust XPress9 session and PBIX `DataModel` stream decompressor.
//!
//! Clean-room pure-Rust port based on Microsoft's MIT-licensed Extensible
//! Storage Engine (`Xpress9DecLz77.c`, `Xpress9Lz77Dec.i`, `Xpress9Internal.h`).

use alloc::vec::Vec;

use crate::bitstream::BitReader;
use crate::crc32::crc32c;
use crate::error::{Error, Result};
use crate::framing::{FramingHeader, FramingMode};
use crate::huffman::{HuffmanTable, MAX_CODEWORD_LENGTH, decode_length_table};

/// Magic number at the start of every 32-byte XPress9 block header.
pub const XPRESS9_MAGIC: u32 = 0x4E86_D72A;

const BLOCK_HEADER_BYTES: usize = 32;
const BLOCK_HEADER_BITS: usize = BLOCK_HEADER_BYTES * 8;

const LZ77_MAX_MTF: usize = 4;
const LZ77_MAX_SHORT_LENGTH_LOG: usize = 4;
const LZ77_MAX_SHORT_LENGTH: usize = 1 << LZ77_MAX_SHORT_LENGTH_LOG; // 16
const LZ77_MAX_WINDOW_SIZE_LOG: usize = 24;

const LZ77_LONG_LENGTH_ALPHABET_SIZE: usize = 256;
const LZ77_MAX_LONG_LENGTH: usize = LZ77_LONG_LENGTH_ALPHABET_SIZE - LZ77_MAX_WINDOW_SIZE_LOG; // 232
const LZ77_SHORT_SYMBOL_ALPHABET_SIZE: usize =
    256 + ((LZ77_MAX_WINDOW_SIZE_LOG + LZ77_MAX_MTF) << LZ77_MAX_SHORT_LENGTH_LOG); // 704

/// Parsed 32-byte XPress9 block header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockHeader {
    /// Uncompressed output byte length of this block.
    pub orig_size_bytes: u32,
    /// Total encoded size of this block in bits (including the 256-bit header).
    pub comp_size_bits: u32,
    /// Encoded Huffman table + MTF header length in bits.
    pub huffman_table_bits: usize,
    /// Base-2 logarithm of the LZ77 sliding window size (`16..=23`).
    pub window_size_log2: u32,
    /// Number of Move-to-Front offset slots (`0`, `2`, or `4`).
    pub mtf_entry_count: usize,
    /// Minimum match length for regular LZ77 pointers (`3` or `4`).
    pub ptr_min_match_len: usize,
    /// Minimum match length for MTF pointers (`2` or `3`).
    pub mtf_min_match_len: usize,
    /// Session identifier shared across all blocks in a session.
    pub session_signature: u32,
    /// Zero-based sequential block index within the session.
    pub block_index: u32,
}

impl BlockHeader {
    /// Parses and CRC-verifies a 32-byte XPress9 block header.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < BLOCK_HEADER_BYTES {
            return Err(Error::UnexpectedEof);
        }
        let magic = read_u32_le(bytes, 0)?;
        if magic != XPRESS9_MAGIC {
            return Err(Error::InvalidChunkHeader);
        }
        let orig_size_bytes = read_u32_le(bytes, 4)?;
        let comp_size_bits = read_u32_le(bytes, 8)?;
        let flags = read_u32_le(bytes, 12)?;
        let reserved = read_u32_le(bytes, 16)?;
        let session_signature = read_u32_le(bytes, 20)?;
        let block_index = read_u32_le(bytes, 24)?;
        let header_crc = read_u32_le(bytes, 28)?;

        if reserved != 0 {
            return Err(Error::InvalidChunkHeader);
        }
        if crc32c(&bytes[..28], reserved) != header_crc {
            return Err(Error::InvalidChunkHeader);
        }
        if (flags >> 20) != 0 {
            return Err(Error::InvalidChunkHeader);
        }

        let huffman_table_bits = (flags & 0x1FFF) as usize;
        let window_size_log2 = ((flags >> 13) & 7) + 16;
        let mtf_entry_count = (((flags >> 16) & 3) << 1) as usize;
        if mtf_entry_count > 4 {
            return Err(Error::InvalidChunkHeader);
        }
        let ptr_min_match_len = (((flags >> 18) & 1) + 3) as usize;
        let mtf_min_match_len = (((flags >> 19) & 1) + 2) as usize;

        let min_bits = huffman_table_bits
            .checked_add(BLOCK_HEADER_BITS)
            .ok_or(Error::InvalidChunkHeader)?;
        if (comp_size_bits as usize) <= min_bits {
            return Err(Error::InvalidChunkHeader);
        }

        Ok(Self {
            orig_size_bytes,
            comp_size_bits,
            huffman_table_bits,
            window_size_log2,
            mtf_entry_count,
            ptr_min_match_len,
            mtf_min_match_len,
            session_signature,
            block_index,
        })
    }
}

/// Stateful XPress9 decompression session preserving sliding-window history across blocks.
#[derive(Debug, Clone)]
pub struct Session {
    window: Vec<u8>,
    window_size: usize,
    window_size_log2: Option<u32>,
    signature: Option<u32>,
    next_block_index: u32,
    mtf_entry_count: usize,
    ptr_min_match_len: usize,
    mtf_min_match_len: usize,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    /// Creates a fresh XPress9 session ready to decode block 0.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            window: Vec::new(),
            window_size: 0,
            window_size_log2: None,
            signature: None,
            next_block_index: 0,
            mtf_entry_count: 0,
            ptr_min_match_len: 0,
            mtf_min_match_len: 0,
        }
    }

    /// Decompresses the next XPress9 block in this session and appends its bytes to `output`.
    pub fn decompress_block_into(
        &mut self,
        block_bytes: &[u8],
        max_total_output: usize,
        output: &mut Vec<u8>,
    ) -> Result<usize> {
        let header = BlockHeader::parse(block_bytes)?;
        self.validate_or_init_session(&header)?;

        let orig_size = header.orig_size_bytes as usize;
        let new_total = output
            .len()
            .checked_add(orig_size)
            .ok_or(Error::OutputLimitExceeded {
                limit: max_total_output,
            })?;
        if new_total > max_total_output {
            return Err(Error::OutputLimitExceeded {
                limit: max_total_output,
            });
        }

        let total_payload_bits = (header.comp_size_bits as usize) - BLOCK_HEADER_BITS;
        let needed_payload_bytes = total_payload_bits.div_ceil(8);
        let payload_end = BLOCK_HEADER_BYTES
            .checked_add(needed_payload_bytes)
            .ok_or(Error::UnexpectedEof)?;
        let payload = block_bytes
            .get(BLOCK_HEADER_BYTES..payload_end)
            .ok_or(Error::UnexpectedEof)?;

        let mut reader = BitReader::new(payload, total_payload_bits);
        let (mut mtf_last_ptr, mut mtf_offsets) = read_mtf_state(&mut reader, &header)?;

        let short_lengths = decode_length_table(
            &mut reader,
            LZ77_SHORT_SYMBOL_ALPHABET_SIZE,
            LZ77_MAX_SHORT_LENGTH,
            MAX_CODEWORD_LENGTH,
        )?;
        let short_table = HuffmanTable::build(&short_lengths)?;

        let long_lengths = decode_length_table(
            &mut reader,
            LZ77_LONG_LENGTH_ALPHABET_SIZE,
            LZ77_MAX_SHORT_LENGTH,
            MAX_CODEWORD_LENGTH,
        )?;
        let long_table = HuffmanTable::build(&long_lengths)?;

        if reader.bits_consumed() != header.huffman_table_bits {
            return Err(Error::InvalidHuffmanTable);
        }

        let start_window_len = self.window.len();
        self.window.reserve(orig_size.min(1024 * 1024));
        let target_window_len =
            start_window_len
                .checked_add(orig_size)
                .ok_or(Error::OutputLimitExceeded {
                    limit: max_total_output,
                })?;

        decode_lz77_body(
            &mut self.window,
            &mut reader,
            &header,
            &short_table,
            &long_table,
            &mut mtf_last_ptr,
            &mut mtf_offsets,
            target_window_len,
        )?;

        if reader.bits_consumed() != total_payload_bits {
            return Err(Error::InvalidChunkHeader);
        }

        output.extend_from_slice(&self.window[start_window_len..target_window_len]);

        if self.window.len() > self.window_size {
            let drain_count = self.window.len() - self.window_size;
            self.window.drain(..drain_count);
        }

        self.next_block_index = self
            .next_block_index
            .checked_add(1)
            .ok_or(Error::InvalidChunkHeader)?;

        Ok(orig_size)
    }

    fn validate_or_init_session(&mut self, header: &BlockHeader) -> Result<()> {
        if let Some(expected_sig) = self.signature {
            if header.session_signature != expected_sig
                || header.block_index != self.next_block_index
                || Some(header.window_size_log2) != self.window_size_log2
                || header.mtf_entry_count != self.mtf_entry_count
                || header.ptr_min_match_len != self.ptr_min_match_len
                || header.mtf_min_match_len != self.mtf_min_match_len
            {
                return Err(Error::InvalidChunkHeader);
            }
        } else {
            if header.block_index != 0 {
                return Err(Error::InvalidChunkHeader);
            }
            self.signature = Some(header.session_signature);
            self.window_size_log2 = Some(header.window_size_log2);
            self.window_size = 1usize << header.window_size_log2;
            self.mtf_entry_count = header.mtf_entry_count;
            self.ptr_min_match_len = header.ptr_min_match_len;
            self.mtf_min_match_len = header.mtf_min_match_len;
        }
        Ok(())
    }
}

fn read_mtf_state(
    reader: &mut BitReader<'_>,
    header: &BlockHeader,
) -> Result<(bool, [usize; LZ77_MAX_MTF])> {
    let mut mtf_last_ptr = false;
    let mut mtf_offsets = [0usize; LZ77_MAX_MTF];
    if header.mtf_entry_count > 0 {
        mtf_last_ptr = reader.read_bits(1)? != 0;
        for offset_slot in mtf_offsets.iter_mut().take(header.mtf_entry_count) {
            let msb = reader.read_bits(5)?;
            if msb >= header.window_size_log2 {
                return Err(Error::InvalidChunkHeader);
            }
            let extra = reader.read_bits(msb)? as usize;
            *offset_slot = (1usize << msb) + extra;
        }
    }
    Ok((mtf_last_ptr, mtf_offsets))
}

#[allow(clippy::too_many_arguments)]
fn decode_lz77_body(
    window: &mut Vec<u8>,
    reader: &mut BitReader<'_>,
    header: &BlockHeader,
    short_table: &HuffmanTable,
    long_table: &HuffmanTable,
    mtf_last_ptr: &mut bool,
    mtf_offsets: &mut [usize; LZ77_MAX_MTF],
    target_window_len: usize,
) -> Result<()> {
    while window.len() < target_window_len {
        let sym = usize::from(short_table.decode(reader)?);
        if sym < 256 {
            #[allow(clippy::cast_possible_truncation)]
            window.push(sym as u8);
            *mtf_last_ptr = false;
            continue;
        }

        let ptr_sym = sym - 256;
        let mut length = ptr_sym & (LZ77_MAX_SHORT_LENGTH - 1);
        let mut kind = ptr_sym >> LZ77_MAX_SHORT_LENGTH_LOG;

        if length == LZ77_MAX_SHORT_LENGTH - 1 {
            let long_sym = usize::from(long_table.decode(reader)?);
            if long_sym >= LZ77_MAX_LONG_LENGTH {
                let extra_bits = u32::try_from(long_sym - LZ77_MAX_LONG_LENGTH)
                    .map_err(|_| Error::InvalidChunkHeader)?;
                if extra_bits > 24 {
                    return Err(Error::InvalidChunkHeader);
                }
                let extra_val = reader.read_bits(extra_bits)? as usize;
                length = extra_val + (1usize << extra_bits) + (LZ77_MAX_LONG_LENGTH - 1);
            } else {
                length = long_sym;
            }
            length += LZ77_MAX_SHORT_LENGTH - 1;
        }

        let distance = if header.mtf_entry_count > 0 && kind < header.mtf_entry_count {
            length += header.mtf_min_match_len;
            resolve_mtf_distance(header.mtf_entry_count, kind, *mtf_last_ptr, mtf_offsets)?
        } else {
            length += header.ptr_min_match_len;
            kind -= header.mtf_entry_count;
            let extra_bits = u32::try_from(kind).map_err(|_| Error::InvalidChunkHeader)?;
            if extra_bits >= header.window_size_log2 {
                return Err(Error::InvalidChunkHeader);
            }
            let extra_val = reader.read_bits(extra_bits)? as usize;
            let off = (1usize << extra_bits) + extra_val;
            if header.mtf_entry_count == 4 {
                mtf_offsets[3] = mtf_offsets[2];
                mtf_offsets[2] = mtf_offsets[1];
            }
            if header.mtf_entry_count > 0 {
                mtf_offsets[1] = mtf_offsets[0];
                mtf_offsets[0] = off;
            }
            off
        };

        if distance == 0 || distance > window.len() {
            return Err(Error::InvalidBackreference {
                distance,
                available: window.len(),
            });
        }
        *mtf_last_ptr = true;

        let end_pos = window
            .len()
            .checked_add(length)
            .ok_or(Error::InvalidChunkHeader)?;
        if end_pos > target_window_len {
            return Err(Error::InvalidChunkHeader);
        }

        for _ in 0..length {
            let src_idx = window.len() - distance;
            let b = window[src_idx];
            window.push(b);
        }
    }
    Ok(())
}

fn resolve_mtf_distance(
    mtf_count: usize,
    kind: usize,
    last_ptr: bool,
    offsets: &mut [usize; LZ77_MAX_MTF],
) -> Result<usize> {
    if last_ptr {
        match (mtf_count, kind) {
            (2 | 4, 0) => {
                offsets.swap(0, 1);
                Ok(offsets[0])
            }
            (4, 1) => {
                let d = offsets[2];
                offsets[2] = offsets[1];
                offsets[1] = offsets[0];
                offsets[0] = d;
                Ok(d)
            }
            (4, 2) => {
                let d = offsets[3];
                offsets[3] = offsets[2];
                offsets[2] = offsets[1];
                offsets[1] = offsets[0];
                offsets[0] = d;
                Ok(d)
            }
            _ => Err(Error::InvalidChunkHeader),
        }
    } else {
        match kind {
            0 => Ok(offsets[0]),
            1 => {
                offsets.swap(0, 1);
                Ok(offsets[0])
            }
            2 if mtf_count == 4 => {
                let d = offsets[2];
                offsets[2] = offsets[1];
                offsets[1] = offsets[0];
                offsets[0] = d;
                Ok(d)
            }
            3 if mtf_count == 4 => {
                let d = offsets[3];
                offsets[3] = offsets[2];
                offsets[2] = offsets[1];
                offsets[1] = offsets[0];
                offsets[0] = d;
                Ok(d)
            }
            _ => Err(Error::InvalidChunkHeader),
        }
    }
}

/// Configuration and high-level entry point for decoding XPress9 blocks and PBIX `DataModel` streams.
#[derive(Debug, Clone)]
pub struct Decoder {
    max_output_bytes: usize,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// Default safety ceiling (512 MiB) to guard against decompression bombs on both 32-bit (WASM) and 64-bit targets.
    pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 512 * 1024 * 1024;

    /// Creates a new `Decoder` with default limits.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            max_output_bytes: Self::DEFAULT_MAX_OUTPUT_BYTES,
        }
    }

    /// Configures the maximum decompressed output size in bytes.
    #[must_use]
    pub const fn with_max_output_bytes(mut self, max_output_bytes: usize) -> Self {
        self.max_output_bytes = max_output_bytes;
        self
    }

    /// Returns the configured maximum output size in bytes.
    #[must_use]
    pub const fn max_output_bytes(&self) -> usize {
        self.max_output_bytes
    }

    /// Decompresses a single standalone XPress9 block (session block 0).
    pub fn decompress_block(&self, input: &[u8], expected_size: usize) -> Result<Vec<u8>> {
        if expected_size > self.max_output_bytes {
            return Err(Error::OutputLimitExceeded {
                limit: self.max_output_bytes,
            });
        }
        let mut session = Session::new();
        let mut out = Vec::with_capacity(expected_size.min(1024 * 1024));
        let decoded = session.decompress_block_into(input, self.max_output_bytes, &mut out)?;
        if decoded != expected_size {
            return Err(Error::InvalidChunkHeader);
        }
        Ok(out)
    }

    /// Decompresses a full PBIX `DataModel` or `.abf` stream (uncompressed,
    /// single-threaded XPress9, or multi-threaded XPress9) into a raw ABF buffer.
    pub fn decompress_datamodel(&self, input: &[u8]) -> Result<Vec<u8>> {
        let header = FramingHeader::parse(input)?;
        match header.mode {
            FramingMode::Uncompressed => {
                if input.len() > self.max_output_bytes {
                    return Err(Error::OutputLimitExceeded {
                        limit: self.max_output_bytes,
                    });
                }
                Ok(input.to_vec())
            }
            FramingMode::SingleThreaded => {
                self.decompress_single_threaded(&input[header.payload_offset..])
            }
            FramingMode::MultiThreaded => {
                self.decompress_multi_threaded(&input[header.payload_offset..])
            }
        }
    }

    fn decompress_single_threaded(&self, payload: &[u8]) -> Result<Vec<u8>> {
        let mut session = Session::new();
        let mut out = Vec::new();
        let mut pos = 0usize;

        while pos < payload.len() {
            let uncompressed_size = read_u32_le(payload, pos)? as usize;
            let comp_off = pos.checked_add(4).ok_or(Error::UnexpectedEof)?;
            let compressed_size = read_u32_le(payload, comp_off)? as usize;
            pos = pos.checked_add(8).ok_or(Error::UnexpectedEof)?;
            let end = pos
                .checked_add(compressed_size)
                .ok_or(Error::UnexpectedEof)?;
            let chunk = payload.get(pos..end).ok_or(Error::UnexpectedEof)?;
            pos = end;

            let decoded = self.decompress_chunk_blocks(&mut session, chunk, &mut out)?;
            if decoded != uncompressed_size {
                return Err(Error::InvalidChunkHeader);
            }
        }

        Ok(out)
    }

    fn decompress_multi_threaded(&self, payload: &[u8]) -> Result<Vec<u8>> {
        if payload.len() < 40 {
            return Err(Error::UnexpectedEof);
        }
        let main_chunks_per_thread =
            usize::try_from(read_u64_le(payload, 0)?).map_err(|_| Error::InvalidChunkHeader)?;
        let prefix_chunks_per_thread =
            usize::try_from(read_u64_le(payload, 8)?).map_err(|_| Error::InvalidChunkHeader)?;
        let prefix_thread_count =
            usize::try_from(read_u64_le(payload, 16)?).map_err(|_| Error::InvalidChunkHeader)?;
        let main_thread_count =
            usize::try_from(read_u64_le(payload, 24)?).map_err(|_| Error::InvalidChunkHeader)?;
        let _chunk_uncompressed_size = read_u64_le(payload, 32)?;

        let mut pos = 40usize;
        let mut out = Vec::new();

        // Prefix thread groups precede main thread groups.
        for &(threads, chunks_per_thread) in &[
            (prefix_thread_count, prefix_chunks_per_thread),
            (main_thread_count, main_chunks_per_thread),
        ] {
            if threads == 0 || chunks_per_thread == 0 {
                continue;
            }
            let total_chunks = threads
                .checked_mul(chunks_per_thread)
                .ok_or(Error::InvalidChunkHeader)?;
            let min_bytes = total_chunks.checked_mul(8).ok_or(Error::UnexpectedEof)?;
            if min_bytes > payload.len().saturating_sub(pos) {
                return Err(Error::UnexpectedEof);
            }
            for _ in 0..threads {
                let mut session = Session::new();
                for _ in 0..chunks_per_thread {
                    let uncompressed_size = read_u32_le(payload, pos)? as usize;
                    let comp_off = pos.checked_add(4).ok_or(Error::UnexpectedEof)?;
                    let compressed_size = read_u32_le(payload, comp_off)? as usize;
                    pos = pos.checked_add(8).ok_or(Error::UnexpectedEof)?;
                    let end = pos
                        .checked_add(compressed_size)
                        .ok_or(Error::UnexpectedEof)?;
                    let chunk = payload.get(pos..end).ok_or(Error::UnexpectedEof)?;
                    pos = end;

                    let decoded = self.decompress_chunk_blocks(&mut session, chunk, &mut out)?;
                    if decoded != uncompressed_size {
                        return Err(Error::InvalidChunkHeader);
                    }
                }
            }
        }

        Ok(out)
    }

    /// Decodes one framed chunk (which normally holds one XPress9 block, or
    /// multiple consecutive blocks belonging to the same session).
    fn decompress_chunk_blocks(
        &self,
        session: &mut Session,
        chunk: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<usize> {
        let mut offset = 0usize;
        let mut total_decoded = 0usize;

        while offset < chunk.len() {
            let slice = &chunk[offset..];
            let block_hdr = BlockHeader::parse(slice)?;
            let block_bytes_len = (block_hdr.comp_size_bits as usize).div_ceil(8);
            let next_offset = offset
                .checked_add(block_bytes_len)
                .ok_or(Error::UnexpectedEof)?;
            if block_bytes_len == 0 || next_offset > chunk.len() {
                return Err(Error::UnexpectedEof);
            }
            let decoded = session.decompress_block_into(
                &slice[..block_bytes_len],
                self.max_output_bytes,
                out,
            )?;
            total_decoded =
                total_decoded
                    .checked_add(decoded)
                    .ok_or(Error::OutputLimitExceeded {
                        limit: self.max_output_bytes,
                    })?;
            offset += block_bytes_len;
        }

        Ok(total_decoded)
    }
}

#[inline]
fn read_u32_le(buf: &[u8], offset: usize) -> Result<u32> {
    let end = offset.checked_add(4).ok_or(Error::UnexpectedEof)?;
    let bytes: [u8; 4] = buf
        .get(offset..end)
        .ok_or(Error::UnexpectedEof)?
        .try_into()
        .map_err(|_| Error::UnexpectedEof)?;
    Ok(u32::from_le_bytes(bytes))
}

#[inline]
fn read_u64_le(buf: &[u8], offset: usize) -> Result<u64> {
    let end = offset.checked_add(8).ok_or(Error::UnexpectedEof)?;
    let bytes: [u8; 8] = buf
        .get(offset..end)
        .ok_or(Error::UnexpectedEof)?
        .try_into()
        .map_err(|_| Error::UnexpectedEof)?;
    Ok(u64::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    #[test]
    fn rejects_truncated_and_corrupt_block_headers() {
        assert_eq!(BlockHeader::parse(&[]), Err(Error::UnexpectedEof));
        assert_eq!(BlockHeader::parse(&[0u8; 31]), Err(Error::UnexpectedEof));
        assert_eq!(
            BlockHeader::parse(&[0u8; 32]),
            Err(Error::InvalidChunkHeader)
        );

        // Valid magic, bad CRC.
        let mut hdr = [0u8; 32];
        hdr[0..4].copy_from_slice(&XPRESS9_MAGIC.to_le_bytes());
        hdr[8..12].copy_from_slice(&512u32.to_le_bytes());
        assert_eq!(BlockHeader::parse(&hdr), Err(Error::InvalidChunkHeader));

        // Valid magic + CRC, non-zero reserved field.
        hdr[16..20].copy_from_slice(&1u32.to_le_bytes());
        let crc = crc32c(&hdr[..28], 1);
        hdr[28..32].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(BlockHeader::parse(&hdr), Err(Error::InvalidChunkHeader));
    }

    #[test]
    fn rejects_multithreaded_thread_count_dos_and_output_limit() {
        let mut mt = Vec::new();
        // UTF-16LE multi-threaded signature prefix (102 bytes) + 40-byte MT header.
        for u in crate::framing::MULTI_THREADED_SIGNATURE.encode_utf16() {
            mt.extend_from_slice(&u.to_le_bytes());
        }
        mt.extend_from_slice(&0u16.to_le_bytes());
        // main_chunks=1, prefix_chunks=1, prefix_threads=1_000_000_000, main_threads=0, chunk_size=0
        mt.extend_from_slice(&1u64.to_le_bytes());
        mt.extend_from_slice(&1u64.to_le_bytes());
        mt.extend_from_slice(&1_000_000_000u64.to_le_bytes());
        mt.extend_from_slice(&0u64.to_le_bytes());
        mt.extend_from_slice(&0u64.to_le_bytes());

        let dec = Decoder::new();
        assert_eq!(dec.decompress_datamodel(&mt), Err(Error::UnexpectedEof));

        // Output limit enforced even on uncompressed framing.
        let tiny_dec = Decoder::new().with_max_output_bytes(4);
        let mut raw_abf = vec![0xFFu8, 0xFEu8];
        for u in crate::framing::UNCOMPRESSED_SIGNATURE.encode_utf16() {
            raw_abf.extend_from_slice(&u.to_le_bytes());
        }
        assert!(matches!(
            tiny_dec.decompress_datamodel(&raw_abf),
            Err(Error::OutputLimitExceeded { limit: 4 })
        ));
    }
}
