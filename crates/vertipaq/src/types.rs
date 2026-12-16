//! Core VertiPaq column data types, encodings, and decoded column buffers.

use serde::{Deserialize, Serialize};

/// Logical VertiPaq / Tabular column data type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataType {
    /// 64-bit signed integer.
    Int64,
    /// 64-bit IEEE-754 floating point.
    Float64,
    /// UTF-8 / UTF-16 string.
    String,
    /// Boolean flag.
    Boolean,
    /// DateTime (stored in VertiPaq relative to OLE Automation epoch 1899-12-30).
    DateTime,
    /// Fixed-point decimal / currency (scaled by 10^4 in VertiPaq).
    Decimal,
    /// Raw binary blob.
    Binary,
}

/// VertiPaq physical column encoding strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColumnEncoding {
    /// Hash-encoded via an external `.dictionary` lookup table.
    Hash,
    /// Value-encoded directly using `base_id` and `magnitude` scaling.
    Value,
}

/// Strongly typed columnar array of decoded values with explicit nullability.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ColumnValues {
    /// Decoded 64-bit integers.
    Int64(Vec<Option<i64>>),
    /// Decoded 64-bit floats.
    Float64(Vec<Option<f64>>),
    /// Decoded UTF-8 strings.
    String(Vec<Option<String>>),
    /// Decoded booleans.
    Boolean(Vec<Option<bool>>),
    /// Decoded timestamps represented as ISO-8601 strings or epoch micros in future Arrow adapters.
    DateTimeMicros(Vec<Option<i64>>),
    /// Decoded fixed-scale decimal values (scaled by 10^4).
    DecimalScaled4(Vec<Option<i64>>),
    /// Decoded raw binary blobs.
    Binary(Vec<Option<Vec<u8>>>),
}

impl ColumnValues {
    /// Returns the number of rows in this decoded column.
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::Int64(v) | Self::DateTimeMicros(v) | Self::DecimalScaled4(v) => v.len(),
            Self::Float64(v) => v.len(),
            Self::String(v) => v.len(),
            Self::Boolean(v) => v.len(),
            Self::Binary(v) => v.len(),
        }
    }

    /// Returns `true` if the column contains zero rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
