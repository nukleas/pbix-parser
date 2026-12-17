//! `.dictionary` hash-encoded numeric and string dictionary decoder.
//!
//! Reference: Microsoft MS-XLDM §2.7 and MIT-licensed `PBIXRay` (`dictionary.py`).

use std::collections::HashMap;

use crate::error::{Error, Result};
use crate::huffman::decode_compressed_string_page;

const STRING_STORE_BEGIN: &[u8; 4] = &[0xDD, 0xCC, 0xBB, 0xAA];
const STRING_STORE_END: &[u8; 4] = &[0xCD, 0xAB, 0xCD, 0xAB];
const HUFFMAN_CHARSET_BASED: u32 = 0x000A_BA91;
const HUFFMAN_GENERAL: u32 = 0x000A_BA92;

/// Decoded VertiPaq column dictionary values ordered starting at `XM_FIRST_DATA_ID` (`3`).
#[derive(Debug, Clone, PartialEq)]
pub enum Dictionary {
    /// Integer dictionary entries (`xm_type_long`).
    Int64(Vec<i64>),
    /// Floating-point dictionary entries (`xm_type_real`).
    Float64(Vec<f64>),
    /// String dictionary entries (`xm_type_string`, uncompressed or Huffman-decoded).
    String(Vec<String>),
}

impl Dictionary {
    /// Parses a binary `.dictionary` stream.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut cur = Cursor::new(bytes);
        let dict_type = cur.read_i32_le()?;
        // Skip HashInfo (6 x i32 = 24 bytes).
        cur.skip(24)?;

        match dict_type {
            0 => {
                // xm_type_long
                let num_values = usize::try_from(cur.read_u64_le()?)
                    .map_err(|_| Error::Malformed("dictionary num_values overflow".into()))?;
                let elem_size = cur.read_u32_le()?;
                let elem_bytes = match elem_size {
                    4 => 4usize,
                    8 => 8usize,
                    other => {
                        return Err(Error::Malformed(format!(
                            "unsupported long dictionary element_size: {other}"
                        )));
                    }
                };
                let max_possible = cur.remaining() / elem_bytes;
                if num_values > max_possible {
                    return Err(Error::UnexpectedEof);
                }
                let mut vals = Vec::with_capacity(num_values);
                if elem_bytes == 4 {
                    for _ in 0..num_values {
                        vals.push(i64::from(cur.read_i32_le()?));
                    }
                } else {
                    for _ in 0..num_values {
                        vals.push(cur.read_i64_le()?);
                    }
                }
                Ok(Self::Int64(vals))
            }
            1 => {
                // xm_type_real
                let num_values = usize::try_from(cur.read_u64_le()?)
                    .map_err(|_| Error::Malformed("dictionary num_values overflow".into()))?;
                let elem_size = cur.read_u32_le()?;
                if elem_size != 8 {
                    return Err(Error::Malformed(format!(
                        "unsupported real dictionary element_size: {elem_size}"
                    )));
                }
                if num_values > cur.remaining() / 8 {
                    return Err(Error::UnexpectedEof);
                }
                let mut vals = Vec::with_capacity(num_values);
                for _ in 0..num_values {
                    vals.push(cur.read_f64_le()?);
                }
                Ok(Self::Float64(vals))
            }
            2 => {
                // xm_type_string
                parse_string_dictionary(&mut cur)
            }
            other => Err(Error::Malformed(format!(
                "unsupported dictionary_type: {other}"
            ))),
        }
    }
}

enum RawStringPage<'a> {
    Uncompressed(Vec<String>),
    Compressed {
        total_bits: u32,
        is_general: bool,
        charset_byte: u8,
        encode_array: [u8; 128],
        buffer: &'a [u8],
    },
}

#[allow(clippy::too_many_lines)]
fn parse_string_dictionary(cur: &mut Cursor<'_>) -> Result<Dictionary> {
    // PageLayout: store_string_count(i64) + f_store_compressed(i8) + store_longest_string(i64) + store_page_count(i64)
    let _store_string_count = cur.read_i64_le()?;
    let _f_store_compressed = cur.read_u8()?;
    let _store_longest_string = cur.read_i64_le()?;
    let page_count_i64 = cur.read_i64_le()?;
    let page_count = usize::try_from(page_count_i64)
        .map_err(|_| Error::Malformed(format!("negative store_page_count: {page_count_i64}")))?;
    // Each string page header + begin/end markers consumes at least 34 bytes.
    if page_count > cur.remaining() / 34 {
        return Err(Error::UnexpectedEof);
    }

    let mut raw_pages = Vec::with_capacity(page_count);
    for _ in 0..page_count {
        let _page_mask = cur.read_u64_le()?;
        let _page_contains_nulls = cur.read_u8()?;
        let _page_start_index = cur.read_u64_le()?;
        let _page_string_count = cur.read_u64_le()?;
        let page_compressed = cur.read_u8()?;

        let begin = cur.read_bytes(4)?;
        if begin != STRING_STORE_BEGIN {
            return Err(Error::Malformed(
                "missing dictionary string store begin mark".into(),
            ));
        }

        let page = if page_compressed == 0 {
            let _remaining = cur.read_u64_le()?;
            let used_chars = usize::try_from(cur.read_u64_le()?)
                .map_err(|_| Error::Malformed("buffer_used_characters overflow".into()))?;
            let alloc_size = usize::try_from(cur.read_u64_le()?)
                .map_err(|_| Error::Malformed("allocation_size overflow".into()))?;
            let used_bytes_len = used_chars
                .checked_mul(2)
                .ok_or_else(|| Error::Malformed("UTF-16LE used byte len overflow".into()))?;
            if used_bytes_len > alloc_size {
                return Err(Error::Malformed(
                    "used string bytes exceed page allocation_size".into(),
                ));
            }
            let used_bytes = cur.read_bytes(used_bytes_len)?;
            cur.skip(alloc_size - used_bytes_len)?;

            let units: Vec<u16> = used_bytes
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_le_bytes)
                .collect();
            let text = String::from_utf16_lossy(&units);
            let mut parts: Vec<String> = text.split('\0').map(ToOwned::to_owned).collect();
            // Drop trailing empty entry after final NUL terminator.
            if !parts.is_empty() {
                parts.pop();
            }
            RawStringPage::Uncompressed(parts)
        } else {
            let store_total_bits = cur.read_u32_le()?;
            let charset_type = cur.read_u32_le()?;
            let comp_buf_len = usize::try_from(cur.read_u64_le()?)
                .map_err(|_| Error::Malformed("compressed_string_buffer length overflow".into()))?;
            let charset_byte = if charset_type == HUFFMAN_CHARSET_BASED {
                cur.read_u8()?
            } else {
                0
            };
            let _ui_decode_bits = cur.read_u32_le()?;
            let enc_slice = cur.read_bytes(128)?;
            let mut encode_array = [0u8; 128];
            encode_array.copy_from_slice(enc_slice);
            let _ui64_buf_size = cur.read_u64_le()?;
            let buffer = cur.read_bytes(comp_buf_len)?;

            RawStringPage::Compressed {
                total_bits: store_total_bits,
                is_general: charset_type == HUFFMAN_GENERAL,
                charset_byte,
                encode_array,
                buffer,
            }
        };

        let end = cur.read_bytes(4)?;
        if end != STRING_STORE_END {
            return Err(Error::Malformed(
                "missing dictionary string store end mark".into(),
            ));
        }
        raw_pages.push(page);
    }

    // Read DictionaryRecordHandlesVector (maps page_id -> ordered bit offsets).
    let handle_count = usize::try_from(cur.read_u64_le()?)
        .map_err(|_| Error::Malformed("record handles count overflow".into()))?;
    let handle_elem_size = cur.read_u32_le()?;
    if handle_elem_size != 8 {
        return Err(Error::Malformed(format!(
            "unexpected record handle element size: {handle_elem_size}"
        )));
    }
    let mut offsets_by_page: HashMap<usize, Vec<u32>> = HashMap::new();
    for _ in 0..handle_count {
        let bit_or_byte_offset = cur.read_u32_le()?;
        let page_id = cur.read_u32_le()? as usize;
        offsets_by_page
            .entry(page_id)
            .or_default()
            .push(bit_or_byte_offset);
    }

    let mut all_strings = Vec::new();
    for (page_id, page) in raw_pages.into_iter().enumerate() {
        match page {
            RawStringPage::Uncompressed(mut strs) => all_strings.append(&mut strs),
            RawStringPage::Compressed {
                total_bits,
                is_general,
                charset_byte,
                encode_array,
                buffer,
            } => {
                if let Some(offsets) = offsets_by_page.get(&page_id) {
                    let mut decoded = decode_compressed_string_page(
                        buffer,
                        &encode_array,
                        offsets,
                        total_bits,
                        is_general,
                        charset_byte,
                    )?;
                    all_strings.append(&mut decoded);
                }
            }
        }
    }

    Ok(Dictionary::String(all_strings))
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    const fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    const fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(len).ok_or(Error::UnexpectedEof)?;
        let slice = self.data.get(self.pos..end).ok_or(Error::UnexpectedEof)?;
        self.pos = end;
        Ok(slice)
    }

    fn skip(&mut self, len: usize) -> Result<()> {
        let _ = self.read_bytes(len)?;
        Ok(())
    }

    fn read_u8(&mut self) -> Result<u8> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u32_le(&mut self) -> Result<u32> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_i32_le(&mut self) -> Result<i32> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_u64_le(&mut self) -> Result<u64> {
        let b = self.read_bytes(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn read_i64_le(&mut self) -> Result<i64> {
        let b = self.read_bytes(8)?;
        Ok(i64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn read_f64_le(&mut self) -> Result<f64> {
        let b = self.read_bytes(8)?;
        Ok(f64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_oom_num_values_and_invalid_dictionary_type() {
        // Huge num_values on a tiny buffer must return UnexpectedEof without allocating.
        let mut buf = Vec::new();
        buf.extend_from_slice(&0i32.to_le_bytes()); // xm_type_long
        buf.extend_from_slice(&[0u8; 24]); // HashInfo
        buf.extend_from_slice(&u64::MAX.to_le_bytes()); // malicious num_values
        buf.extend_from_slice(&8u32.to_le_bytes()); // elem_size
        assert!(matches!(Dictionary::parse(&buf), Err(Error::UnexpectedEof)));

        // Unsupported dictionary type.
        let mut bad_type = vec![0u8; 28];
        bad_type[0..4].copy_from_slice(&99i32.to_le_bytes());
        assert!(matches!(
            Dictionary::parse(&bad_type),
            Err(Error::Malformed(_))
        ));
    }

    #[test]
    fn parses_int64_and_float64_dictionaries() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&0i32.to_le_bytes());
        buf.extend_from_slice(&[0u8; 24]);
        buf.extend_from_slice(&2u64.to_le_bytes());
        buf.extend_from_slice(&4u32.to_le_bytes());
        buf.extend_from_slice(&42i32.to_le_bytes());
        buf.extend_from_slice(&(-7i32).to_le_bytes());
        assert_eq!(
            Dictionary::parse(&buf).expect("int64 dict"),
            Dictionary::Int64(vec![42, -7])
        );

        let mut fbuf = Vec::new();
        fbuf.extend_from_slice(&1i32.to_le_bytes());
        fbuf.extend_from_slice(&[0u8; 24]);
        fbuf.extend_from_slice(&1u64.to_le_bytes());
        fbuf.extend_from_slice(&8u32.to_le_bytes());
        fbuf.extend_from_slice(&3.5f64.to_le_bytes());
        assert_eq!(
            Dictionary::parse(&fbuf).expect("f64 dict"),
            Dictionary::Float64(vec![3.5])
        );
    }
}
