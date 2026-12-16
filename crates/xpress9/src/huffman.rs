//! Canonical Huffman table decoding for XPress9.
//!
//! Clean-room pure-Rust port based on Microsoft's MIT-licensed Extensible
//! Storage Engine (`Xpress9DecHuffman.c`, `Xpress9Internal.h`).

use alloc::vec;
use alloc::vec::Vec;

use crate::bitstream::BitReader;
use crate::error::{Error, Result};

/// Maximum allowed Huffman codeword length in XPress9 (27 bits).
pub const MAX_CODEWORD_LENGTH: usize = 27;

const ENCODED_TABLE_FILL: usize = MAX_CODEWORD_LENGTH + 1;
const ENCODED_TABLE_ZERO_REPT: usize = MAX_CODEWORD_LENGTH + 2;
const ENCODED_TABLE_PREV: usize = MAX_CODEWORD_LENGTH + 3;
const ENCODED_TABLE_ROW_0: usize = MAX_CODEWORD_LENGTH + 4;
const ENCODED_TABLE_ROW_1: usize = MAX_CODEWORD_LENGTH + 5;
const ENCODED_TABLE_SIZE: usize = MAX_CODEWORD_LENGTH + 6;
const ZERO_REPT_MIN_COUNT: usize = 5;

/// Primary direct-lookup bit width (covers codewords up to 12 bits in O(1)).
const PRIMARY_BITS: u32 = 12;
const PRIMARY_SIZE: usize = 1 << PRIMARY_BITS;

/// Entry in the fast primary lookup table: packs `(symbol << 5) | bit_len`.
/// A value of `0` means the codeword is longer than `PRIMARY_BITS` and falls
/// back to the exact canonical decoder.
const LEN_MASK: u32 = 0x1F;

/// Canonical Huffman decoding table supporting codewords up to 27 bits.
#[derive(Debug, Clone)]
pub struct HuffmanTable {
    /// Fast direct lookup for codewords with length `<= PRIMARY_BITS`.
    primary: Vec<u32>,
    /// Single-symbol degenerate table shortcut: `(symbol, bit_len)`.
    single_symbol: Option<(u16, u8)>,
    /// Exact canonical lookup for codewords with length `> PRIMARY_BITS`:
    /// `first_code[len]` is the first MSB-first canonical code of length `len`.
    first_code: [u32; MAX_CODEWORD_LENGTH + 1],
    /// `count[len]` is the number of symbols with codeword length `len`.
    count: [u32; MAX_CODEWORD_LENGTH + 1],
    /// `offset[len]` is the starting index in `symbols` for length `len`.
    offset: [usize; MAX_CODEWORD_LENGTH + 1],
    /// Symbols sorted by `(length ascending, symbol ascending)`.
    symbols: Vec<u16>,
    /// Maximum codeword length present in this table.
    max_len: usize,
}

impl HuffmanTable {
    /// Builds a decoding table from per-symbol codeword lengths.
    pub fn build(lengths: &[u8]) -> Result<Self> {
        let mut count = [0u32; MAX_CODEWORD_LENGTH + 1];
        let mut total_symbols = 0usize;
        let mut last_single = (0u16, 0u8);
        let mut max_len = 0usize;

        for (sym, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let len_usize = usize::from(len);
            if len_usize > MAX_CODEWORD_LENGTH {
                return Err(Error::InvalidHuffmanTable);
            }
            count[len_usize] += 1;
            total_symbols += 1;
            let sym_u16 = u16::try_from(sym).map_err(|_| Error::InvalidHuffmanTable)?;
            last_single = (sym_u16, len);
            if len_usize > max_len {
                max_len = len_usize;
            }
        }

        if total_symbols == 0 {
            return Err(Error::InvalidHuffmanTable);
        }

        if total_symbols == 1 {
            return Ok(Self {
                primary: Vec::new(),
                single_symbol: Some(last_single),
                first_code: [0; MAX_CODEWORD_LENGTH + 1],
                count,
                offset: [0; MAX_CODEWORD_LENGTH + 1],
                symbols: vec![last_single.0],
                max_len,
            });
        }

        // Verify the Kraft tree is complete (full binary tree: every internal node has 2 children).
        let mut acc: u64 = 0;
        for len in (1..=MAX_CODEWORD_LENGTH).rev() {
            acc += u64::from(count[len]);
            if (acc & 1) != 0 {
                return Err(Error::InvalidHuffmanTable);
            }
            acc >>= 1;
        }
        if acc != 1 {
            return Err(Error::InvalidHuffmanTable);
        }

        // Compute canonical offsets and starting MSB-first codes per length.
        let mut offset = [0usize; MAX_CODEWORD_LENGTH + 1];
        let mut first_code = [0u32; MAX_CODEWORD_LENGTH + 1];
        let mut next_offset = 0usize;
        let mut code = 0u32;
        for len in 1..=max_len {
            offset[len] = next_offset;
            next_offset += count[len] as usize;
            code <<= 1;
            first_code[len] = code;
            code = code
                .checked_add(count[len])
                .ok_or(Error::InvalidHuffmanTable)?;
        }

        // Populate symbols in ascending (length, symbol) order.
        let mut symbols = vec![0u16; total_symbols];
        let mut write_pos = offset;
        for (sym, &len) in lengths.iter().enumerate() {
            if len != 0 {
                let len_usize = usize::from(len);
                let sym_u16 = u16::try_from(sym).map_err(|_| Error::InvalidHuffmanTable)?;
                symbols[write_pos[len_usize]] = sym_u16;
                write_pos[len_usize] += 1;
            }
        }

        // Populate fast O(1) primary lookup table for lengths <= PRIMARY_BITS.
        let mut primary = vec![0u32; PRIMARY_SIZE];
        let fast_max = max_len.min(PRIMARY_BITS as usize);
        for len in 1..=fast_max {
            let c_count = count[len] as usize;
            let base_code = first_code[len];
            let base_off = offset[len];
            let len_u32 = u32::try_from(len).map_err(|_| Error::InvalidHuffmanTable)?;
            let step = 1usize << len;
            for idx in 0..c_count {
                let sym = u32::from(symbols[base_off + idx]);
                let msb_code =
                    base_code + u32::try_from(idx).map_err(|_| Error::InvalidHuffmanTable)?;
                let rev = reverse_bits(msb_code, len_u32) as usize;
                let packed = (sym << 5) | len_u32;
                let mut slot = rev;
                while slot < PRIMARY_SIZE {
                    primary[slot] = packed;
                    slot += step;
                }
            }
        }

        Ok(Self {
            primary,
            single_symbol: None,
            first_code,
            count,
            offset,
            symbols,
            max_len,
        })
    }

    /// Decodes the next symbol from `reader`.
    #[inline]
    pub fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16> {
        if let Some((sym, bits)) = self.single_symbol {
            reader.skip(u32::from(bits))?;
            return Ok(sym);
        }

        let peeked = reader.peek(PRIMARY_BITS) as usize;
        let entry = self.primary[peeked];
        if entry != 0 {
            let bits = entry & LEN_MASK;
            reader.skip(bits)?;
            #[allow(clippy::cast_possible_truncation)]
            return Ok((entry >> 5) as u16);
        }

        // Slow path for long codewords (> PRIMARY_BITS, up to 27 bits).
        let max_len_u32 = u32::try_from(self.max_len).map_err(|_| Error::InvalidHuffmanTable)?;
        let raw = reader.peek(max_len_u32);
        let mut code = 0u32;
        for len in 1..=self.max_len {
            let bit = (raw >> (len - 1)) & 1;
            code = (code << 1) | bit;
            let cnt = self.count[len];
            if cnt > 0 {
                let first = self.first_code[len];
                if code >= first && (code - first) < cnt {
                    let sym_idx = self.offset[len] + (code - first) as usize;
                    let sym = *self
                        .symbols
                        .get(sym_idx)
                        .ok_or(Error::InvalidHuffmanTable)?;
                    let len_u32 = u32::try_from(len).map_err(|_| Error::InvalidHuffmanTable)?;
                    reader.skip(len_u32)?;
                    return Ok(sym);
                }
            }
        }

        Err(Error::InvalidHuffmanTable)
    }
}

/// Decodes an XPress9 encoded codeword-length table from `reader`.
#[allow(clippy::too_many_lines)]
pub fn decode_length_table(
    reader: &mut BitReader<'_>,
    alphabet_size: usize,
    fill_boundary: usize,
    max_codeword_len: usize,
) -> Result<Vec<u8>> {
    if alphabet_size == 0
        || !fill_boundary.is_power_of_two()
        || max_codeword_len == 0
        || max_codeword_len > MAX_CODEWORD_LENGTH
    {
        return Err(Error::InvalidHuffmanTable);
    }
    let mut lengths = vec![0u8; alphabet_size];
    let encoding = reader.read_bits(3)?;

    if encoding == 0 {
        // "Stored" uniform-length encoding.
        if alphabet_size == 0 {
            return Err(Error::InvalidHuffmanTable);
        }
        let msb = (usize::BITS - 1 - alphabet_size.leading_zeros()) as usize;
        let short_count = (1usize << (msb + 1)) - alphabet_size;
        let short_len = u8::try_from(msb).map_err(|_| Error::InvalidHuffmanTable)?;
        let long_len = u8::try_from(msb + 1).map_err(|_| Error::InvalidHuffmanTable)?;
        for (idx, slot) in lengths.iter_mut().enumerate() {
            *slot = if idx < short_count {
                short_len
            } else {
                long_len
            };
        }
        return Ok(lengths);
    }

    if encoding != 1 {
        return Err(Error::InvalidHuffmanTable);
    }

    // Read the small meta-Huffman table (33 symbols).
    let mut small_lengths = [0u8; ENCODED_TABLE_SIZE];
    let mut prev_sym = 4u32;
    for slot in &mut small_lengths {
        let changed = reader.read_bits(1)?;
        if changed == 0 {
            #[allow(clippy::cast_possible_truncation)]
            {
                *slot = prev_sym as u8;
            }
        } else {
            let mut k = reader.read_bits(3)?;
            if k >= prev_sym {
                k += 1;
                if k > 8 {
                    return Err(Error::InvalidHuffmanTable);
                }
            }
            #[allow(clippy::cast_possible_truncation)]
            {
                *slot = k as u8;
            }
            prev_sym = k;
        }
    }

    let small_table = HuffmanTable::build(&small_lengths)?;

    // Decode the full alphabet codeword lengths.
    let mut prev_len: u8 = 8;
    let mut i = 0usize;
    while i < alphabet_size {
        let sym = usize::from(small_table.decode(reader)?);
        match sym {
            ENCODED_TABLE_FILL => loop {
                lengths[i] = 0;
                i += 1;
                if (i & (fill_boundary - 1)) == 0 || i >= alphabet_size {
                    break;
                }
            },
            ENCODED_TABLE_ZERO_REPT => {
                let k = reader.read_bits(2)? as usize;
                let mut count = k + ZERO_REPT_MIN_COUNT;
                if k == 3 {
                    loop {
                        let extra = reader.read_bits(3)? as usize;
                        count = count.checked_add(extra).ok_or(Error::InvalidHuffmanTable)?;
                        let end = i.checked_add(count).ok_or(Error::InvalidHuffmanTable)?;
                        if end > alphabet_size || (i ^ end) >= fill_boundary {
                            return Err(Error::InvalidHuffmanTable);
                        }
                        if extra != 7 {
                            break;
                        }
                    }
                }
                let end = i.checked_add(count).ok_or(Error::InvalidHuffmanTable)?;
                if end > alphabet_size || (i ^ end) >= fill_boundary {
                    return Err(Error::InvalidHuffmanTable);
                }
                while i < end {
                    lengths[i] = 0;
                    i += 1;
                }
            }
            ENCODED_TABLE_PREV => {
                lengths[i] = prev_len;
                i += 1;
            }
            ENCODED_TABLE_ROW_0 => {
                if i < fill_boundary {
                    return Err(Error::InvalidHuffmanTable);
                }
                let val = lengths[i - fill_boundary];
                if val == 0 {
                    return Err(Error::InvalidHuffmanTable);
                }
                lengths[i] = val;
                prev_len = val;
                i += 1;
            }
            ENCODED_TABLE_ROW_1 => {
                if i < fill_boundary {
                    return Err(Error::InvalidHuffmanTable);
                }
                let val = lengths[i - fill_boundary]
                    .checked_add(1)
                    .ok_or(Error::InvalidHuffmanTable)?;
                if usize::from(val) > max_codeword_len {
                    return Err(Error::InvalidHuffmanTable);
                }
                lengths[i] = val;
                prev_len = val;
                i += 1;
            }
            other => {
                if other > max_codeword_len {
                    return Err(Error::InvalidHuffmanTable);
                }
                #[allow(clippy::cast_possible_truncation)]
                let val = other as u8;
                lengths[i] = val;
                if val != 0 {
                    prev_len = val;
                }
                i += 1;
            }
        }
    }

    Ok(lengths)
}

#[inline]
const fn reverse_bits(value: u32, bits: u32) -> u32 {
    if bits == 0 {
        return 0;
    }
    value.reverse_bits() >> (32 - bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverses_bits_accurately() {
        assert_eq!(reverse_bits(0b1010, 4), 0b0101);
        assert_eq!(reverse_bits(0b110, 3), 0b011);
        assert_eq!(reverse_bits(0b1, 1), 0b1);
    }

    #[test]
    fn builds_and_decodes_canonical_huffman() {
        // sym 0 -> "0" (1 bit), sym 1 -> "10" (2 bits), sym 2 -> "11" (2 bits)
        // Reversed LSB-first:
        // sym 0: 0
        // sym 1: 01 (read bit 0 = 1, bit 1 = 0 -> LSB-first bits are 1, 0 -> value 0b01)
        // sym 2: 11
        // Stream of [sym 0, sym 1, sym 2] -> bits LSB-first: 0, 1, 0, 1, 1 => 0b11010 = 0x1A
        let table = HuffmanTable::build(&[1, 2, 2]).expect("valid table");
        let data = [0b0001_1010u8];
        let mut reader = BitReader::new(&data, 5);
        assert_eq!(table.decode(&mut reader).expect("sym0"), 0);
        assert_eq!(table.decode(&mut reader).expect("sym1"), 1);
        assert_eq!(table.decode(&mut reader).expect("sym2"), 2);
        assert_eq!(reader.bits_consumed(), 5);
    }

    #[test]
    fn rejects_invalid_decode_length_table_parameters() {
        let data = [0u8; 8];
        let mut reader = BitReader::new(&data, 64);
        assert_eq!(
            decode_length_table(&mut reader, 16, 0, MAX_CODEWORD_LENGTH),
            Err(Error::InvalidHuffmanTable)
        );
        assert_eq!(
            decode_length_table(&mut reader, 16, 3, MAX_CODEWORD_LENGTH),
            Err(Error::InvalidHuffmanTable)
        );
        assert_eq!(
            decode_length_table(&mut reader, 0, 16, MAX_CODEWORD_LENGTH),
            Err(Error::InvalidHuffmanTable)
        );
    }
}
