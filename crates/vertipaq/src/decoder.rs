//! High-level VertiPaq column and table decoder over an [`ms_abf::AbfArchive`].

use std::io::{Read, Seek};

use ms_abf::AbfArchive;

use crate::dictionary::Dictionary;
use crate::error::{Error, Result};
use crate::idf::{XM_DATA_ID_NULL, XM_FIRST_DATA_ID, decode_segment, parse_idf_segments};
use crate::idfmeta::IdfMeta;
use crate::types::{ColumnValues, DataType};

/// OLE Automation epoch (`1899-12-30T00:00:00Z`) offset relative to Unix epoch (`1970-01-01`) in milliseconds.
const OLE_EPOCH_OFFSET_MILLIS: i64 = -2_209_161_600_000;
const MILLIS_PER_DAY: f64 = 86_400_000.0;

/// Maximum permitted total rows in a single decoded column (256M) to prevent OOM on malformed metadata.
const MAX_COLUMN_ROWS: usize = 256 * 1024 * 1024;

/// Descriptor specifying the ABF storage files and encoding parameters for one column.
#[derive(Debug, Clone)]
pub struct ColumnDecodeSpec {
    /// Column name.
    pub name: String,
    /// Logical data type.
    pub data_type: DataType,
    /// Optional `.dictionary` virtual filename inside the ABF archive.
    pub dictionary_file: Option<String>,
    /// Optional `.hidx` virtual filename (indicates value-encoded column when dictionary is absent).
    pub hidx_file: Option<String>,
    /// Ordered partition `.idf` virtual filenames (companion `.idfmeta` is `<idf>meta`).
    pub idf_files: Vec<String>,
    /// Value-encoding `BaseId`.
    pub base_id: i64,
    /// Value-encoding `Magnitude` divisor (defaults to `1.0` when `0.0` or absent).
    pub magnitude: f64,
    /// Optional pre-parsed segment metadata (used for PowerPivot `.xlsx` XML models without `.idfmeta`).
    pub segment_metas: Option<Vec<crate::idfmeta::SegmentMeta>>,
}

/// Decoded table composed of named, equal-length columns.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedTable {
    /// Table name.
    pub name: String,
    /// Ordered decoded columns `(column_name, values)`.
    pub columns: Vec<(String, ColumnValues)>,
}

impl DecodedTable {
    /// Returns the number of rows in the table (`0` if there are no columns).
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.columns.first().map_or(0, |(_, c)| c.len())
    }
}

/// Decodes a single VertiPaq column from an open [`AbfArchive`].
pub fn decode_column<R: Read + Seek>(
    abf: &mut AbfArchive<R>,
    spec: &ColumnDecodeSpec,
) -> Result<ColumnValues> {
    if let Some(dict_file) = &spec.dictionary_file {
        let dict_bytes = abf.read_file(dict_file)?;
        let dict = Dictionary::parse(&dict_bytes)?;
        let raw_ids =
            decode_all_idf_ids(abf, &spec.idf_files, spec.segment_metas.as_deref(), false)?;
        return Ok(materialize_dictionary_column(
            &dict,
            &raw_ids,
            spec.data_type,
        ));
    }

    if spec.hidx_file.is_some() {
        let raw_ids =
            decode_all_idf_ids(abf, &spec.idf_files, spec.segment_metas.as_deref(), true)?;
        let mag = if spec.magnitude == 0.0 {
            1.0
        } else {
            spec.magnitude
        };
        return materialize_value_column(&raw_ids, spec.base_id, mag, spec.data_type);
    }

    // Empty / all-null column with no dictionary or HIDX.
    let mut total_rows = 0usize;
    if let Some(segs) = &spec.segment_metas {
        for seg in segs {
            let n = usize::try_from(seg.records)
                .map_err(|_| Error::Malformed("segment row count overflow".into()))?;
            total_rows = total_rows
                .checked_add(n)
                .ok_or_else(|| Error::Malformed("column row count overflow".into()))?;
        }
    } else {
        for idf in &spec.idf_files {
            let meta_bytes = abf.read_file(&format!("{idf}meta"))?;
            let meta = IdfMeta::parse(&meta_bytes)?;
            for seg in &meta.segments {
                let n = usize::try_from(seg.records)
                    .map_err(|_| Error::Malformed("segment row count overflow".into()))?;
                total_rows = total_rows
                    .checked_add(n)
                    .ok_or_else(|| Error::Malformed("column row count overflow".into()))?;
            }
        }
    }
    if total_rows > MAX_COLUMN_ROWS {
        return Err(Error::Malformed(format!(
            "all-null column row count {total_rows} exceeds safety ceiling {MAX_COLUMN_ROWS}"
        )));
    }
    Ok(all_null_column(spec.data_type, total_rows))
}

/// Decodes multiple columns of a table from an open [`AbfArchive`].
pub fn decode_table<R: Read + Seek>(
    abf: &mut AbfArchive<R>,
    table_name: &str,
    specs: &[ColumnDecodeSpec],
) -> Result<DecodedTable> {
    let mut columns = Vec::with_capacity(specs.len());
    let mut expected_len: Option<usize> = None;
    for spec in specs {
        let vals = decode_column(abf, spec)?;
        if let Some(exp) = expected_len {
            if vals.len() != exp {
                return Err(Error::Malformed(format!(
                    "column '{}' in table '{}' has {} rows, expected {exp}",
                    spec.name,
                    table_name,
                    vals.len()
                )));
            }
        } else {
            expected_len = Some(vals.len());
        }
        columns.push((spec.name.clone(), vals));
    }
    Ok(DecodedTable {
        name: table_name.to_owned(),
        columns,
    })
}

/// Returns `(Option<i64>)` data IDs across all partitions and segments of a column.
/// When `mask_null_slot` is true (value-encoded columns), segments declaring `has_nulls`
/// map `XM_DATA_ID_NULL` to `None`.
fn decode_all_idf_ids<R: Read + Seek>(
    abf: &mut AbfArchive<R>,
    idf_files: &[String],
    preparsed_segments: Option<&[crate::idfmeta::SegmentMeta]>,
    mask_null_slot: bool,
) -> Result<Vec<Option<i64>>> {
    let mut all_ids = Vec::new();
    for idf in idf_files {
        let owned_meta;
        let segments: &[crate::idfmeta::SegmentMeta] = if let Some(pre) = preparsed_segments {
            pre
        } else {
            let meta_bytes = abf.read_file(&format!("{idf}meta"))?;
            owned_meta = IdfMeta::parse(&meta_bytes)?;
            &owned_meta.segments
        };
        let idf_bytes = abf.read_file(idf)?;
        let raw_segments = parse_idf_segments(&idf_bytes)?;
        if raw_segments.len() < segments.len() {
            return Err(Error::Malformed(format!(
                "IDF {idf} has {} segments, expected {}",
                raw_segments.len(),
                segments.len()
            )));
        }
        for (seg_meta, raw_seg) in segments.iter().zip(&raw_segments) {
            let ids = decode_segment(raw_seg, seg_meta)?;
            for id in ids {
                if mask_null_slot && seg_meta.has_nulls && id == XM_DATA_ID_NULL {
                    all_ids.push(None);
                } else {
                    all_ids.push(Some(id));
                }
            }
        }
    }
    Ok(all_ids)
}

fn materialize_dictionary_column(
    dict: &Dictionary,
    ids: &[Option<i64>],
    data_type: DataType,
) -> ColumnValues {
    match dict {
        Dictionary::String(entries) => {
            let vals = ids
                .iter()
                .map(|id| {
                    let raw = (*id)?;
                    let idx = usize::try_from(raw.checked_sub(XM_FIRST_DATA_ID)?).ok()?;
                    entries.get(idx).cloned()
                })
                .collect();
            ColumnValues::String(vals)
        }
        Dictionary::Int64(entries) => match data_type {
            DataType::Boolean => ColumnValues::Boolean(
                ids.iter()
                    .map(|id| {
                        let raw = (*id)?;
                        let idx = usize::try_from(raw.checked_sub(XM_FIRST_DATA_ID)?).ok()?;
                        entries.get(idx).map(|&v| v != 0)
                    })
                    .collect(),
            ),
            DataType::Decimal => ColumnValues::DecimalScaled4(
                ids.iter()
                    .map(|id| {
                        let raw = (*id)?;
                        let idx = usize::try_from(raw.checked_sub(XM_FIRST_DATA_ID)?).ok()?;
                        entries.get(idx).copied()
                    })
                    .collect(),
            ),
            DataType::DateTime => ColumnValues::DateTimeMicros(
                ids.iter()
                    .map(|id| {
                        let raw = (*id)?;
                        let idx = usize::try_from(raw.checked_sub(XM_FIRST_DATA_ID)?).ok()?;
                        #[allow(clippy::cast_precision_loss)]
                        entries
                            .get(idx)
                            .map(|&days| ole_days_to_unix_micros(days as f64))
                    })
                    .collect(),
            ),
            _ => ColumnValues::Int64(
                ids.iter()
                    .map(|id| {
                        let raw = (*id)?;
                        let idx = usize::try_from(raw.checked_sub(XM_FIRST_DATA_ID)?).ok()?;
                        entries.get(idx).copied()
                    })
                    .collect(),
            ),
        },
        Dictionary::Float64(entries) => match data_type {
            DataType::DateTime => ColumnValues::DateTimeMicros(
                ids.iter()
                    .map(|id| {
                        let raw = (*id)?;
                        let idx = usize::try_from(raw.checked_sub(XM_FIRST_DATA_ID)?).ok()?;
                        entries.get(idx).map(|&days| ole_days_to_unix_micros(days))
                    })
                    .collect(),
            ),
            _ => ColumnValues::Float64(
                ids.iter()
                    .map(|id| {
                        let raw = (*id)?;
                        let idx = usize::try_from(raw.checked_sub(XM_FIRST_DATA_ID)?).ok()?;
                        entries.get(idx).copied()
                    })
                    .collect(),
            ),
        },
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn materialize_value_column(
    ids: &[Option<i64>],
    base_id: i64,
    magnitude: f64,
    data_type: DataType,
) -> Result<ColumnValues> {
    let add_base = |raw: i64| -> Result<i64> {
        raw.checked_add(base_id).ok_or_else(|| {
            Error::Malformed(format!("value-encoded ID overflow: {raw} + {base_id}"))
        })
    };

    match data_type {
        DataType::Int64 => {
            let mut out = Vec::with_capacity(ids.len());
            for id in ids {
                if let Some(raw) = *id {
                    let v = add_base(raw)?;
                    let scaled = if (magnitude - 1.0).abs() < f64::EPSILON {
                        v
                    } else {
                        ((v as f64) / magnitude).round() as i64
                    };
                    out.push(Some(scaled));
                } else {
                    out.push(None);
                }
            }
            Ok(ColumnValues::Int64(out))
        }
        DataType::Decimal => {
            let mut out = Vec::with_capacity(ids.len());
            for id in ids {
                if let Some(raw) = *id {
                    let v = add_base(raw)?;
                    let scaled = if (magnitude - 1.0).abs() < f64::EPSILON {
                        v
                    } else {
                        ((v as f64) / magnitude).round() as i64
                    };
                    out.push(Some(scaled));
                } else {
                    out.push(None);
                }
            }
            Ok(ColumnValues::DecimalScaled4(out))
        }
        DataType::DateTime => {
            let mut out = Vec::with_capacity(ids.len());
            for id in ids {
                if let Some(raw) = *id {
                    let v = add_base(raw)?;
                    out.push(Some(ole_days_to_unix_micros((v as f64) / magnitude)));
                } else {
                    out.push(None);
                }
            }
            Ok(ColumnValues::DateTimeMicros(out))
        }
        DataType::Boolean => {
            let mut out = Vec::with_capacity(ids.len());
            for id in ids {
                if let Some(raw) = *id {
                    out.push(Some(add_base(raw)? != 0));
                } else {
                    out.push(None);
                }
            }
            Ok(ColumnValues::Boolean(out))
        }
        _ => {
            let mut out = Vec::with_capacity(ids.len());
            for id in ids {
                if let Some(raw) = *id {
                    out.push(Some((add_base(raw)? as f64) / magnitude));
                } else {
                    out.push(None);
                }
            }
            Ok(ColumnValues::Float64(out))
        }
    }
}

fn all_null_column(data_type: DataType, len: usize) -> ColumnValues {
    match data_type {
        DataType::Int64 => ColumnValues::Int64(vec![None; len]),
        DataType::Float64 => ColumnValues::Float64(vec![None; len]),
        DataType::String => ColumnValues::String(vec![None; len]),
        DataType::Boolean => ColumnValues::Boolean(vec![None; len]),
        DataType::DateTime => ColumnValues::DateTimeMicros(vec![None; len]),
        DataType::Decimal => ColumnValues::DecimalScaled4(vec![None; len]),
        DataType::Binary => ColumnValues::Binary(vec![None; len]),
    }
}

#[allow(clippy::cast_possible_truncation)]
fn ole_days_to_unix_micros(ole_days: f64) -> i64 {
    let millis = (ole_days * MILLIS_PER_DAY).round() as i64;
    let unix_millis = OLE_EPOCH_OFFSET_MILLIS.saturating_add(millis);
    unix_millis.saturating_mul(1_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_millisecond_precision_and_rejects_value_overflow() {
        // 1970-01-01T00:00:00.789Z is 25569 days + 789 ms after 1899-12-30T00:00:00Z.
        let ole_days = 25_569.0 + (0.789 / 86_400.0);
        assert_eq!(ole_days_to_unix_micros(ole_days), 789_000);

        // Overflowing `raw + base_id` must return `Err(Error::Malformed)` instead of panicking.
        let res = materialize_value_column(&[Some(10)], i64::MAX, 1.0, DataType::Int64);
        assert!(matches!(res, Err(Error::Malformed(_))));
    }
}
