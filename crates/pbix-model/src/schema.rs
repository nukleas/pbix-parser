//! Typed Power BI Tabular Semantic Model (`TMSCHEMA` / BIM / TMDL) structures.

use serde::{Deserialize, Serialize};

/// Complete extracted Power BI semantic model metadata.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemanticModel {
    /// Model name, if present.
    pub name: Option<String>,
    /// Compatibility level (e.g., 1550, 1601).
    pub compatibility_level: Option<i64>,
    /// Default culture (e.g., `en-US`).
    pub culture: Option<String>,
    /// Tables in the semantic model.
    pub tables: Vec<Table>,
    /// Relationships between table columns.
    pub relationships: Vec<Relationship>,
    /// Row-level security (RLS) roles.
    pub roles: Vec<Role>,
}

/// A table inside a Power BI semantic model.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Table {
    /// Table name.
    pub name: String,
    /// Optional description.
    pub description: Option<String>,
    /// Whether the table is hidden in report view.
    pub is_hidden: bool,
    /// Table columns (including calculated columns).
    pub columns: Vec<Column>,
    /// DAX measures defined on this table.
    pub measures: Vec<Measure>,
    /// Hierarchies defined on this table.
    pub hierarchies: Vec<Hierarchy>,
    /// Data partitions (Power Query M or calculated DAX expressions).
    pub partitions: Vec<Partition>,
}

/// A column inside a semantic model table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    /// Column name.
    pub name: String,
    /// Logical data type name (e.g., `Int64`, `String`, `DateTime`, `Decimal`).
    pub data_type: String,
    /// Source column name if mapped from an upstream query.
    pub source_column: Option<String>,
    /// DAX expression if this is a calculated column.
    pub expression: Option<String>,
    /// Optional format string.
    pub format_string: Option<String>,
    /// Whether the column is hidden.
    pub is_hidden: bool,
}

/// A DAX measure defined in the semantic model.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Measure {
    /// Measure name.
    pub name: String,
    /// Raw DAX formula text.
    pub expression: String,
    /// Optional display folder.
    pub display_folder: Option<String>,
    /// Optional format string.
    pub format_string: Option<String>,
    /// Optional description.
    pub description: Option<String>,
    /// Whether the measure is hidden.
    pub is_hidden: bool,
}

/// A hierarchy within a table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hierarchy {
    /// Hierarchy name.
    pub name: String,
    /// Ordered level column names from top to bottom.
    pub levels: Vec<String>,
}

/// A table partition containing an M query or calculated DAX table definition.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Partition {
    /// Partition name.
    pub name: String,
    /// Storage mode (`Import`, `DirectQuery`, `Dual`, `Calculated`).
    pub mode: String,
    /// Source type (`M`, `Calculated`, `Query`, `Entity`).
    pub source_type: String,
    /// Power Query M or DAX expression defining the partition.
    pub expression: String,
}

/// A relationship between two columns in the semantic model.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relationship {
    /// Optional relationship identifier/name.
    pub name: Option<String>,
    /// Source ("many" side) table name.
    pub from_table: String,
    /// Source column name.
    pub from_column: String,
    /// Target ("one" side) table name.
    pub to_table: String,
    /// Target column name.
    pub to_column: String,
    /// Whether the relationship is active.
    pub is_active: bool,
    /// Cross-filtering behavior (`OneDirection`, `BothDirections`).
    pub cross_filtering_behavior: String,
    /// Cardinality description (e.g., `ManyToOne`, `OneToOne`, `ManyToMany`).
    pub cardinality: String,
}

/// A row-level security (RLS) role and its table filter DAX expressions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Role {
    /// Role name.
    pub name: String,
    /// Optional model permission (`Read`, `ReadRefresh`, etc.).
    pub permission: Option<String>,
    /// Table-level DAX filter predicates (`(table_name, dax_filter)`).
    pub table_filters: Vec<(String, String)>,
}

/// Normalizes a column data type string across TMSCHEMA, BIM, TMDL, and MS-XLDM into `PascalCase`.
#[must_use]
pub fn normalize_data_type(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "string" | "text" => "String".to_owned(),
        "int64" | "integer" | "bigint" | "smallint" | "tinyint" => "Int64".to_owned(),
        "double" | "single" | "float" | "float64" | "real" => "Double".to_owned(),
        "datetime" | "date" => "DateTime".to_owned(),
        "decimal" | "currency" => "Decimal".to_owned(),
        "boolean" | "bool" => "Boolean".to_owned(),
        "binary" => "Binary".to_owned(),
        "unknown" | "" => "Unknown".to_owned(),
        _ => pascal_first(raw.trim()),
    }
}

/// Normalizes a partition storage mode across TMSCHEMA, BIM, and TMDL into `PascalCase`.
#[must_use]
pub fn normalize_partition_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "import" => "Import".to_owned(),
        "directquery" => "DirectQuery".to_owned(),
        "default" => "Default".to_owned(),
        "dual" => "Dual".to_owned(),
        "push" => "Push".to_owned(),
        "directlake" => "DirectLake".to_owned(),
        "" => "Unknown".to_owned(),
        _ => pascal_first(raw.trim()),
    }
}

/// Normalizes a partition source type across TMSCHEMA, BIM, and TMDL into `PascalCase`.
#[must_use]
pub fn normalize_partition_source_type(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "m" => "M".to_owned(),
        "calculated" => "Calculated".to_owned(),
        "query" => "Query".to_owned(),
        "entity" => "Entity".to_owned(),
        "policyrange" => "PolicyRange".to_owned(),
        "" | "unknown" => "Unknown".to_owned(),
        _ => pascal_first(raw.trim()),
    }
}

/// Normalizes relationship cross-filtering behavior into `PascalCase` (`OneDirection`, `BothDirections`).
#[must_use]
pub fn normalize_cross_filtering_behavior(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "onedirection" | "one" | "" => "OneDirection".to_owned(),
        "bothdirections" | "both" => "BothDirections".to_owned(),
        "automatic" => "Automatic".to_owned(),
        _ => pascal_first(raw.trim()),
    }
}

/// Normalizes a single relationship cardinality end (`One`, `Many`, `None`).
#[must_use]
pub fn normalize_cardinality_end(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "one" | "1" => "One".to_owned(),
        "many" | "*" | "m" => "Many".to_owned(),
        "none" | "0" => "None".to_owned(),
        _ => pascal_first(raw.trim()),
    }
}

fn pascal_first(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + chars.as_str()
    })
}
