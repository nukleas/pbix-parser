//! End-to-end pure-Rust `DataModel` / `.abf` / PowerPivot `.xlsx` loader connecting
//! `xpress9`, `ms-abf`, `pbix-model` (SQLite TMSCHEMA or PowerPivot XML), and `vertipaq`.

use std::collections::HashMap;
use std::io::Cursor;

use ms_abf::AbfArchive;
use pbix_model::{
    ColumnStorageBinding, DataSource, ExtractedMetadata, ModelExpression, SemanticModel,
    extract_from_sqlitedb, extract_from_xldm_xml, extract_sources_from_m,
};
use vertipaq::{ColumnDecodeSpec, DataType, DecodedTable, SegmentMeta, decode_table};
use xpress9::Decoder as Xpress9Decoder;

use crate::error::{Error, Result};

/// A loaded, queryable Power BI or PowerPivot `DataModel` (decompressed ABF + extracted metadata).
#[derive(Debug)]
pub struct LoadedDataModel {
    abf: AbfArchive<Cursor<Vec<u8>>>,
    metadata: ExtractedMetadata,
}

impl LoadedDataModel {
    /// Decompresses (if XPress9-encoded) and opens a raw `DataModel`, `.abf`, or PowerPivot
    /// `xl/model/item.data` byte stream.
    ///
    /// Automatically uses pure-Rust SQLite TMSCHEMA when `metadata.sqlitedb` is present
    /// (`.pbix` / SSAS `.abf`) and falls back to MS-XLDM XML metadata (`.cub.xml`,
    /// `.dim.xml`, `.tbl.xml`) for PowerPivot `.xlsx` models.
    pub fn from_stream_bytes(raw_bytes: &[u8]) -> Result<Self> {
        let abf_bytes = Xpress9Decoder::new().decompress_datamodel(raw_bytes)?;
        let mut abf = AbfArchive::open(Cursor::new(abf_bytes))?;

        let metadata = if abf.find_entry("metadata.sqlitedb").is_some() {
            let sqlite_bytes = abf.read_file("metadata.sqlitedb")?;
            extract_from_sqlitedb(&sqlite_bytes)?
        } else {
            let all_names: Vec<String> =
                abf.entries().iter().map(|e| e.file_name.clone()).collect();
            let xml_entries: Vec<_> = abf
                .entries()
                .iter()
                .filter(|e| {
                    let lower = e.file_name.to_ascii_lowercase();
                    lower.ends_with(".cub.xml")
                        || lower.ends_with(".dim.xml")
                        || (lower.ends_with(".tbl.xml") && !e.file_name.contains('$'))
                })
                .cloned()
                .collect();
            let mut xml_map = HashMap::with_capacity(xml_entries.len());
            for entry in xml_entries {
                let bytes = abf.read_entry(&entry)?;
                let decoded = ms_abf::header::decode_xml_auto(&bytes)
                    .unwrap_or_else(|_| String::from_utf8_lossy(&bytes).into_owned());
                let text = decoded.trim_start_matches('\u{feff}').to_owned();
                xml_map.insert(entry.file_name, text);
            }
            extract_from_xldm_xml(&xml_map, &all_names)?
        };

        Ok(Self { abf, metadata })
    }

    /// Returns the extracted semantic model metadata.
    #[must_use]
    pub const fn model(&self) -> &SemanticModel {
        &self.metadata.model
    }

    /// Returns shared Power Query M expressions / parameters from the model.
    #[must_use]
    pub fn expressions(&self) -> &[ModelExpression] {
        &self.metadata.expressions
    }

    /// Returns physical VertiPaq column storage bindings.
    #[must_use]
    pub fn storage_bindings(&self) -> &[ColumnStorageBinding] {
        &self.metadata.storage_bindings
    }

    /// Returns the underlying MS-XLDM ABF archive handle.
    #[must_use]
    pub const fn abf(&self) -> &AbfArchive<Cursor<Vec<u8>>> {
        &self.abf
    }

    /// Lists distinct table names that have decodable VertiPaq column storage.
    #[must_use]
    pub fn decodable_table_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for b in &self.metadata.storage_bindings {
            if !names.contains(&b.table_name) {
                names.push(b.table_name.clone());
            }
        }
        names
    }

    /// Extracts upstream data source references from all M partitions and shared expressions.
    #[must_use]
    pub fn partition_data_sources(&self) -> Vec<DataSource> {
        let mut sources = Vec::new();
        for table in &self.metadata.model.tables {
            for part in &table.partitions {
                if part.source_type.eq_ignore_ascii_case("m") || part.expression.contains("let") {
                    sources.extend(extract_sources_from_m(&part.expression));
                }
            }
        }
        for expr in &self.metadata.expressions {
            sources.extend(extract_sources_from_m(&expr.expression));
        }
        sources
    }

    /// Decodes every stored column of `table_name` from VertiPaq into a [`DecodedTable`].
    pub fn decode_table(&mut self, table_name: &str) -> Result<DecodedTable> {
        self.decode_table_columns(table_name, None)
    }

    /// Decodes either all stored columns (`columns == None`) or a projected subset of
    /// columns (`Some(&["ColA", "ColB"])`) of `table_name` from VertiPaq.
    pub fn decode_table_columns(
        &mut self,
        table_name: &str,
        columns: Option<&[&str]>,
    ) -> Result<DecodedTable> {
        let table_bindings: Vec<&ColumnStorageBinding> = self
            .metadata
            .storage_bindings
            .iter()
            .filter(|b| b.table_name.eq_ignore_ascii_case(table_name))
            .collect();

        if table_bindings.is_empty() {
            return Err(Error::TableNotFound(table_name.to_owned()));
        }

        let selected: Vec<&ColumnStorageBinding> = if let Some(wanted) = columns {
            let mut projected = Vec::with_capacity(wanted.len());
            for &col_name in wanted {
                let matched = table_bindings
                    .iter()
                    .copied()
                    .find(|b| b.column_name.eq_ignore_ascii_case(col_name))
                    .ok_or_else(|| Error::ColumnNotFound {
                        table: table_name.to_owned(),
                        column: col_name.to_owned(),
                    })?;
                projected.push(matched);
            }
            projected
        } else {
            table_bindings
        };

        let canonical_name = selected
            .first()
            .map_or_else(|| table_name.to_owned(), |b| b.table_name.clone());

        let specs: Vec<ColumnDecodeSpec> = selected
            .into_iter()
            .map(|b| ColumnDecodeSpec {
                name: b.column_name.clone(),
                data_type: amo_code_to_vertipaq_type(b.data_type_code),
                dictionary_file: b.dictionary_file.clone(),
                hidx_file: b.hidx_file.clone(),
                idf_files: b.idf_files.clone(),
                base_id: b.base_id.unwrap_or(0),
                magnitude: b.magnitude.unwrap_or(1.0),
                segment_metas: b.segment_metas.as_ref().map(|segs| {
                    segs.iter()
                        .map(|s| SegmentMeta {
                            records: s.records,
                            base_id: 0,
                            compression_class: 0,
                            sub_compression_class: 0,
                            bit_width: s.bit_width,
                            min_data_id: s.min_data_id,
                            max_data_id: 0,
                            row_count: s.records,
                            has_nulls: s.has_nulls,
                            count_bit_packed: s.count_bit_packed,
                        })
                        .collect()
                }),
            })
            .collect();

        Ok(decode_table(&mut self.abf, &canonical_name, &specs)?)
    }
}

const fn amo_code_to_vertipaq_type(code: i64) -> DataType {
    match code {
        6 => DataType::Int64,
        8 => DataType::Float64,
        9 => DataType::DateTime,
        10 => DataType::Decimal,
        11 => DataType::Boolean,
        17 => DataType::Binary,
        // 2 = String (and fallback for unrecognized codes)
        _ => DataType::String,
    }
}
