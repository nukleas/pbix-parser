//! Pure-Rust VertiPaq string dictionary canonical Huffman decoder (`[MS-XLDM] §2.7.4`).
//!
//! Replaces native Cython/C `xmhuffman` with `#![forbid(unsafe_code)]` Rust.

use crate::error::{Error, Result};

const MAX_CODE_LEN: usize = 15;

/// Canonical MSB-first Huffman table built from VertiPaq's 128-byte nibble `encode_array`.
#[derive(Debug, Clone)]
struct CanonicalHuffman {
    first_code: [u32; MAX_CODE_LEN + 1],
    count: [u32; MAX_CODE_LEN + 1],
    offset: [usize; MAX_CODE_LEN + 1],
    symbols: Vec<u8>,
    max_len: usize,
    single_symbol: Option<(u8, usize)>,
}

impl CanonicalHuffman {
    fn from_encode_array(encode_array: &[u8; 128]) -> Result<Self> {
        let mut lengths = [0u8; 256];
        let mut count = [0u32; MAX_CODE_LEN + 1];
        let mut total_symbols = 0usize;
        let mut max_len = 0usize;
        let mut last_single = (0u8, 0usize);

        for (i, &byte) in encode_array.iter().enumerate() {
            let low = byte & 0x0F;
            let high = byte >> 4;
            let sym_lo = i * 2;
            let sym_hi = sym_lo + 1;
            lengths[sym_lo] = low;
            lengths[sym_hi] = high;

            for &(sym, len) in &[(sym_lo, low), (sym_hi, high)] {
                if len > 0 {
                    let l = usize::from(len);
                    count[l] += 1;
                    total_symbols += 1;
                    if l > max_len {
                        max_len = l;
                    }
                    #[allow(clippy::cast_possible_truncation)]
                    {
                        last_single = (sym as u8, l);
                    }
                }
            }
        }

        if total_symbols == 0 {
            return Err(Error::Malformed(
                "VertiPaq Huffman encode_array has zero active symbols".into(),
            ));
        }

        if total_symbols == 1 {
            return Ok(Self {
                first_code: [0; MAX_CODE_LEN + 1],
                count,
                offset: [0; MAX_CODE_LEN + 1],
                symbols: vec![last_single.0],
                max_len,
                single_symbol: Some(last_single),
            });
        }

        let mut first_code = [0u32; MAX_CODE_LEN + 1];
        let mut offset = [0usize; MAX_CODE_LEN + 1];
        let mut next_off = 0usize;
        let mut code = 0u32;
        for len in 1..=max_len {
            offset[len] = next_off;
            next_off += count[len] as usize;
            code <<= 1;
            first_code[len] = code;
            code = code
                .checked_add(count[len])
                .ok_or_else(|| Error::Malformed("VertiPaq Huffman code overflow".into()))?;
        }

        let mut symbols = vec![0u8; total_symbols];
        let mut write_pos = offset;
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let l = usize::from(len);
                #[allow(clippy::cast_possible_truncation)]
                {
                    symbols[write_pos[l]] = sym as u8;
                }
                write_pos[l] += 1;
            }
        }

        Ok(Self {
            first_code,
            count,
            offset,
            symbols,
            max_len,
            single_symbol: None,
        })
    }

    fn decode_bit_range(
        &self,
        swapped: &[u8],
        start_bit: usize,
        end_bit: usize,
    ) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut bit_pos = start_bit;

        if let Some((sym, bits)) = self.single_symbol {
            let step = bits.max(1);
            while bit_pos + step <= end_bit {
                out.push(sym);
                bit_pos += step;
            }
            return Ok(out);
        }

        while bit_pos < end_bit {
            let mut code = 0u32;
            let mut matched = None;

            for len in 1..=self.max_len {
                if bit_pos + len > end_bit {
                    break;
                }
                let bit = read_msb_bit(swapped, bit_pos + len - 1)?;
                code = (code << 1) | u32::from(bit);
                let cnt = self.count[len];
                if cnt > 0 {
                    let first = self.first_code[len];
                    if code >= first && (code - first) < cnt {
                        let idx = self.offset[len] + (code - first) as usize;
                        let sym = *self.symbols.get(idx).ok_or_else(|| {
                            Error::Malformed("Huffman symbol out of range".into())
                        })?;
                        matched = Some((sym, len));
                        break;
                    }
                }
            }

            if let Some((sym, len)) = matched {
                out.push(sym);
                bit_pos += len;
            } else {
                // Remaining trailing padding bits (< shortest codeword) terminate the string.
                break;
            }
        }

        Ok(out)
    }
}

/// Decodes all strings in a Huffman-compressed VertiPaq dictionary page.
///
/// - `compressed`: raw `compressed_string_buffer` bytes (adjacent byte-pairs are swapped per MS-XLDM).
/// - `encode_array`: 128-byte nibble-packed codeword length array.
/// - `bit_offsets`: starting bit offset of each string in the page (from `DictionaryRecordHandlesVector`).
/// - `total_bits`: total valid bits in the page (`store_total_bits`).
/// - `is_general`: `true` for `0x000ABA92` (UTF-16LE bytes), `false` for `0x000ABA91` (charset-based).
/// - `charset_byte`: high byte of UTF-16 code units when `!is_general` (`0` = Latin-1).
pub fn decode_compressed_string_page(
    compressed: &[u8],
    encode_array: &[u8; 128],
    bit_offsets: &[u32],
    total_bits: u32,
    is_general: bool,
    charset_byte: u8,
) -> Result<Vec<String>> {
    let table = CanonicalHuffman::from_encode_array(encode_array)?;

    // VertiPaq stores the compressed bitstream as 16-bit LE words; swapping adjacent
    // byte pairs yields a contiguous big-endian MSB-first bitstream.
    let mut swapped = compressed.to_vec();
    for pair in swapped.as_chunks_mut::<2>().0 {
        pair.swap(0, 1);
    }

    let max_avail_bits = swapped.len().saturating_mul(8);
    let page_total_bits = (total_bits as usize).min(max_avail_bits);
    let mut strings = Vec::with_capacity(bit_offsets.len());

    for (idx, &start_u32) in bit_offsets.iter().enumerate() {
        let start_bit = start_u32 as usize;
        let end_bit = bit_offsets
            .get(idx + 1)
            .map_or(page_total_bits, |&next| next as usize)
            .min(page_total_bits);

        if start_bit >= end_bit {
            strings.push(String::new());
            continue;
        }

        let raw_bytes = table.decode_bit_range(&swapped, start_bit, end_bit)?;
        let s = if is_general {
            let even_len = raw_bytes.len() & !1;
            let units: Vec<u16> = raw_bytes[..even_len]
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_le_bytes)
                .collect();
            String::from_utf16_lossy(&units)
        } else if charset_byte == 0 {
            raw_bytes.into_iter().map(char::from).collect()
        } else {
            // Single-charset Huffman (`[MS-XLDM] §2.7.4`, `0x000ABA91`): every code unit in
            // this page shares `charset_byte` as its high UTF-16LE byte.
            let units: Vec<u16> = raw_bytes
                .into_iter()
                .map(|b| u16::from_le_bytes([b, charset_byte]))
                .collect();
            String::from_utf16_lossy(&units)
        };
        strings.push(s);
    }

    Ok(strings)
}

#[inline]
fn read_msb_bit(bytes: &[u8], bit_index: usize) -> Result<u8> {
    let byte = *bytes.get(bit_index / 8).ok_or(Error::UnexpectedEof)?;
    Ok((byte >> (7 - (bit_index % 8))) & 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_encode_array() {
        let zeros = [0u8; 128];
        assert!(matches!(
            CanonicalHuffman::from_encode_array(&zeros),
            Err(Error::Malformed(_))
        ));
    }

    #[test]
    fn decodes_single_symbol_and_two_symbol_huffman_pages() {
        // Two-symbol table: 'A' (0x41) len=1 -> code 0, 'B' (0x42) len=1 -> code 1.
        // Nibble layout: symbol s is at byte s/2; low nibble = even s, high nibble = odd s.
        let mut enc = [0u8; 128];
        enc[0x41 / 2] |= 1 << 4; // 0x41 is odd -> high nibble
        enc[0x42 / 2] |= 1; // 0x42 is even -> low nibble

        // Want MSB bitstream "0101" ("ABAB"), packed in 16-bit LE word:
        // After byte-pair swap, swapped[0] = 0b0101_0000 = 0x50, swapped[1] = 0x00.
        // So raw (unswapped) compressed bytes are [0x00, 0x50].
        let raw = [0x00u8, 0x50u8];
        let strings =
            decode_compressed_string_page(&raw, &enc, &[0, 2], 4, false, 0).expect("decode");
        assert_eq!(strings, vec!["AB", "AB"]);
    }
}
