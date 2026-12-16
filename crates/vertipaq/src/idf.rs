//! `.idf` hybrid run-length encoding (RLE) + bit-packed vector decoder.
//!
//! Reference: Microsoft MS-XLDM and MIT-licensed `PBIXRay` (`idf.py`, `vertipaq_decoder.py`).

use crate::error::{Error, Result};
use crate::idfmeta::SegmentMeta;

/// VertiPaq reserved data ID representing SQL `NULL` / DAX `BLANK()`.
pub const XM_DATA_ID_NULL: i64 = 2;

/// First real non-null VertiPaq dictionary data ID (`XM_DATA_ID_NULL + 1`).
pub const XM_FIRST_DATA_ID: i64 = 3;

/// Maximum permitted rows in a single VertiPaq segment (64M; standard SSAS segments are 8M-16M).
const MAX_SEGMENT_ROWS: usize = 64 * 1024 * 1024;

/// A single RLE entry in a VertiPaq `.idf` primary segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RleEntry {
    /// Repeated data ID, or sentinel where `data_value + bit_packed_offset == 0xFFFF_FFFF`.
    pub data_value: u32,
    /// Number of rows covered by this entry.
    pub repeat_value: u32,
}

/// Raw parsed `.idf` segment (primary RLE runs + bit-packed 64-bit word subsegment).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawIdfSegment {
    /// Primary RLE entries.
    pub primary_segment: Vec<RleEntry>,
    /// Bit-packed 64-bit little-endian words.
    pub sub_segment_words: Vec<u64>,
}

/// Parses all raw segments from a binary `.idf` buffer.
pub fn parse_idf_segments(bytes: &[u8]) -> Result<Vec<RawIdfSegment>> {
    let mut pos = 0usize;
    let mut segments = Vec::new();

    while pos < bytes.len() {
        let primary_count = usize::try_from(read_u64_le(bytes, &mut pos)?)
            .map_err(|_| Error::Malformed("primary_segment_size overflow".into()))?;
        let primary_bytes = primary_count
            .checked_mul(8)
            .ok_or_else(|| Error::Malformed("primary_segment byte length overflow".into()))?;
        let end = pos.checked_add(primary_bytes).ok_or(Error::UnexpectedEof)?;
        if end > bytes.len() {
            return Err(Error::UnexpectedEof);
        }

        let mut primary_segment = Vec::with_capacity(primary_count);
        for _ in 0..primary_count {
            let data_value = read_u32_le(bytes, &mut pos)?;
            let repeat_value = read_u32_le(bytes, &mut pos)?;
            primary_segment.push(RleEntry {
                data_value,
                repeat_value,
            });
        }

        let sub_word_count = usize::try_from(read_u64_le(bytes, &mut pos)?)
            .map_err(|_| Error::Malformed("sub_segment_size overflow".into()))?;
        let sub_bytes = sub_word_count
            .checked_mul(8)
            .ok_or_else(|| Error::Malformed("sub_segment byte length overflow".into()))?;
        let sub_end = pos.checked_add(sub_bytes).ok_or(Error::UnexpectedEof)?;
        if sub_end > bytes.len() {
            return Err(Error::UnexpectedEof);
        }

        let mut sub_segment_words = Vec::with_capacity(sub_word_count);
        for _ in 0..sub_word_count {
            sub_segment_words.push(read_u64_le(bytes, &mut pos)?);
        }

        segments.push(RawIdfSegment {
            primary_segment,
            sub_segment_words,
        });
    }

    Ok(segments)
}

/// Decodes one `.idf` segment into raw `i64` data IDs using its companion [`SegmentMeta`].
pub fn decode_segment(segment: &RawIdfSegment, meta: &SegmentMeta) -> Result<Vec<i64>> {
    let base_min_id = if meta.has_nulls {
        XM_DATA_ID_NULL
    } else {
        i64::from(meta.min_data_id)
    };

    // Cap per-entry repeats by `meta.records` to protect against trailing padding/stale slots.
    let cap = usize::try_from(meta.records).unwrap_or(usize::MAX);
    let mut acc = 0usize;
    let mut per_entry = Vec::with_capacity(segment.primary_segment.len());
    for entry in &segment.primary_segment {
        if cap > 0 && acc >= cap {
            per_entry.push(0usize);
            continue;
        }
        let mut rv = entry.repeat_value as usize;
        if cap > 0 && acc.saturating_add(rv) > cap {
            rv = cap - acc;
        }
        per_entry.push(rv);
        acc = acc
            .checked_add(rv)
            .ok_or_else(|| Error::Malformed("segment row count overflow".into()))?;
        if acc > MAX_SEGMENT_ROWS {
            return Err(Error::Malformed(format!(
                "segment row count {acc} exceeds safety ceiling {MAX_SEGMENT_ROWS}"
            )));
        }
    }

    let bitpacked = unpack_bitpacked_subsegment(
        &segment.sub_segment_words,
        meta.bit_width,
        meta.count_bit_packed,
        base_min_id,
    )?;

    let mut out = Vec::with_capacity(acc.min(1024 * 1024));
    let mut bp_offset = 0usize;

    for (entry, count) in segment.primary_segment.iter().zip(per_entry) {
        if count == 0 {
            continue;
        }
        let sentinel_sum = u64::from(entry.data_value).saturating_add(bp_offset as u64);
        if sentinel_sum == u64::from(u32::MAX) {
            let end = bp_offset
                .checked_add(count)
                .ok_or_else(|| Error::Malformed("bitpacked offset overflow".into()))?;
            let slice = bitpacked.get(bp_offset..end).ok_or_else(|| {
                Error::Malformed(format!(
                    "bitpacked subsegment too short: need {end}, have {}",
                    bitpacked.len()
                ))
            })?;
            out.extend_from_slice(slice);
            bp_offset = end;
        } else {
            out.resize(out.len() + count, i64::from(entry.data_value));
        }
    }

    Ok(out)
}

fn unpack_bitpacked_subsegment(
    words: &[u64],
    bit_width: u32,
    count_bit_packed: u64,
    base_min_id: i64,
) -> Result<Vec<i64>> {
    let entries = usize::try_from(count_bit_packed)
        .map_err(|_| Error::Malformed("count_bit_packed overflow".into()))?;
    if entries == 0 || bit_width == 0 || words.is_empty() {
        return Ok(Vec::new());
    }
    if bit_width > 64 {
        return Err(Error::Malformed(format!(
            "invalid VertiPaq bit_width: {bit_width}"
        )));
    }
    if words.len() == 1 && words[0] == 0 {
        if entries > MAX_SEGMENT_ROWS {
            return Err(Error::Malformed(format!(
                "count_bit_packed {entries} exceeds safety ceiling {MAX_SEGMENT_ROWS}"
            )));
        }
        return Ok(vec![base_min_id; entries]);
    }

    let values_per_word = 64 / bit_width;
    let mask = if bit_width == 64 {
        u64::MAX
    } else {
        (1u64 << bit_width) - 1
    };

    let mut values = Vec::with_capacity(words.len().saturating_mul(values_per_word as usize));
    for &word in words {
        for slot in 0..values_per_word {
            let shift = slot * bit_width;
            #[allow(clippy::cast_possible_wrap)]
            let raw = ((word >> shift) & mask) as i64;
            let val = raw
                .checked_add(base_min_id)
                .ok_or_else(|| Error::Malformed("bitpacked data ID overflow".into()))?;
            values.push(val);
        }
    }
    Ok(values)
}

fn read_u32_le(buf: &[u8], pos: &mut usize) -> Result<u32> {
    let end = pos.checked_add(4).ok_or(Error::UnexpectedEof)?;
    let s = buf.get(*pos..end).ok_or(Error::UnexpectedEof)?;
    *pos = end;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64_le(buf: &[u8], pos: &mut usize) -> Result<u64> {
    let end = pos.checked_add(8).ok_or(Error::UnexpectedEof)?;
    let s = buf.get(*pos..end).ok_or(Error::UnexpectedEof)?;
    *pos = end;
    Ok(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}
