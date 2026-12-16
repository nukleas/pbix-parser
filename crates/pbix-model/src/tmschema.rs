//! TMSCHEMA semantic model and VertiPaq storage binding extractor over pure-Rust SQLite.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::schema::{
    Column, Hierarchy, Measure, Partition, Relationship, Role, SemanticModel, Table,
};
use crate::sqlite::SqliteDb;

/// Pre-parsed segment metadata descriptor (used by PowerPivot `.xlsx` XML models
/// that embed segment statistics in `.tbl.xml` rather than separate `.idfmeta` files).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SegmentMetaDescriptor {
    /// Total rows in this segment.
    pub records: u64,
    /// Bit width of bit-packed indices (`0` if pure RLE).
    pub bit_width: u32,
    /// Minimum non-null data ID in this segment.
    pub min_data_id: u32,
    /// Whether this segment contains nulls/blanks.
    pub has_nulls: bool,
    /// Number of bit-packed entries in the sub-segment.
    pub count_bit_packed: u64,
}

/// Physical VertiPaq storage file bindings for a single semantic model column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnStorageBinding {
    /// Owning table name.
    pub table_name: String,
    /// Column name.
    pub column_name: String,
    /// AMO data type code (`2`=String, `6`=Int64, `8`=Double, `9`=DateTime, `10`=Currency/Decimal, `11`=Boolean, `17`=Binary).
    pub data_type_code: i64,
    /// Optional `.dictionary` virtual filename inside the ABF archive.
    pub dictionary_file: Option<String>,
    /// Optional `.hidx` hash index filename inside the ABF archive.
    pub hidx_file: Option<String>,
    /// Ordered partition `.idf` virtual filenames inside the ABF archive.
    pub idf_files: Vec<String>,
    /// Value-encoding base offset (`BaseId` from `DictionaryStorage`), if any.
    pub base_id: Option<i64>,
    /// Value-encoding scale magnitude (`Magnitude` from `DictionaryStorage`), if any.
    pub magnitude: Option<f64>,
    /// Whether the column allows null/blank values.
    pub is_nullable: bool,
    /// Estimated distinct value cardinality.
    pub cardinality: Option<i64>,
    /// Optional pre-parsed segment metadata (populated for PowerPivot `.xlsx` XML models).
    pub segment_metas: Option<Vec<SegmentMetaDescriptor>>,
}

/// Extracted Power Query M shared expression / parameter from the TMSCHEMA `Expression` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelExpression {
    /// Expression or parameter name.
    pub name: String,
    /// Optional description.
    pub description: Option<String>,
    /// Raw M expression text.
    pub expression: String,
}

/// Complete extraction result from a Power BI `metadata.sqlitedb`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtractedMetadata {
    /// Semantic model (tables, columns, measures, relationships, hierarchies, partitions, RLS).
    pub model: SemanticModel,
    /// Shared Power Query M expressions / parameters.
    pub expressions: Vec<ModelExpression>,
    /// Physical VertiPaq storage bindings for decoding table rows.
    pub storage_bindings: Vec<ColumnStorageBinding>,
}

/// Extracts the full [`SemanticModel`], shared expressions, and VertiPaq
/// [`ColumnStorageBinding`]s from raw `metadata.sqlitedb` bytes using pure Rust.
#[allow(clippy::too_many_lines)]
pub fn extract_from_sqlitedb(bytes: &[u8]) -> Result<ExtractedMetadata> {
    let db = SqliteDb::open(bytes)?;

    // 1. Model-level metadata
    let model_rows = db.read_table("Model")?;
    let (model_name, culture) = model_rows.first().map_or((None, None), |r| {
        (
            r.get_str("Name").map(ToOwned::to_owned),
            r.get_str("Culture").map(ToOwned::to_owned),
        )
    });

    // 2. Tables indexed by ID
    let table_rows = db.read_table("Table")?;
    let mut table_id_to_name: HashMap<i64, String> = HashMap::new();
    let mut tables_by_id: HashMap<i64, Table> = HashMap::new();
    let mut table_order: Vec<i64> = Vec::new();

    for row in &table_rows {
        let Some(id) = row.get_i64("ID") else {
            continue;
        };
        let Some(name) = row.get_str("Name") else {
            continue;
        };
        table_id_to_name.insert(id, name.to_owned());
        // Skip internal VertiPaq system tables (H$ attribute hierarchies, U$ user hierarchies, R$ relationships).
        let is_system = name.starts_with("H$") || name.starts_with("U$") || name.starts_with("R$");
        if is_system {
            continue;
        }
        table_order.push(id);
        tables_by_id.insert(
            id,
            Table {
                name: name.to_owned(),
                description: row.get_str("Description").map(ToOwned::to_owned),
                is_hidden: row.get_bool("IsHidden"),
                ..Table::default()
            },
        );
    }

    // 3. Columns indexed by ID (also builds storage lookup later)
    let column_rows = db.read_table("Column")?;
    let mut col_id_to_name: HashMap<i64, String> = HashMap::new();
    for row in &column_rows {
        let Some(col_id) = row.get_i64("ID") else {
            continue;
        };
        let col_type = row
            .get_i64("Type")
            .or_else(|| row.get_i64("BindingType"))
            .unwrap_or(1);
        // Skip internal RowNumber column (Type == 3).
        if col_type == 3 {
            continue;
        }
        let Some(name) = row
            .get_str("ExplicitName")
            .or_else(|| row.get_str("InferredName"))
        else {
            continue;
        };
        col_id_to_name.insert(col_id, name.to_owned());

        let data_type_code = effective_data_type_code(row);
        if let Some(table_id) = row.get_i64("TableID")
            && let Some(table) = tables_by_id.get_mut(&table_id)
        {
            table.columns.push(Column {
                name: name.to_owned(),
                data_type: amo_data_type_name(data_type_code).to_owned(),
                source_column: row.get_str("SourceColumn").map(ToOwned::to_owned),
                expression: row.get_str("Expression").map(ToOwned::to_owned),
                format_string: row.get_str("FormatString").map(ToOwned::to_owned),
                is_hidden: row.get_bool("IsHidden"),
            });
        }
    }

    // 4. Measures
    for row in &db.read_table("Measure")? {
        let (Some(table_id), Some(name)) = (row.get_i64("TableID"), row.get_str("Name")) else {
            continue;
        };
        if let Some(table) = tables_by_id.get_mut(&table_id) {
            table.measures.push(Measure {
                name: name.to_owned(),
                expression: row.get_str("Expression").unwrap_or_default().to_owned(),
                display_folder: row.get_str("DisplayFolder").map(ToOwned::to_owned),
                format_string: row.get_str("FormatString").map(ToOwned::to_owned),
                description: row.get_str("Description").map(ToOwned::to_owned),
                is_hidden: row.get_bool("IsHidden"),
            });
        }
    }

    // 5. Hierarchies & Levels
    let mut levels_by_hier: HashMap<i64, Vec<(i64, String)>> = HashMap::new();
    for row in &db.read_table("Level")? {
        if let Some(hier_id) = row.get_i64("HierarchyID") {
            let ordinal = row.get_i64("Ordinal").unwrap_or(0);
            let level_name = row
                .get_i64("ColumnID")
                .and_then(|cid| col_id_to_name.get(&cid).cloned())
                .or_else(|| row.get_str("Name").map(ToOwned::to_owned))
                .unwrap_or_default();
            levels_by_hier
                .entry(hier_id)
                .or_default()
                .push((ordinal, level_name));
        }
    }
    for row in &db.read_table("Hierarchy")? {
        if let (Some(id), Some(table_id), Some(name)) = (
            row.get_i64("ID"),
            row.get_i64("TableID"),
            row.get_str("Name"),
        ) && let Some(table) = tables_by_id.get_mut(&table_id)
        {
            let mut lvls = levels_by_hier.remove(&id).unwrap_or_default();
            lvls.sort_by_key(|(ord, _)| *ord);
            table.hierarchies.push(Hierarchy {
                name: name.to_owned(),
                levels: lvls.into_iter().map(|(_, n)| n).collect(),
            });
        }
    }

    // 6. Partitions (Power Query M & calculated DAX tables)
    for row in &db.read_table("Partition")? {
        let (Some(table_id), Some(name)) = (row.get_i64("TableID"), row.get_str("Name")) else {
            continue;
        };
        let mode = match row.get_i64("Mode").unwrap_or(0) {
            0 => "Import",
            1 => "DirectQuery",
            2 => "Default",
            3 => "Dual",
            4 => "Push",
            _ => "Unknown",
        };
        let source_type = match row.get_i64("Type").unwrap_or(0) {
            1 => "Query",
            2 => "Calculated",
            4 => "M",
            7 => "Entity",
            _ => "Unknown",
        };
        if let Some(table) = tables_by_id.get_mut(&table_id) {
            table.partitions.push(Partition {
                name: name.to_owned(),
                mode: mode.to_owned(),
                source_type: source_type.to_owned(),
                expression: row
                    .get_str("QueryDefinition")
                    .unwrap_or_default()
                    .to_owned(),
            });
        }
    }

    // 7. Relationships (supports both modern FromColumnID and legacy FromEndColumnID)
    let mut relationships = Vec::new();
    for row in &db.read_table("Relationship")? {
        let from_table_id = row
            .get_i64("FromTableID")
            .or_else(|| row.get_i64("FromEndTableID"));
        let from_col_id = row
            .get_i64("FromColumnID")
            .or_else(|| row.get_i64("FromEndColumnID"));
        let to_table_id = row
            .get_i64("ToTableID")
            .or_else(|| row.get_i64("ToEndTableID"));
        let to_col_id = row
            .get_i64("ToColumnID")
            .or_else(|| row.get_i64("ToEndColumnID"));

        if let (Some(ft), Some(fc), Some(tt), Some(tc)) =
            (from_table_id, from_col_id, to_table_id, to_col_id)
            && let (Some(from_table), Some(from_column), Some(to_table), Some(to_column)) = (
                table_id_to_name.get(&ft),
                col_id_to_name.get(&fc),
                table_id_to_name.get(&tt),
                col_id_to_name.get(&tc),
            )
        {
            let from_card = row
                .get_i64("FromCardinality")
                .or_else(|| row.get_i64("FromEndCardinality"))
                .unwrap_or(2);
            let to_card = row
                .get_i64("ToCardinality")
                .or_else(|| row.get_i64("ToEndCardinality"))
                .unwrap_or(1);
            let cardinality = format!(
                "{}To{}",
                cardinality_label(from_card),
                cardinality_label(to_card)
            );
            let cross_filtering_behavior = match row.get_i64("CrossFilteringBehavior").unwrap_or(1)
            {
                2 => "BothDirections",
                _ => "OneDirection",
            };
            relationships.push(Relationship {
                name: row.get_str("Name").map(ToOwned::to_owned),
                from_table: from_table.clone(),
                from_column: from_column.clone(),
                to_table: to_table.clone(),
                to_column: to_column.clone(),
                is_active: row.get_i64("IsActive").unwrap_or(1) != 0,
                cross_filtering_behavior: cross_filtering_behavior.to_owned(),
                cardinality,
            });
        }
    }

    // 8. RLS Roles & TablePermissions
    let mut perms_by_role: HashMap<i64, Vec<(String, String)>> = HashMap::new();
    for row in &db.read_table("TablePermission")? {
        if let (Some(role_id), Some(table_id), Some(expr)) = (
            row.get_i64("RoleID"),
            row.get_i64("TableID"),
            row.get_str("FilterExpression"),
        ) && !expr.is_empty()
            && let Some(tname) = table_id_to_name.get(&table_id)
        {
            perms_by_role
                .entry(role_id)
                .or_default()
                .push((tname.clone(), expr.to_owned()));
        }
    }
    let mut roles = Vec::new();
    for row in &db.read_table("Role")? {
        if let (Some(id), Some(name)) = (row.get_i64("ID"), row.get_str("Name")) {
            let permission = row.get_i64("ModelPermission").map(|p| match p {
                1 => "None",
                2 => "Read",
                3 => "ReadRefresh",
                4 => "Refresh",
                5 => "Administrator",
                _ => "Unknown",
            });
            roles.push(Role {
                name: name.to_owned(),
                permission: permission.map(ToOwned::to_owned),
                table_filters: perms_by_role.remove(&id).unwrap_or_default(),
            });
        }
    }

    // 9. Shared Expressions / M Parameters
    let mut expressions = Vec::new();
    for row in &db.read_table("Expression")? {
        if let (Some(name), Some(expr)) = (row.get_str("Name"), row.get_str("Expression")) {
            expressions.push(ModelExpression {
                name: name.to_owned(),
                description: row.get_str("Description").map(ToOwned::to_owned),
                expression: expr.to_owned(),
            });
        }
    }

    // 10. VertiPaq physical storage bindings
    let storage_bindings = build_storage_bindings(&db, &table_id_to_name, &column_rows)?;

    // Assemble ordered tables list
    let tables = table_order
        .into_iter()
        .filter_map(|id| tables_by_id.remove(&id))
        .collect();

    Ok(ExtractedMetadata {
        model: SemanticModel {
            name: model_name,
            compatibility_level: None,
            culture,
            tables,
            relationships,
            roles,
        },
        expressions,
        storage_bindings,
    })
}

#[allow(clippy::too_many_lines)]
fn build_storage_bindings(
    db: &SqliteDb<'_>,
    table_id_to_name: &HashMap<i64, String>,
    column_rows: &[crate::sqlite::SqliteRow],
) -> Result<Vec<ColumnStorageBinding>> {
    let storage_files: HashMap<i64, String> = db
        .read_table("StorageFile")?
        .into_iter()
        .filter_map(|r| Some((r.get_i64("ID")?, r.get_str("FileName")?.to_owned())))
        .collect();

    let col_storages: HashMap<i64, crate::sqlite::SqliteRow> = db
        .read_table("ColumnStorage")?
        .into_iter()
        .filter_map(|r| Some((r.get_i64("ID")?, r)))
        .collect();

    let dict_storages: HashMap<i64, crate::sqlite::SqliteRow> = db
        .read_table("DictionaryStorage")?
        .into_iter()
        .filter_map(|r| Some((r.get_i64("ID")?, r)))
        .collect();

    let part_positions: HashMap<i64, i64> = db
        .read_table("PartitionStorage")?
        .into_iter()
        .filter_map(|r| Some((r.get_i64("ID")?, r.get_i64("StoragePosition").unwrap_or(0))))
        .collect();

    // AttributeHierarchy -> AttributeHierarchyStorage -> HIDX StorageFile
    let ahs_files: HashMap<i64, String> = db
        .read_table("AttributeHierarchyStorage")?
        .into_iter()
        .filter_map(|r| {
            let id = r.get_i64("ID")?;
            let sf = r.get_i64("StorageFileID")?;
            Some((id, storage_files.get(&sf)?.clone()))
        })
        .collect();
    let col_hidx: HashMap<i64, String> = db
        .read_table("AttributeHierarchy")?
        .into_iter()
        .filter_map(|r| {
            let cid = r.get_i64("ColumnID")?;
            let ahsid = r.get_i64("AttributeHierarchyStorageID")?;
            Some((cid, ahs_files.get(&ahsid)?.clone()))
        })
        .collect();

    // ColumnStorageID -> Vec<(PartitionPosition, IdfFileName)>
    let mut idfs_by_cs: HashMap<i64, Vec<(i64, String)>> = HashMap::new();
    for r in &db.read_table("ColumnPartitionStorage")? {
        if let (Some(cs_id), Some(sf_id)) =
            (r.get_i64("ColumnStorageID"), r.get_i64("StorageFileID"))
            && let Some(fname) = storage_files.get(&sf_id)
        {
            let pos = r
                .get_i64("PartitionStorageID")
                .and_then(|pid| part_positions.get(&pid).copied())
                .unwrap_or(0);
            idfs_by_cs
                .entry(cs_id)
                .or_default()
                .push((pos, fname.clone()));
        }
    }

    let mut bindings = Vec::new();
    for col in column_rows {
        let col_type = col
            .get_i64("Type")
            .or_else(|| col.get_i64("BindingType"))
            .unwrap_or(1);
        if !matches!(col_type, 1 | 2 | 4) {
            continue;
        }
        let (Some(col_id), Some(table_id), Some(cs_id)) = (
            col.get_i64("ID"),
            col.get_i64("TableID"),
            col.get_i64("ColumnStorageID"),
        ) else {
            continue;
        };
        let Some(table_name) = table_id_to_name.get(&table_id) else {
            continue;
        };
        if table_name.starts_with("H$")
            || table_name.starts_with("U$")
            || table_name.starts_with("R$")
        {
            continue;
        }
        let Some(column_name) = col
            .get_str("ExplicitName")
            .or_else(|| col.get_str("InferredName"))
        else {
            continue;
        };
        let Some(cs) = col_storages.get(&cs_id) else {
            continue;
        };

        let mut idf_list = idfs_by_cs.get(&cs_id).cloned().unwrap_or_default();
        idf_list.sort_by_key(|(pos, _)| *pos);
        let idf_files: Vec<String> = idf_list.into_iter().map(|(_, f)| f).collect();
        if idf_files.is_empty() {
            continue;
        }

        let dict = cs
            .get_i64("DictionaryStorageID")
            .and_then(|ds_id| dict_storages.get(&ds_id));
        let dictionary_file = dict
            .and_then(|d| d.get_i64("StorageFileID"))
            .and_then(|sf| storage_files.get(&sf).cloned());
        let base_id = dict.and_then(|d| d.get_i64("BaseId"));
        let magnitude = dict.and_then(|d| d.get_f64("Magnitude"));
        let is_nullable = dict.map_or_else(
            || cs.get_bool("Statistics_HasNulls"),
            |d| d.get_bool("IsNullable"),
        );

        bindings.push((
            table_name.clone(),
            cs.get_i64("StoragePosition").unwrap_or(0),
            ColumnStorageBinding {
                table_name: table_name.clone(),
                column_name: column_name.to_owned(),
                data_type_code: effective_data_type_code(col),
                dictionary_file,
                hidx_file: col_hidx.get(&col_id).cloned(),
                idf_files,
                base_id,
                magnitude,
                is_nullable,
                cardinality: cs.get_i64("Statistics_DistinctStates"),
                segment_metas: None,
            },
        ));
    }

    bindings.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    Ok(bindings.into_iter().map(|(_, _, b)| b).collect())
}

fn effective_data_type_code(row: &crate::sqlite::SqliteRow) -> i64 {
    let explicit = row.get_i64("ExplicitDataType").unwrap_or(0);
    if explicit == 1 {
        row.get_i64("InferredDataType").unwrap_or(explicit)
    } else {
        explicit
    }
}

const fn amo_data_type_name(code: i64) -> &'static str {
    match code {
        2 => "String",
        6 => "Int64",
        8 => "Double",
        9 => "DateTime",
        10 => "Decimal",
        11 => "Boolean",
        17 => "Binary",
        _ => "Unknown",
    }
}

const fn cardinality_label(code: i64) -> &'static str {
    match code {
        1 => "One",
        2 => "Many",
        _ => "None",
    }
}
