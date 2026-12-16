//! PowerPivot `.xlsx` embedded ABF XML metadata extractor (`*.cub.xml`, `*.dim.xml`, `*.tbl.xml`).
//!
//! PowerPivot Excel workbooks store their VertiPaq schema in MS-XLDM XML metadata
//! files instead of `metadata.sqlitedb`. This module extracts the same
//! [`ExtractedMetadata`] (`SemanticModel` + `ColumnStorageBinding`s with pre-parsed
//! segment descriptors) so `vertipaq` can decode PowerPivot tables uniformly.

use std::collections::HashMap;

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::error::{Error, Result};
use crate::schema::{Column, SemanticModel, Table};
use crate::tmschema::{ColumnStorageBinding, ExtractedMetadata, SegmentMetaDescriptor};

/// Extracts a [`SemanticModel`] and VertiPaq [`ColumnStorageBinding`]s from a map
/// of ABF XML virtual filenames -> UTF-8 XML contents (plus the full ABF file listing
/// for matching `.hidx` files).
pub fn extract_from_xldm_xml<S: std::hash::BuildHasher>(
    xml_files: &HashMap<String, String, S>,
    all_abf_filenames: &[String],
) -> Result<ExtractedMetadata> {
    // 1. Find cube dimensions (`Model.<n>.cub.xml`): maps DimensionID -> friendly TableName.
    let mut cube_dims: Vec<(String, String, bool)> = Vec::new();
    for (fname, content) in xml_files {
        if fname.to_ascii_lowercase().ends_with(".cub.xml") {
            cube_dims = parse_cub_dimensions(content)?;
            break;
        }
    }

    // 2. Parse each `<DimId>.<n>.dim.xml`: maps DimensionID -> Vec<DimAttribute>.
    let mut dims: HashMap<String, Vec<DimAttribute>> = HashMap::new();
    for (fname, content) in xml_files {
        if let Some(dim_id) = strip_versioned_suffix(fname, ".dim.xml") {
            dims.insert(dim_id.to_owned(), parse_dim_attributes(content)?);
        }
    }

    // 3. Parse each non-system `<DimId>.<n>.tbl.xml` (`!` containing `$`).
    let mut tbls: HashMap<String, HashMap<String, TblColumnInfo>> = HashMap::new();
    for (fname, content) in xml_files {
        if let Some(dim_id) = strip_versioned_suffix(fname, ".tbl.xml")
            && !dim_id.contains('$')
        {
            tbls.insert(dim_id.to_owned(), parse_tbl_xml(content)?);
        }
    }

    // If no cub.xml was present, synthesize dimension list from discovered .dim.xml keys.
    if cube_dims.is_empty() {
        let mut keys: Vec<String> = dims.keys().cloned().collect();
        keys.sort();
        for k in keys {
            cube_dims.push((k.clone(), k, true));
        }
    }

    let mut tables = Vec::new();
    let mut storage_bindings = Vec::new();

    for (dim_id, table_name, visible) in cube_dims {
        let Some(attrs) = dims.get(&dim_id) else {
            continue;
        };
        let tbl_cols = tbls.get(&dim_id);
        let mut columns = Vec::new();

        for attr in attrs {
            if attr.name == "RowNumber" || attr.id == "RowNumber" {
                continue;
            }
            let storage_name = if attr.id.is_empty() {
                &attr.name
            } else {
                &attr.id
            };
            let amo_code = ssas_type_to_amo_code(&attr.data_type);
            columns.push(Column {
                name: attr.name.clone(),
                data_type: ssas_type_display(&attr.data_type).to_owned(),
                source_column: Some(storage_name.clone()),
                expression: None,
                format_string: None,
                is_hidden: !visible,
            });

            if let Some(col_info) = tbl_cols.and_then(|m| m.get(storage_name)) {
                let hidx_file = find_hidx_for_column(all_abf_filenames, &dim_id, storage_name);
                if !col_info.idf_files.is_empty() {
                    storage_bindings.push(ColumnStorageBinding {
                        table_name: table_name.clone(),
                        column_name: attr.name.clone(),
                        data_type_code: amo_code,
                        dictionary_file: col_info.dictionary_file.clone(),
                        hidx_file,
                        idf_files: col_info.idf_files.clone(),
                        base_id: col_info.base_id,
                        magnitude: col_info.magnitude,
                        is_nullable: col_info.is_nullable,
                        cardinality: col_info.cardinality,
                        segment_metas: Some(col_info.segments.clone()),
                    });
                }
            }
        }

        tables.push(Table {
            name: table_name,
            is_hidden: !visible,
            columns,
            ..Table::default()
        });
    }

    Ok(ExtractedMetadata {
        model: SemanticModel {
            tables,
            ..SemanticModel::default()
        },
        expressions: Vec::new(),
        storage_bindings,
    })
}

fn strip_versioned_suffix<'a>(fname: &'a str, suffix: &str) -> Option<&'a str> {
    let lower = fname.to_ascii_lowercase();
    if !lower.ends_with(suffix) {
        return None;
    }
    let without_suffix = &fname[..fname.len() - suffix.len()];
    let (prefix, ver) = without_suffix.rsplit_once('.')?;
    if !ver.is_empty() && ver.bytes().all(|b| b.is_ascii_digit()) {
        Some(prefix)
    } else {
        None
    }
}

fn find_hidx_for_column(files: &[String], dim_id: &str, col_name: &str) -> Option<String> {
    let needle = format!("H${dim_id}${col_name}.");
    files
        .iter()
        .find(|f| {
            std::path::Path::new(f)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("hidx"))
                && f.contains(&needle)
        })
        .cloned()
}

fn parse_cub_dimensions(xml: &str) -> Result<Vec<(String, String, bool)>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut result = Vec::new();
    let mut in_dimensions = false;
    let mut in_dim = false;
    let mut dim_depth = 0usize;
    let mut cur_tag = String::new();
    let mut text_buf = String::new();

    let mut dim_id = String::new();
    let mut name = String::new();
    let mut visible = true;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let qn = e.name();
                let tag = local_name(qn.as_ref());
                if tag == "Dimensions" && !in_dim {
                    in_dimensions = true;
                } else if in_dimensions && tag == "Dimension" && !in_dim {
                    in_dim = true;
                    dim_depth = 1;
                    dim_id.clear();
                    name.clear();
                    visible = true;
                } else if in_dim {
                    dim_depth += 1;
                    if dim_depth == 2 {
                        tag.clone_into(&mut cur_tag);
                        text_buf.clear();
                    }
                }
            }
            Ok(Event::Text(e)) if in_dim && dim_depth == 2 => {
                text_buf.push_str(&e.xml10_content());
            }
            Ok(Event::GeneralRef(e)) if in_dim && dim_depth == 2 => {
                append_xml_ref(&mut text_buf, &e)?;
            }
            Ok(Event::End(e)) => {
                let qn = e.name();
                let tag = local_name(qn.as_ref());
                if in_dim {
                    if dim_depth == 2 {
                        let val = text_buf.trim();
                        match cur_tag.as_str() {
                            "DimensionID" => val.clone_into(&mut dim_id),
                            "Name" => val.clone_into(&mut name),
                            "Visible" => visible = !val.eq_ignore_ascii_case("false"),
                            _ => {}
                        }
                        cur_tag.clear();
                        text_buf.clear();
                    }
                    dim_depth -= 1;
                    if dim_depth == 0 {
                        if !dim_id.is_empty() {
                            result.push((
                                core::mem::take(&mut dim_id),
                                if name.is_empty() {
                                    String::new()
                                } else {
                                    core::mem::take(&mut name)
                                },
                                visible,
                            ));
                        }
                        in_dim = false;
                    }
                } else if tag == "Dimensions" {
                    in_dimensions = false;
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => return Err(Error::InvalidMashup(format!("cub.xml parse error: {err}"))),
        }
    }

    Ok(result)
}

#[derive(Debug, Clone, Default)]
struct DimAttribute {
    id: String,
    name: String,
    data_type: String,
}

fn parse_dim_attributes(xml: &str) -> Result<Vec<DimAttribute>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut attrs = Vec::new();
    let mut in_attr = false;
    let mut attr_depth = 0usize;
    let mut in_key_col = false;
    let mut cur_tag = String::new();
    let mut text_buf = String::new();
    let mut cur = DimAttribute::default();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let qn = e.name();
                let tag = local_name(qn.as_ref());
                if !in_attr && tag == "Attribute" {
                    in_attr = true;
                    attr_depth = 1;
                    in_key_col = false;
                    cur = DimAttribute::default();
                } else if in_attr {
                    attr_depth += 1;
                    if tag == "KeyColumn" {
                        in_key_col = true;
                    }
                    tag.clone_into(&mut cur_tag);
                    text_buf.clear();
                }
            }
            Ok(Event::Text(e)) if in_attr => {
                text_buf.push_str(&e.xml10_content());
            }
            Ok(Event::GeneralRef(e)) if in_attr => {
                append_xml_ref(&mut text_buf, &e)?;
            }
            Ok(Event::End(e)) => {
                let qn = e.name();
                let tag = local_name(qn.as_ref());
                if in_attr {
                    let val = text_buf.trim();
                    if attr_depth == 2 {
                        match cur_tag.as_str() {
                            "ID" => val.clone_into(&mut cur.id),
                            "Name" => val.clone_into(&mut cur.name),
                            _ => {}
                        }
                    } else if in_key_col && cur_tag == "DataType" && cur.data_type.is_empty() {
                        val.clone_into(&mut cur.data_type);
                    }
                    if tag == "KeyColumn" {
                        in_key_col = false;
                    }
                    cur_tag.clear();
                    text_buf.clear();
                    attr_depth -= 1;
                    if attr_depth == 0 {
                        if !cur.name.is_empty() || !cur.id.is_empty() {
                            if cur.name.is_empty() {
                                cur.name.clone_from(&cur.id);
                            }
                            attrs.push(core::mem::take(&mut cur));
                        }
                        in_attr = false;
                    }
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => return Err(Error::InvalidMashup(format!("dim.xml parse error: {err}"))),
        }
    }

    Ok(attrs)
}

#[derive(Debug, Clone, Default)]
struct TblColumnInfo {
    dictionary_file: Option<String>,
    idf_files: Vec<String>,
    base_id: Option<i64>,
    magnitude: Option<f64>,
    is_nullable: bool,
    cardinality: Option<i64>,
    segments: Vec<SegmentMetaDescriptor>,
}

/// Recursive `XMObject` tree node for `.tbl.xml`.
#[derive(Debug, Clone, Default)]
struct XmlNode {
    tag: String,
    class_attr: String,
    name_attr: String,
    text: String,
    children: Vec<Self>,
}

fn parse_tbl_xml(xml: &str) -> Result<HashMap<String, TblColumnInfo>> {
    let root = parse_xml_tree(xml)?;
    let mut cols = HashMap::new();

    // Locate `<Collections>/<Collection><Name>Columns</Name> ... <XMObject class="XMRawColumn">`
    let Some(columns_coll) = find_collection(&root, "Columns") else {
        return Ok(cols);
    };

    for obj in &columns_coll.children {
        if obj.tag == "XMObject" && obj.class_attr == "XMRawColumn" {
            let info = extract_raw_column_info(obj);
            cols.insert(obj.name_attr.clone(), info);
        }
    }

    Ok(cols)
}

fn extract_raw_column_info(col_obj: &XmlNode) -> TblColumnInfo {
    let mut info = TblColumnInfo {
        is_nullable: true,
        ..TblColumnInfo::default()
    };

    // Cardinality from Members/IntrinsicHierarchy/XMObject/Properties/DistinctDataIDs
    if let Some(hier) = find_member_object(col_obj, "IntrinsicHierarchy")
        && let Some(d) = find_prop(hier, "DistinctDataIDs")
    {
        info.cardinality = d.parse().ok();
    }

    // DataObjects: dictionary (.dictionary), value dictionary (BaseId/Magnitude/Nullable), and .idf
    if let Some(dos) = col_obj.children.iter().find(|c| c.tag == "DataObjects") {
        for data_obj in dos.children.iter().filter(|c| c.tag == "DataObject") {
            for inner in data_obj.children.iter().filter(|c| c.tag == "XMObject") {
                if inner.class_attr.starts_with("XMHashDataDictionary")
                    && !inner.name_attr.is_empty()
                {
                    info.dictionary_file = Some(inner.name_attr.clone());
                } else if inner.class_attr.starts_with("XMValueDataDictionary") {
                    if let Some(v) = find_prop(inner, "BaseId") {
                        info.base_id = v.parse().ok();
                    }
                    if let Some(v) = find_prop(inner, "Magnitude") {
                        info.magnitude = v.parse().ok();
                    }
                } else if inner.class_attr == "XMRawColumnPartitionDataObject"
                    && !inner.name_attr.is_empty()
                {
                    info.idf_files.push(inner.name_attr.clone());
                }
                if let Some(v) = find_prop(inner, "Nullable") {
                    info.is_nullable = v.eq_ignore_ascii_case("true");
                }
            }
        }
    }

    // Segments collection
    if let Some(seg_coll) = find_collection(col_obj, "Segments") {
        for seg in seg_coll
            .children
            .iter()
            .filter(|c| c.tag == "XMObject" && c.class_attr == "XMColumnSegment")
        {
            let records = find_prop(seg, "Records")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let has_nulls = find_member_object(seg, "ColumnSegmentStats")
                .and_then(|st| find_prop(st, "HasNulls"))
                .is_some_and(|s| s.eq_ignore_ascii_case("true"));

            let mut count_bit_packed = 0u64;
            let mut bit_width = 0u32;
            let mut min_data_id = 0u32;

            if let Some(sub) = find_member_object(seg, "SubSegment") {
                count_bit_packed = find_prop(sub, "Records")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                if let Some(ci) = find_member_object(sub, "CompressionInfo") {
                    bit_width = extract_bit_width_from_class(&ci.class_attr);
                    min_data_id = find_prop(ci, "Min")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                }
            }
            if bit_width == 0
                && let Some(ci) = find_member_object(seg, "CompressionInfo")
            {
                bit_width = extract_bit_width_from_class(&ci.class_attr);
                if let Some(sub_ci) = find_member_object(ci, "SubCompression") {
                    let sub_bw = extract_bit_width_from_class(&sub_ci.class_attr);
                    if sub_bw > 0 {
                        bit_width = sub_bw;
                    }
                    if min_data_id == 0 {
                        min_data_id = find_prop(sub_ci, "Min")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0);
                    }
                }
            }

            info.segments.push(SegmentMetaDescriptor {
                records,
                bit_width,
                min_data_id,
                has_nulls,
                count_bit_packed,
            });
        }
    }

    info
}

fn extract_bit_width_from_class(class_name: &str) -> u32 {
    // Innermost `<N>` inside e.g. `XMHybridRLECompressionInfo<class XMRENoSplitCompressionInfo<12>>`.
    let mut last = 0u32;
    let bytes = class_name.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end > start && end < bytes.len() && bytes[end] == b'>' {
                if let Ok(n) = class_name[start..end].parse::<u32>() {
                    last = n;
                }
                i = end;
            }
        }
        i += 1;
    }
    last
}

fn find_collection<'a>(node: &'a XmlNode, name: &str) -> Option<&'a XmlNode> {
    let colls = node.children.iter().find(|c| c.tag == "Collections")?;
    colls.children.iter().find(|c| {
        c.tag == "Collection"
            && c.children
                .iter()
                .any(|ch| ch.tag == "Name" && ch.text.trim() == name)
    })
}

fn find_member_object<'a>(node: &'a XmlNode, member_name: &str) -> Option<&'a XmlNode> {
    let members = node.children.iter().find(|c| c.tag == "Members")?;
    let member = members.children.iter().find(|c| {
        c.tag == "Member"
            && c.children
                .iter()
                .any(|ch| ch.tag == "Name" && ch.text.trim() == member_name)
    })?;
    member.children.iter().find(|c| c.tag == "XMObject")
}

fn find_prop<'a>(node: &'a XmlNode, prop_name: &str) -> Option<&'a str> {
    let props = node.children.iter().find(|c| c.tag == "Properties")?;
    props
        .children
        .iter()
        .find(|c| c.tag == prop_name)
        .map(|c| c.text.trim())
}

fn parse_xml_tree(xml: &str) -> Result<XmlNode> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut stack: Vec<XmlNode> = Vec::new();
    let mut root: Option<XmlNode> = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                stack.push(build_xml_node(&e)?);
            }
            Ok(Event::Empty(e)) => {
                let node = build_xml_node(&e)?;
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else {
                    root = Some(node);
                }
            }
            Ok(Event::Text(e)) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&e.xml10_content());
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if let Some(top) = stack.last_mut() {
                    append_xml_ref(&mut top.text, &e)?;
                }
            }
            Ok(Event::End(_)) => {
                if let Some(node) = stack.pop() {
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(node);
                    } else {
                        root = Some(node);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => return Err(Error::InvalidMashup(format!("tbl.xml parse error: {err}"))),
        }
    }

    root.ok_or_else(|| Error::InvalidMashup("empty XML document".into()))
}

fn build_xml_node(e: &quick_xml::events::BytesStart<'_>) -> Result<XmlNode> {
    let mut class_attr = String::new();
    let mut name_attr = String::new();
    for attr in e.attributes().flatten() {
        let key = local_name(attr.key.as_ref());
        if key == "class" || key == "name" {
            let val = attr
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map_err(|err| Error::InvalidMashup(format!("XML attr error: {err}")))?;
            if key == "class" {
                class_attr = val.into_owned();
            } else {
                name_attr = val.into_owned();
            }
        }
    }
    Ok(XmlNode {
        tag: local_name(e.name().as_ref()).to_owned(),
        class_attr,
        name_attr,
        text: String::new(),
        children: Vec::new(),
    })
}

fn local_name(raw: &str) -> &str {
    raw.rsplit(':').next().unwrap_or(raw)
}

fn append_xml_ref(buf: &mut String, e: &quick_xml::events::BytesRef<'_>) -> Result<()> {
    if let Some(ch) = e
        .resolve_char_ref()
        .map_err(|err| Error::InvalidMashup(err.to_string()))?
    {
        buf.push(ch);
    } else if let Some(entity) = quick_xml::escape::resolve_xml_entity(e.as_ref()) {
        buf.push_str(entity);
    }
    Ok(())
}

fn ssas_type_to_amo_code(ssas: &str) -> i64 {
    match ssas {
        "Integer" | "BigInt" | "SmallInt" | "TinyInt" => 6,
        "Double" | "Single" => 8,
        "Date" => 9,
        "Currency" => 10,
        "Boolean" => 11,
        "Binary" => 17,
        _ => 2,
    }
}

fn ssas_type_display(ssas: &str) -> &'static str {
    match ssas {
        "Integer" | "BigInt" | "SmallInt" | "TinyInt" => "Int64",
        "Double" | "Single" => "Double",
        "Date" => "DateTime",
        "Currency" => "Decimal",
        "Boolean" => "Boolean",
        "Binary" => "Binary",
        _ => "String",
    }
}
