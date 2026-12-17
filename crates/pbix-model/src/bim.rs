//! Parser for Power BI `DataModelSchema` (inside `.pbit` templates, UTF-16LE JSON)
//! and standalone Tabular `model.bim` (UTF-8 JSON) files.

use serde_json::Value;

use crate::error::{Error, Result};
use crate::schema::{
    Column, Hierarchy, Measure, Partition, Relationship, Role, SemanticModel, Table,
    normalize_cardinality_end, normalize_cross_filtering_behavior, normalize_data_type,
    normalize_partition_mode, normalize_partition_source_type,
};
use crate::tmschema::ModelExpression;

/// Extracted semantic model and shared M expressions from a `DataModelSchema` / `model.bim` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BimModel {
    /// Parsed semantic model.
    pub model: SemanticModel,
    /// Shared Power Query M expressions / parameters declared under `model.expressions`.
    pub expressions: Vec<ModelExpression>,
}

/// Parses raw `DataModelSchema` (UTF-16LE or UTF-8 JSON) or `model.bim` bytes.
pub fn parse_bim_bytes(bytes: &[u8]) -> Result<BimModel> {
    let text = decode_json_text(bytes)?;
    parse_bim_str(&text)
}

/// Parses a `DataModelSchema` / `model.bim` JSON string.
pub fn parse_bim_str(json: &str) -> Result<BimModel> {
    let root: Value = serde_json::from_str(json)?;
    let name = root
        .get("name")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let compatibility_level = root.get("compatibilityLevel").and_then(Value::as_i64);

    let model_obj = root.get("model").unwrap_or(&root);
    let culture = model_obj
        .get("culture")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    let tables = model_obj
        .get("tables")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().map(parse_table).collect())
        .unwrap_or_default();

    let relationships = model_obj
        .get("relationships")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(parse_relationship).collect())
        .unwrap_or_default();

    let roles = model_obj
        .get("roles")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(parse_role).collect())
        .unwrap_or_default();

    let expressions = model_obj
        .get("expressions")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(parse_expression).collect())
        .unwrap_or_default();

    Ok(BimModel {
        model: SemanticModel {
            name,
            compatibility_level,
            culture,
            tables,
            relationships,
            roles,
        },
        expressions,
    })
}

fn parse_table(val: &Value) -> Table {
    let columns = val
        .get("columns")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().map(parse_column).collect())
        .unwrap_or_default();
    let measures = val
        .get("measures")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().map(parse_measure).collect())
        .unwrap_or_default();
    let hierarchies = val
        .get("hierarchies")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().map(parse_hierarchy).collect())
        .unwrap_or_default();
    let partitions = val
        .get("partitions")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().map(parse_partition).collect())
        .unwrap_or_default();

    Table {
        name: val
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        description: val
            .get("description")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        is_hidden: val
            .get("isHidden")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        columns,
        measures,
        hierarchies,
        partitions,
    }
}

fn parse_column(val: &Value) -> Column {
    Column {
        name: val
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        data_type: normalize_data_type(
            val.get("dataType")
                .and_then(Value::as_str)
                .unwrap_or("Unknown"),
        ),
        source_column: val
            .get("sourceColumn")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        expression: val.get("expression").and_then(join_expression_lines),
        format_string: val
            .get("formatString")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        is_hidden: val
            .get("isHidden")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }
}

fn parse_measure(val: &Value) -> Measure {
    Measure {
        name: val
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        expression: val
            .get("expression")
            .and_then(join_expression_lines)
            .unwrap_or_default(),
        display_folder: val
            .get("displayFolder")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        format_string: val
            .get("formatString")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        description: val
            .get("description")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        is_hidden: val
            .get("isHidden")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }
}

fn parse_hierarchy(val: &Value) -> Hierarchy {
    let levels = val
        .get("levels")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|l| {
                    l.get("column")
                        .or_else(|| l.get("name"))
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned)
                })
                .collect()
        })
        .unwrap_or_default();
    Hierarchy {
        name: val
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        levels,
    }
}

fn parse_partition(val: &Value) -> Partition {
    let source = val.get("source");
    let source_type = normalize_partition_source_type(
        source
            .and_then(|s| s.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("Unknown"),
    );
    let expression = source
        .and_then(|s| s.get("expression").or_else(|| s.get("query")))
        .and_then(join_expression_lines)
        .unwrap_or_default();
    Partition {
        name: val
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        mode: normalize_partition_mode(val.get("mode").and_then(Value::as_str).unwrap_or("Import")),
        source_type,
        expression,
    }
}

fn parse_relationship(val: &Value) -> Option<Relationship> {
    let from_table = val.get("fromTable")?.as_str()?.to_owned();
    let from_column = val.get("fromColumn")?.as_str()?.to_owned();
    let to_table = val.get("toTable")?.as_str()?.to_owned();
    let to_column = val.get("toColumn")?.as_str()?.to_owned();

    let from_card = normalize_cardinality_end(
        val.get("fromCardinality")
            .and_then(Value::as_str)
            .unwrap_or("Many"),
    );
    let to_card = normalize_cardinality_end(
        val.get("toCardinality")
            .and_then(Value::as_str)
            .unwrap_or("One"),
    );

    Some(Relationship {
        name: val
            .get("name")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        from_table,
        from_column,
        to_table,
        to_column,
        is_active: val.get("isActive").and_then(Value::as_bool).unwrap_or(true),
        cross_filtering_behavior: normalize_cross_filtering_behavior(
            val.get("crossFilteringBehavior")
                .and_then(Value::as_str)
                .unwrap_or("OneDirection"),
        ),
        cardinality: format!("{from_card}To{to_card}"),
    })
}

fn parse_role(val: &Value) -> Option<Role> {
    let name = val.get("name")?.as_str()?.to_owned();
    let permission = val
        .get("modelPermission")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let table_filters = val
        .get("tablePermissions")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|tp| {
                    let table = tp.get("name")?.as_str()?.to_owned();
                    let filter = tp.get("filterExpression").and_then(join_expression_lines)?;
                    Some((table, filter))
                })
                .collect()
        })
        .unwrap_or_default();
    Some(Role {
        name,
        permission,
        table_filters,
    })
}

fn parse_expression(val: &Value) -> Option<ModelExpression> {
    let name = val.get("name")?.as_str()?.to_owned();
    let expression = val.get("expression").and_then(join_expression_lines)?;
    Some(ModelExpression {
        name,
        description: val
            .get("description")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        expression,
    })
}

fn join_expression_lines(val: &Value) -> Option<String> {
    match val {
        Value::String(s) => Some(s.clone()),
        Value::Array(arr) => {
            let lines: Vec<&str> = arr.iter().filter_map(Value::as_str).collect();
            Some(lines.join("\n"))
        }
        _ => None,
    }
}

fn decode_json_text(bytes: &[u8]) -> Result<String> {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return decode_utf16le(&bytes[2..]);
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8(bytes[3..].to_vec())
            .map_err(|e| Error::InvalidMashup(format!("invalid UTF-8 DataModelSchema: {e}")));
    }
    if bytes.len() >= 2 && bytes[0] == b'{' && bytes[1] == 0 {
        return decode_utf16le(bytes);
    }
    if let Ok(s) = core::str::from_utf8(bytes) {
        return Ok(s.to_owned());
    }
    decode_utf16le(bytes)
}

fn decode_utf16le(bytes: &[u8]) -> Result<String> {
    if !bytes.len().is_multiple_of(2) {
        return Err(Error::InvalidMashup(
            "odd byte length in UTF-16LE DataModelSchema".into(),
        ));
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes)
        .collect();
    String::from_utf16(&units)
        .map_err(|e| Error::InvalidMashup(format!("invalid UTF-16LE DataModelSchema: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_bim_types_modes_and_cardinalities_to_pascal_case() {
        let json = r#"{
            "name": "SemanticModel",
            "compatibilityLevel": 1601,
            "model": {
                "culture": "en-US",
                "tables": [{
                    "name": "Sales",
                    "columns": [{"name": "OrderDate", "dataType": "dateTime"}, {"name": "Qty", "dataType": "int64"}],
                    "partitions": [{"name": "p1", "mode": "directQuery", "source": {"type": "m", "expression": ["let", "  x = 1", "in x"]}}]
                }],
                "relationships": [{
                    "fromTable": "Sales",
                    "fromColumn": "Qty",
                    "toTable": "Dim",
                    "toColumn": "Id",
                    "fromCardinality": "many",
                    "toCardinality": "one",
                    "crossFilteringBehavior": "bothDirections"
                }]
            }
        }"#;
        let parsed = parse_bim_str(json).expect("parse BIM");
        assert_eq!(parsed.model.tables[0].columns[0].data_type, "DateTime");
        assert_eq!(parsed.model.tables[0].columns[1].data_type, "Int64");
        assert_eq!(parsed.model.tables[0].partitions[0].mode, "DirectQuery");
        assert_eq!(parsed.model.tables[0].partitions[0].source_type, "M");
        assert_eq!(parsed.model.relationships[0].cardinality, "ManyToOne");
        assert_eq!(
            parsed.model.relationships[0].cross_filtering_behavior,
            "BothDirections"
        );
    }
}
