//! Pure-Rust MS-XCA Plain LZ77 (`XPress8`) chunked decompressor for ABF files
//! with `ApplyCompression = true`.
//!
//! Implements the public Microsoft MS-XCA Section 2.4.4 Plain LZ77 algorithm.

use crate::error::{Error, Result};

/// Decompresses a chunked XPress8 (MS-XCA Plain LZ77) virtual file stream.
///
/// Each chunk begins with a 4-byte header: `(uncompressed_size: u16 LE, compressed_size: u16 LE)`.
pub fn decompress_chunked(input: &[u8], expected_size: Option<usize>) -> Result<Vec<u8>> {
    let initial_cap = expected_size.unwrap_or(input.len()).min(16 * 1024 * 1024);
    let mut out = Vec::with_capacity(initial_cap);
    let mut pos = 0usize;

    while pos < input.len() {
        let hdr_end = pos.checked_add(4).ok_or(Error::UnexpectedEof)?;
        let hdr = input.get(pos..hdr_end).ok_or(Error::UnexpectedEof)?;
        let uncomp_len = usize::from(u16::from_le_bytes([hdr[0], hdr[1]]));
        let comp_len = usize::from(u16::from_le_bytes([hdr[2], hdr[3]]));
        pos = hdr_end;

        let chunk_end = pos.checked_add(comp_len).ok_or(Error::UnexpectedEof)?;
        let chunk = input.get(pos..chunk_end).ok_or(Error::UnexpectedEof)?;
        pos = chunk_end;

        if comp_len == uncomp_len {
            out.extend_from_slice(chunk);
        } else {
            decompress_lz77_chunk(chunk, uncomp_len, &mut out)?;
        }
    }

    if let Some(expected) = expected_size
        && out.len() != expected
    {
        return Err(Error::InvalidHeader(format!(
            "XPress8 decompressed size mismatch: expected {expected}, got {}",
            out.len()
        )));
    }

    Ok(out)
}

fn decompress_lz77_chunk(src: &[u8], uncomp_len: usize, out: &mut Vec<u8>) -> Result<()> {
    let start_len = out.len();
    let target_len = start_len
        .checked_add(uncomp_len)
        .ok_or_else(|| Error::InvalidHeader("XPress8 output length overflow".into()))?;
    out.reserve(uncomp_len);

    let mut pos = 0usize;
    let mut indicator = 0u32;
    let mut indicator_bits = 0u32;
    let mut nibble_byte: Option<u8> = None;

    while out.len() < target_len {
        if indicator_bits == 0 {
            let ind_end = pos.checked_add(4).ok_or(Error::UnexpectedEof)?;
            let bytes: [u8; 4] = src
                .get(pos..ind_end)
                .ok_or(Error::UnexpectedEof)?
                .try_into()
                .map_err(|_| Error::UnexpectedEof)?;
            pos = ind_end;
            indicator = u32::from_le_bytes(bytes);
            indicator_bits = 32;
        }

        indicator_bits -= 1;
        let is_match = (indicator & 0x8000_0000) != 0;
        indicator <<= 1;

        if !is_match {
            let byte = *src.get(pos).ok_or(Error::UnexpectedEof)?;
            pos += 1;
            out.push(byte);
            continue;
        }

        let match_end = pos.checked_add(2).ok_or(Error::UnexpectedEof)?;
        let match_bytes = src.get(pos..match_end).ok_or(Error::UnexpectedEof)?;
        pos = match_end;
        let match_word = u16::from_le_bytes([match_bytes[0], match_bytes[1]]);
        let offset = usize::from(match_word >> 3) + 1;
        let mut length = usize::from(match_word & 7);

        if length == 7 {
            let nibble = if let Some(saved) = nibble_byte.take() {
                usize::from(saved >> 4)
            } else {
                let b = *src.get(pos).ok_or(Error::UnexpectedEof)?;
                pos += 1;
                nibble_byte = Some(b);
                usize::from(b & 0x0F)
            };

            if nibble < 15 {
                length += nibble;
            } else {
                let extra = *src.get(pos).ok_or(Error::UnexpectedEof)?;
                pos += 1;
                if extra < 255 {
                    length += 15 + usize::from(extra);
                } else {
                    let len16_end = pos.checked_add(2).ok_or(Error::UnexpectedEof)?;
                    let len16_bytes = src.get(pos..len16_end).ok_or(Error::UnexpectedEof)?;
                    pos = len16_end;
                    let len16 = usize::from(u16::from_le_bytes([len16_bytes[0], len16_bytes[1]]));
                    if len16 != 0 {
                        length = len16;
                    } else {
                        let len32_end = pos.checked_add(4).ok_or(Error::UnexpectedEof)?;
                        let len32_bytes: [u8; 4] = src
                            .get(pos..len32_end)
                            .ok_or(Error::UnexpectedEof)?
                            .try_into()
                            .map_err(|_| Error::UnexpectedEof)?;
                        pos = len32_end;
                        length = u32::from_le_bytes(len32_bytes) as usize;
                    }
                }
            }
        }

        length = length
            .checked_add(3)
            .ok_or_else(|| Error::InvalidHeader("XPress8 match length overflow".into()))?;

        let chunk_written = out.len() - start_len;
        if offset > chunk_written {
            return Err(Error::InvalidHeader(format!(
                "XPress8 match offset {offset} exceeds chunk history {chunk_written}"
            )));
        }
        let end = out
            .len()
            .checked_add(length)
            .ok_or_else(|| Error::InvalidHeader("XPress8 match end overflow".into()))?;
        if end > target_len {
            return Err(Error::InvalidHeader(
                "XPress8 match exceeds declared uncompressed chunk size".into(),
            ));
        }

        for _ in 0..length {
            let src_idx = out.len() - offset;
            let b = out[src_idx];
            out.push(b);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_uncompressed_and_rle_match_chunks() {
        // Stored chunk: uncomp=5, comp=5, payload="hello"
        let mut stored = Vec::new();
        stored.extend_from_slice(&5u16.to_le_bytes());
        stored.extend_from_slice(&5u16.to_le_bytes());
        stored.extend_from_slice(b"hello");
        assert_eq!(
            decompress_chunked(&stored, Some(5)).expect("stored"),
            b"hello"
        );

        // Compressed chunk: literal 'A', then match offset=1 length=5 (encoded length field 2 -> +3=5) -> "AAAAAA"
        let mut comp = Vec::new();
        // indicator: bit31=0 (literal), bit30=1 (match) => 0x4000_0000
        let mut payload = Vec::new();
        payload.extend_from_slice(&0x4000_0000u32.to_le_bytes());
        payload.push(b'A');
        // match_word: ((offset - 1) << 3) | (length - 3) = (0 << 3) | 2 = 2
        payload.extend_from_slice(&2u16.to_le_bytes());

        comp.extend_from_slice(&6u16.to_le_bytes());
        comp.extend_from_slice(&u16::try_from(payload.len()).expect("len").to_le_bytes());
        comp.extend_from_slice(&payload);
        assert_eq!(
            decompress_chunked(&comp, Some(6)).expect("match"),
            b"AAAAAA"
        );
    }

    #[test]
    fn rejects_truncated_and_oob_backreference_chunks() {
        // Truncated header
        assert!(matches!(
            decompress_chunked(&[1, 2], None),
            Err(Error::UnexpectedEof)
        ));
        // Truncated chunk payload
        assert!(matches!(
            decompress_chunked(&[10, 0, 10, 0, 1, 2], None),
            Err(Error::UnexpectedEof)
        ));
        // Out-of-bounds match offset on first symbol
        let mut bad = Vec::new();
        let mut payload = Vec::new();
        payload.extend_from_slice(&0x8000_0000u32.to_le_bytes());
        payload.extend_from_slice(&0u16.to_le_bytes()); // offset=1 when history=0
        bad.extend_from_slice(&4u16.to_le_bytes());
        bad.extend_from_slice(&u16::try_from(payload.len()).expect("len").to_le_bytes());
        bad.extend_from_slice(&payload);
        assert!(matches!(
            decompress_chunked(&bad, None),
            Err(Error::InvalidHeader(_))
        ));
    }
}
