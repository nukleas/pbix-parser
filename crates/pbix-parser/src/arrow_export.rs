//! Pure-Rust Apache Arrow [`RecordBatch`] conversion and Apache Parquet export
//! for decoded VertiPaq tables.
//!
//! Enabled via the `arrow` and `parquet` Cargo feature flags. Uses pure-Rust
//! Snappy compression (`snap`) so the workspace remains 100% free of C FFI.

use std::sync::Arc;

use arrow_array::{
    ArrayRef, BinaryArray, BooleanArray, Decimal128Array, Float64Array, Int64Array, RecordBatch,
    StringArray, TimestampMicrosecondArray,
};
use arrow_schema::{DataType as ArrowDataType, Field, Schema};
use vertipaq::{ColumnValues, DecodedTable};

use crate::error::{Error, Result};

/// Converts a decoded VertiPaq [`DecodedTable`] into an Apache Arrow [`RecordBatch`].
///
/// Mapping:
/// - `Int64` -> `ArrowDataType::Int64`
/// - `Float64` -> `ArrowDataType::Float64`
/// - `String` -> `ArrowDataType::Utf8`
/// - `Boolean` -> `ArrowDataType::Boolean`
/// - `DateTimeMicros` -> `ArrowDataType::Timestamp(Microsecond, Some("UTC"))`
/// - `DecimalScaled4` -> `ArrowDataType::Decimal128(19, 4)`
/// - `Binary` -> `ArrowDataType::Binary`
pub fn decoded_table_to_record_batch(table: &DecodedTable) -> Result<RecordBatch> {
    let mut fields = Vec::with_capacity(table.columns.len());
    let mut arrays: Vec<ArrayRef> = Vec::with_capacity(table.columns.len());

    for (name, values) in &table.columns {
        let (field_type, array): (ArrowDataType, ArrayRef) = match values {
            ColumnValues::Int64(v) => (ArrowDataType::Int64, Arc::new(Int64Array::from(v.clone()))),
            ColumnValues::Float64(v) => (
                ArrowDataType::Float64,
                Arc::new(Float64Array::from(v.clone())),
            ),
            ColumnValues::String(v) => (
                ArrowDataType::Utf8,
                Arc::new(StringArray::from(
                    v.iter().map(|o| o.as_deref()).collect::<Vec<_>>(),
                )),
            ),
            ColumnValues::Boolean(v) => (
                ArrowDataType::Boolean,
                Arc::new(BooleanArray::from(v.clone())),
            ),
            ColumnValues::DateTimeMicros(v) => (
                ArrowDataType::Timestamp(arrow_schema::TimeUnit::Microsecond, Some("UTC".into())),
                Arc::new(TimestampMicrosecondArray::from(v.clone()).with_timezone("UTC")),
            ),
            ColumnValues::DecimalScaled4(v) => {
                let dec_vals: Vec<Option<i128>> = v.iter().map(|o| o.map(i128::from)).collect();
                let arr = Decimal128Array::from(dec_vals)
                    .with_precision_and_scale(19, 4)
                    .map_err(|e| Error::Arrow(e.to_string()))?;
                (ArrowDataType::Decimal128(19, 4), Arc::new(arr))
            }
            ColumnValues::Binary(v) => (
                ArrowDataType::Binary,
                Arc::new(BinaryArray::from(
                    v.iter().map(|o| o.as_deref()).collect::<Vec<_>>(),
                )),
            ),
        };
        fields.push(Field::new(name, field_type, true));
        arrays.push(array);
    }

    let schema = Arc::new(Schema::new(fields));
    if arrays.is_empty() {
        return Ok(RecordBatch::new_empty(schema));
    }
    RecordBatch::try_new(schema, arrays).map_err(|e| Error::Arrow(e.to_string()))
}

/// Writes a [`DecodedTable`] as an Apache Parquet file (Snappy-compressed in pure Rust)
/// to any [`std::io::Write`] sink.
#[cfg(feature = "parquet")]
pub fn write_table_parquet<W: std::io::Write + Send>(
    table: &DecodedTable,
    writer: W,
) -> Result<()> {
    use parquet::arrow::ArrowWriter;
    use parquet::basic::Compression;
    use parquet::file::properties::WriterProperties;

    let batch = decoded_table_to_record_batch(table)?;
    let props = WriterProperties::builder()
        .set_compression(Compression::SNAPPY)
        .build();
    let mut pw = ArrowWriter::try_new(writer, batch.schema(), Some(props))
        .map_err(|e| Error::Arrow(e.to_string()))?;
    pw.write(&batch).map_err(|e| Error::Arrow(e.to_string()))?;
    pw.close().map_err(|e| Error::Arrow(e.to_string()))?;
    Ok(())
}
