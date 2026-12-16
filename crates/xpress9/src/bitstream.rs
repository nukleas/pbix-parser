//! Safe, bounds-checked LSB-first bitstream reader for XPress9 compressed blocks.

use crate::error::{Error, Result};

/// LSB-first bit reader backed by an immutable byte slice.
///
/// Tracks total bits consumed so the decoder can enforce exact Huffman-table
/// and block bit-length boundaries without ever reading out of bounds.
#[derive(Debug, Clone)]
pub struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_buf: u64,
    bits_in_buf: u32,
    bits_consumed: usize,
    total_bits: usize,
}

impl<'a> BitReader<'a> {
    /// Creates a new `BitReader` over `data` limited to `total_bits` valid bits.
    #[must_use]
    pub fn new(data: &'a [u8], total_bits: usize) -> Self {
        let mut reader = Self {
            data,
            byte_pos: 0,
            bit_buf: 0,
            bits_in_buf: 0,
            bits_consumed: 0,
            total_bits,
        };
        reader.refill();
        reader
    }

    /// Returns the total number of bits consumed so far.
    #[must_use]
    pub const fn bits_consumed(&self) -> usize {
        self.bits_consumed
    }

    /// Returns the number of unread bits remaining within `total_bits`.
    #[must_use]
    pub const fn bits_remaining(&self) -> usize {
        self.total_bits.saturating_sub(self.bits_consumed)
    }

    /// Refills the internal 64-bit shift register from `data`.
    #[inline]
    pub fn refill(&mut self) {
        while self.bits_in_buf <= 56 && self.byte_pos < self.data.len() {
            let byte = self.data[self.byte_pos];
            self.bit_buf |= u64::from(byte) << self.bits_in_buf;
            self.bits_in_buf += 8;
            self.byte_pos += 1;
        }
    }

    /// Peeks up to 32 least-significant bits without advancing.
    ///
    /// Bits beyond the end of `data` are zero-padded so fixed-width Huffman
    /// table lookups work safely near the end of a block; callers must still
    /// validate actual consumed bits via [`Self::skip`].
    #[inline]
    #[must_use]
    pub fn peek(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        if self.bits_in_buf < n {
            self.refill();
        }
        let mask = if n >= 32 {
            u64::from(u32::MAX)
        } else {
            (1u64 << n) - 1
        };
        #[allow(clippy::cast_possible_truncation)]
        {
            (self.bit_buf & mask) as u32
        }
    }

    /// Advances the stream by `n` bits (`0..=32`), failing if fewer than `n`
    /// valid bits remain in the block.
    #[inline]
    pub fn skip(&mut self, n: u32) -> Result<()> {
        let n_usize = n as usize;
        if n_usize > self.bits_remaining() {
            return Err(Error::UnexpectedEof);
        }
        if self.bits_in_buf < n {
            self.refill();
        }
        self.bit_buf = if n >= 64 { 0 } else { self.bit_buf >> n };
        self.bits_in_buf = self.bits_in_buf.saturating_sub(n);
        self.bits_consumed += n_usize;
        Ok(())
    }

    /// Reads `n` bits (`0..=32`) and advances the stream.
    #[inline]
    pub fn read_bits(&mut self, n: u32) -> Result<u32> {
        let val = self.peek(n);
        self.skip(n)?;
        Ok(val)
    }
}
