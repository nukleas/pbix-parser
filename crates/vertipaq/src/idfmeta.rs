//! `.idfmeta` segment metadata parser (bit widths, min/max, nullability, row counts).
//!
//! Reference: Microsoft MS-XLDM and MIT-licensed `PBIXRay` (`idfmeta.py`).

use crate::error::{Error, Result};

const CP_OPEN: &[u8; 6] = b"<1:CP\0";
const CP_CLOSE: &[u8; 6] = b"CP:1>\0";
const CS_OPEN: &[u8; 6] = b"<1:CS\0";
const CS_CLOSE: &[u8; 6] = b"CS:1>\0";
const SS_OPEN: &[u8; 6] = b"<1:SS\0";
const SS_CLOSE: &[u8; 6] = b"SS:1>\0";

const HYBRID_RLE_CLASS: u32 = 703_066;

/// Parsed metadata for a single VertiPaq `.idf` column segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentMeta {
    /// Total rows in this segment (`CS.records`).
    pub records: u64,
    /// Base ID stored in the segment header.
    pub base_id: u64,
    /// Primary compression class ID.
    pub compression_class: u32,
    /// Sub-compression class ID (used by Hybrid RLE `703066`).
    pub sub_compression_class: u32,
    /// Derived bit width for packed indices (`0` if pure RLE / non-bit-packed).
    pub bit_width: u32,
    /// Minimum non-null data ID in this segment (`SS.min_data_id`).
    pub min_data_id: u32,
    /// Maximum data ID in this segment (`SS.max_data_id`).
    pub max_data_id: u32,
    /// Row count declared in sub-segment statistics (`SS.row_count`).
    pub row_count: u64,
    /// Whether this segment contains null/blank values (`SS.has_nulls != 0`).
    pub has_nulls: bool,
    /// Number of bit-packed values stored in the sub-segment (`0` if no subsegment).
    pub count_bit_packed: u64,
}

/// Parsed `.idfmeta` file describing all segments of a column partition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdfMeta {
    /// Ordered per-segment metadata descriptors.
    pub segments: Vec<SegmentMeta>,
}

impl IdfMeta {
    /// Parses a binary `.idfmeta` buffer.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut cur = Cursor::new(bytes);
        cur.expect_tag(CP_OPEN, "CP open tag")?;
        let num_segments = usize::try_from(cur.read_u64_le()?)
            .map_err(|_| Error::Malformed("num_segments overflow".into()))?;
        let mut segments = Vec::with_capacity(num_segments.min(1024));
        for _ in 0..num_segments {
            segments.push(parse_cs_element(&mut cur)?);
        }
        cur.expect_tag(CP_CLOSE, "CP close tag")?;
        Ok(Self { segments })
    }
}

fn parse_cs_element(cur: &mut Cursor<'_>) -> Result<SegmentMeta> {
    cur.expect_tag(CS_OPEN, "CS open tag")?;
    let records = cur.read_u64_le()?;
    let base_id = cur.read_u64_le()?;
    let compression_class = cur.read_u32_le()?;
    let sub_compression_class = cur.read_u32_le()?;

    if compression_class == HYBRID_RLE_CLASS {
        // RleFacetData: bookmark_bits(8) + storage_alloc_size(8) + storage_used_size(8) + needs_resizing(1)
        cur.skip(25)?;
    }

    let _first_run_value = cur.read_u32_le()?;

    // SsElement
    cur.expect_tag(SS_OPEN, "SS open tag")?;
    let _distinct_states = cur.read_u64_le()?;
    let min_data_id = cur.read_u32_le()?;
    let max_data_id = cur.read_u32_le()?;
    let _orig_min_data_id = cur.read_u32_le()?;
    let _rle_sort_order = cur.read_i64_le()?;
    let row_count = cur.read_u64_le()?;
    let has_nulls = cur.read_u8()? != 0;
    let _rle_runs = cur.read_u64_le()?;
    let _others_rle_runs = cur.read_u64_le()?;
    cur.expect_tag(SS_CLOSE, "SS close tag")?;

    let has_subsegment = cur.read_u8()?;
    let count_bit_packed = if has_subsegment != 0 {
        parse_subsegment_records(cur)?
    } else {
        0
    };

    cur.expect_tag(CS_CLOSE, "CS close tag")?;

    let bit_width = resolve_bit_width(compression_class, sub_compression_class);

    Ok(SegmentMeta {
        records,
        base_id,
        compression_class,
        sub_compression_class,
        bit_width,
        min_data_id,
        max_data_id,
        row_count,
        has_nulls,
        count_bit_packed,
    })
}

fn parse_subsegment_records(cur: &mut Cursor<'_>) -> Result<u64> {
    cur.expect_tag(CS_OPEN, "subsegment CS open tag")?;
    let sub_records = cur.read_u64_le()?;
    let _sub_base_id = cur.read_u64_le()?;
    let _nested_has_sub = cur.read_u8()?;
    cur.expect_tag(CS_CLOSE, "subsegment CS close tag")?;
    Ok(sub_records)
}

const fn map_class_to_bits(class_id: u32) -> u32 {
    match class_id {
        703_031..=703_062 => class_id - 703_030,
        _ => 0,
    }
}

const fn resolve_bit_width(compression_class: u32, sub_compression_class: u32) -> u32 {
    if compression_class == HYBRID_RLE_CLASS {
        map_class_to_bits(sub_compression_class)
    } else {
        map_class_to_bits(compression_class)
    }
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    const fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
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

    fn expect_tag(&mut self, expected: &[u8], label: &str) -> Result<()> {
        let got = self.read_bytes(expected.len())?;
        if got != expected {
            return Err(Error::Malformed(format!("invalid .idfmeta {label}")));
        }
        Ok(())
    }

    fn read_u8(&mut self) -> Result<u8> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u32_le(&mut self) -> Result<u32> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_truncated_and_bad_tag_idfmeta() {
        assert!(matches!(IdfMeta::parse(&[]), Err(Error::UnexpectedEof)));
        assert!(matches!(
            IdfMeta::parse(b"NOT_CP_TAG"),
            Err(Error::Malformed(_))
        ));
        // Valid CP open tag, huge segment count, truncated immediately.
        let mut buf = Vec::new();
        buf.extend_from_slice(CP_OPEN);
        buf.extend_from_slice(&999_999u64.to_le_bytes());
        assert!(matches!(IdfMeta::parse(&buf), Err(Error::UnexpectedEof)));
    }
}
