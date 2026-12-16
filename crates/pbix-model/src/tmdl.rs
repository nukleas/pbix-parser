//! Pure-Rust Tabular Model Definition Language (TMDL) parser for `.pbip` projects.
//!
//! Parses `database.tmdl`, `model.tmdl`, `relationships.tmdl`, `expressions.tmdl`,
//! `tables/*.tmdl`, and `roles/*.tmdl` into the unified [`SemanticModel`] representation.

use std::collections::HashMap;
use std::path::Path;

use crate::bim::BimModel;
use crate::error::Result;
use crate::schema::{
    Column, Hierarchy, Measure, Partition, Relationship, Role, SemanticModel, Table,
    normalize_cardinality_end, normalize_cross_filtering_behavior, normalize_data_type,
    normalize_partition_mode, normalize_partition_source_type,
};
use crate::tmschema::ModelExpression;

/// Parses a TMDL `definition/` directory from disk into a [`BimModel`].
pub fn parse_tmdl_dir(definition_dir: &Path) -> Result<BimModel> {
    let mut files = HashMap::new();
    collect_tmdl_files(definition_dir, definition_dir, &mut files)?;
    Ok(parse_tmdl_files(&files))
}

fn collect_tmdl_files(root: &Path, dir: &Path, out: &mut HashMap<String, String>) -> Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_tmdl_files(root, &path, out)?;
        } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("tmdl"))
            && let Ok(rel) = path.strip_prefix(root)
        {
            let key = rel.to_string_lossy().replace('\\', "/");
            let text = std::fs::read_to_string(&path)?;
            out.insert(key, text);
        }
    }
    Ok(())
}

/// Parses an in-memory map of relative TMDL paths (e.g., `model.tmdl`,
/// `tables/Sales.tmdl`, `relationships.tmdl`, `roles/Reader.tmdl`) into a [`BimModel`].
#[must_use]
pub fn parse_tmdl_files<S: std::hash::BuildHasher>(files: &HashMap<String, String, S>) -> BimModel {
    let mut model = SemanticModel::default();
    let mut expressions = Vec::new();

    if let Some(db_text) = find_ci(files, "database.tmdl") {
        parse_database_tmdl(db_text, &mut model);
    }
    if let Some(model_text) = find_ci(files, "model.tmdl") {
        parse_model_tmdl(model_text, &mut model);
    }
    if let Some(rel_text) = find_ci(files, "relationships.tmdl") {
        model.relationships = parse_relationships_tmdl(rel_text);
    }
    if let Some(expr_text) = find_ci(files, "expressions.tmdl") {
        expressions = parse_expressions_tmdl(expr_text);
    }

    let mut table_keys: Vec<&String> = files
        .keys()
        .filter(|k| k.to_ascii_lowercase().starts_with("tables/"))
        .collect();
    table_keys.sort();
    for key in table_keys {
        if let Some(text) = files.get(key)
            && let Some(table) = parse_table_tmdl(text)
        {
            model.tables.push(table);
        }
    }

    let mut role_keys: Vec<&String> = files
        .keys()
        .filter(|k| k.to_ascii_lowercase().starts_with("roles/"))
        .collect();
    role_keys.sort();
    for key in role_keys {
        if let Some(text) = files.get(key)
            && let Some(role) = parse_role_tmdl(text)
        {
            model.roles.push(role);
        }
    }

    BimModel { model, expressions }
}

fn find_ci<'a, S: std::hash::BuildHasher>(
    files: &'a HashMap<String, String, S>,
    target: &str,
) -> Option<&'a str> {
    files
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(target))
        .map(|(_, v)| v.as_str())
}

fn parse_database_tmdl(text: &str, model: &mut SemanticModel) {
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("database ") {
            model.name = Some(unquote_ident(rest));
        } else if let Some(rest) = line.strip_prefix("compatibilityLevel:") {
            model.compatibility_level = rest.trim().parse().ok();
        }
    }
}

fn parse_model_tmdl(text: &str, model: &mut SemanticModel) {
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("culture:") {
            model.culture = Some(rest.trim().to_owned());
        } else if model.name.is_none()
            && let Some(rest) = line.strip_prefix("model ")
        {
            model.name = Some(unquote_ident(rest));
        }
    }
}

fn parse_relationships_tmdl(text: &str) -> Vec<Relationship> {
    let mut rels = Vec::new();
    let mut current: Option<Relationship> = None;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("///") {
            continue;
        }
        if let Some(rest) = line.strip_prefix("relationship ") {
            if let Some(r) = current.take() {
                rels.push(r);
            }
            current = Some(Relationship {
                name: Some(unquote_ident(rest)),
                is_active: true,
                cross_filtering_behavior: "OneDirection".to_owned(),
                cardinality: "ManyToOne".to_owned(),
                ..Relationship::default()
            });
            continue;
        }
        let Some(ref mut r) = current else {
            continue;
        };
        if let Some(rest) = line.strip_prefix("fromColumn:") {
            let (t, c) = split_qualified_column(rest.trim());
            r.from_table = t;
            r.from_column = c;
        } else if let Some(rest) = line.strip_prefix("toColumn:") {
            let (t, c) = split_qualified_column(rest.trim());
            r.to_table = t;
            r.to_column = c;
        } else if let Some(rest) = line.strip_prefix("crossFilteringBehavior:") {
            r.cross_filtering_behavior = normalize_cross_filtering_behavior(rest);
        } else if let Some(rest) = line.strip_prefix("isActive:") {
            r.is_active = rest.trim().eq_ignore_ascii_case("true");
        } else if let Some(rest) = line.strip_prefix("fromCardinality:") {
            let to = r.cardinality.split("To").nth(1).unwrap_or("One").to_owned();
            r.cardinality = format!("{}To{to}", normalize_cardinality_end(rest));
        } else if let Some(rest) = line.strip_prefix("toCardinality:") {
            let from = r
                .cardinality
                .split("To")
                .next()
                .unwrap_or("Many")
                .to_owned();
            r.cardinality = format!("{from}To{}", normalize_cardinality_end(rest));
        }
    }
    if let Some(r) = current {
        rels.push(r);
    }
    rels
}

fn parse_expressions_tmdl(text: &str) -> Vec<ModelExpression> {
    let lines: Vec<&str> = text.lines().collect();
    let mut exprs = Vec::new();
    let mut idx = 0usize;
    let mut pending_doc: Vec<String> = Vec::new();

    while idx < lines.len() {
        let trimmed = lines[idx].trim();
        if let Some(doc) = trimmed.strip_prefix("///") {
            pending_doc.push(doc.trim().to_owned());
            idx += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("expression ") {
            let base_indent = indent_level(lines[idx]);
            let (name, inline_expr) = split_decl_and_expr(rest);
            let mut body_lines = Vec::new();
            if !inline_expr.is_empty() {
                body_lines.push(inline_expr);
            }
            idx += 1;
            while idx < lines.len() {
                let l = lines[idx];
                let t = l.trim();
                if t.is_empty() {
                    idx += 1;
                    continue;
                }
                let ind = indent_level(l);
                if ind <= base_indent {
                    break;
                }
                // Stop capturing expression lines at TMDL property directives.
                if is_expression_property(t) {
                    idx += 1;
                    continue;
                }
                body_lines.push(t.to_owned());
                idx += 1;
            }
            let description = if pending_doc.is_empty() {
                None
            } else {
                Some(pending_doc.join("\n"))
            };
            pending_doc.clear();
            exprs.push(ModelExpression {
                name,
                description,
                expression: body_lines.join("\n"),
            });
        } else {
            if !trimmed.is_empty() {
                pending_doc.clear();
            }
            idx += 1;
        }
    }

    exprs
}

#[allow(clippy::too_many_lines)]
fn parse_table_tmdl(text: &str) -> Option<Table> {
    let lines: Vec<&str> = text.lines().collect();
    let mut table: Option<Table> = None;
    let mut idx = 0usize;
    let mut pending_doc: Vec<String> = Vec::new();

    while idx < lines.len() {
        let line = lines[idx];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            idx += 1;
            continue;
        }
        if let Some(doc) = trimmed.strip_prefix("///") {
            pending_doc.push(doc.trim().to_owned());
            idx += 1;
            continue;
        }

        let ind = indent_level(line);
        if ind == 0
            && let Some(rest) = trimmed.strip_prefix("table ")
        {
            table = Some(Table {
                name: unquote_ident(rest),
                description: take_doc(&mut pending_doc),
                ..Table::default()
            });
            idx += 1;
            continue;
        }

        let Some(ref mut tbl) = table else {
            idx += 1;
            continue;
        };

        if ind == 1 && (trimmed == "isHidden" || trimmed == "isHidden: true") {
            tbl.is_hidden = true;
            pending_doc.clear();
            idx += 1;
        } else if ind == 1
            && let Some(rest) = trimmed.strip_prefix("column ")
        {
            let (col, next_idx) = parse_tmdl_column(&lines, idx, rest);
            pending_doc.clear();
            tbl.columns.push(col);
            idx = next_idx;
        } else if ind == 1
            && let Some(rest) = trimmed.strip_prefix("measure ")
        {
            let desc = take_doc(&mut pending_doc);
            let (meas, next_idx) = parse_tmdl_measure(&lines, idx, rest, desc);
            tbl.measures.push(meas);
            idx = next_idx;
        } else if ind == 1
            && let Some(rest) = trimmed.strip_prefix("hierarchy ")
        {
            pending_doc.clear();
            let (hier, next_idx) = parse_tmdl_hierarchy(&lines, idx, rest);
            tbl.hierarchies.push(hier);
            idx = next_idx;
        } else if ind == 1
            && let Some(rest) = trimmed.strip_prefix("partition ")
        {
            pending_doc.clear();
            let (part, next_idx) = parse_tmdl_partition(&lines, idx, rest);
            tbl.partitions.push(part);
            idx = next_idx;
        } else {
            pending_doc.clear();
            idx += 1;
        }
    }

    table
}

fn parse_tmdl_column(lines: &[&str], start_idx: usize, rest: &str) -> (Column, usize) {
    let base_ind = indent_level(lines[start_idx]);
    let (name, inline_expr) = split_decl_and_expr(rest);
    let mut col = Column {
        name,
        data_type: "Unknown".to_owned(),
        expression: if inline_expr.is_empty() {
            None
        } else {
            Some(inline_expr)
        },
        ..Column::default()
    };

    let mut idx = start_idx + 1;
    let mut in_block_expr = rest.trim_end().ends_with('=');
    let mut expr_lines: Vec<String> = Vec::new();
    while idx < lines.len() {
        let l = lines[idx];
        let t = l.trim();
        if t.is_empty() {
            idx += 1;
            continue;
        }
        let ind = indent_level(l);
        if ind <= base_ind {
            break;
        }
        if let Some(dt) = t.strip_prefix("dataType:") {
            in_block_expr = false;
            col.data_type = normalize_data_type(dt);
        } else if let Some(sc) = t.strip_prefix("sourceColumn:") {
            in_block_expr = false;
            col.source_column = Some(unquote_ident(sc));
        } else if let Some(fs) = t.strip_prefix("formatString:") {
            in_block_expr = false;
            col.format_string = Some(fs.trim().to_owned());
        } else if t == "isHidden" || t == "isHidden: true" {
            in_block_expr = false;
            col.is_hidden = true;
        } else if is_known_member_property(t) {
            in_block_expr = false;
        } else if in_block_expr {
            expr_lines.push(t.to_owned());
        }
        idx += 1;
    }
    if !expr_lines.is_empty() {
        col.expression = Some(expr_lines.join("\n"));
    }
    (col, idx)
}

fn parse_tmdl_measure(
    lines: &[&str],
    start_idx: usize,
    rest: &str,
    description: Option<String>,
) -> (Measure, usize) {
    let base_ind = indent_level(lines[start_idx]);
    let (name, inline_expr) = split_decl_and_expr(rest);
    let mut meas = Measure {
        name,
        description,
        ..Measure::default()
    };

    let mut expr_lines = Vec::new();
    if !inline_expr.is_empty() && inline_expr != "```" {
        expr_lines.push(inline_expr);
    }
    let mut in_fenced = rest.trim_end().ends_with("```");
    let mut in_expr = rest.contains('=');

    let mut idx = start_idx + 1;
    while idx < lines.len() {
        let l = lines[idx];
        let t = l.trim();
        if in_fenced {
            if t == "```" {
                in_fenced = false;
                in_expr = false;
            } else {
                expr_lines.push(t.to_owned());
            }
            idx += 1;
            continue;
        }
        if t.is_empty() {
            idx += 1;
            continue;
        }
        let ind = indent_level(l);
        if ind <= base_ind {
            break;
        }
        if t == "```" {
            in_fenced = true;
        } else if let Some(fs) = t.strip_prefix("formatString:") {
            in_expr = false;
            meas.format_string = Some(fs.trim().to_owned());
        } else if let Some(df) = t.strip_prefix("displayFolder:") {
            in_expr = false;
            meas.display_folder = Some(df.trim().to_owned());
        } else if t == "isHidden" || t == "isHidden: true" {
            in_expr = false;
            meas.is_hidden = true;
        } else if is_known_member_property(t) {
            in_expr = false;
        } else if in_expr {
            expr_lines.push(t.to_owned());
        }
        idx += 1;
    }

    meas.expression = expr_lines.join("\n");
    (meas, idx)
}

fn parse_tmdl_hierarchy(lines: &[&str], start_idx: usize, rest: &str) -> (Hierarchy, usize) {
    let base_ind = indent_level(lines[start_idx]);
    let mut hier = Hierarchy {
        name: unquote_ident(rest),
        levels: Vec::new(),
    };
    let mut idx = start_idx + 1;
    while idx < lines.len() {
        let l = lines[idx];
        let t = l.trim();
        if t.is_empty() {
            idx += 1;
            continue;
        }
        if indent_level(l) <= base_ind {
            break;
        }
        if let Some(col) = t.strip_prefix("column:") {
            hier.levels.push(unquote_ident(col));
        }
        idx += 1;
    }
    (hier, idx)
}

fn parse_tmdl_partition(lines: &[&str], start_idx: usize, rest: &str) -> (Partition, usize) {
    let base_ind = indent_level(lines[start_idx]);
    let (name, source_type) = split_decl_and_expr(rest);
    let mut part = Partition {
        name,
        mode: "Import".to_owned(),
        source_type: if source_type.is_empty() {
            "M".to_owned()
        } else {
            normalize_partition_source_type(&source_type)
        },
        expression: String::new(),
    };

    let mut idx = start_idx + 1;
    let mut in_source = false;
    let mut source_ind = 0usize;
    let mut expr_lines = Vec::new();

    while idx < lines.len() {
        let l = lines[idx];
        let t = l.trim();
        if t.is_empty() {
            idx += 1;
            continue;
        }
        let ind = indent_level(l);
        if ind <= base_ind {
            break;
        }
        if in_source {
            if ind > source_ind {
                expr_lines.push(t.to_owned());
                idx += 1;
                continue;
            }
            in_source = false;
        }
        if let Some(m) = t.strip_prefix("mode:") {
            part.mode = normalize_partition_mode(m);
        } else if let Some(src_rest) = t.strip_prefix("source")
            && src_rest.trim_start().starts_with('=')
        {
            in_source = true;
            source_ind = ind;
            let inline = src_rest
                .trim_start()
                .trim_start_matches('=')
                .trim()
                .to_owned();
            if !inline.is_empty() {
                expr_lines.push(inline);
            }
        }
        idx += 1;
    }

    part.expression = expr_lines.join("\n");
    (part, idx)
}

fn parse_role_tmdl(text: &str) -> Option<Role> {
    let lines: Vec<&str> = text.lines().collect();
    let mut role: Option<Role> = None;
    let mut idx = 0usize;

    while idx < lines.len() {
        let l = lines[idx];
        let t = l.trim();
        if t.is_empty() || t.starts_with("///") {
            idx += 1;
            continue;
        }
        if indent_level(l) == 0
            && let Some(rest) = t.strip_prefix("role ")
        {
            role = Some(Role {
                name: unquote_ident(rest),
                permission: None,
                table_filters: Vec::new(),
            });
            idx += 1;
            continue;
        }
        let Some(ref mut r) = role else {
            idx += 1;
            continue;
        };
        if let Some(perm) = t.strip_prefix("modelPermission:") {
            r.permission = Some(perm.trim().to_owned());
            idx += 1;
        } else if let Some(rest) = t.strip_prefix("tablePermission ") {
            let base_ind = indent_level(l);
            let (table_name, inline_expr) = split_decl_and_expr(rest);
            let mut filter_lines = Vec::new();
            if !inline_expr.is_empty() {
                filter_lines.push(inline_expr);
            }
            idx += 1;
            while idx < lines.len() {
                let sub = lines[idx];
                let st = sub.trim();
                if st.is_empty() {
                    idx += 1;
                    continue;
                }
                if indent_level(sub) <= base_ind {
                    break;
                }
                if let Some(fe) = st.strip_prefix("filterExpression:") {
                    filter_lines.push(fe.trim().to_owned());
                } else if !st.starts_with("annotation ") && !st.starts_with("metadataPermission:") {
                    filter_lines.push(st.to_owned());
                }
                idx += 1;
            }
            if !filter_lines.is_empty() {
                r.table_filters.push((table_name, filter_lines.join("\n")));
            }
        } else {
            idx += 1;
        }
    }

    role
}

fn indent_level(line: &str) -> usize {
    let mut tabs = 0usize;
    let mut spaces = 0usize;
    for b in line.bytes() {
        match b {
            b'\t' => tabs += 1,
            b' ' => spaces += 1,
            _ => break,
        }
    }
    tabs + spaces / 4
}

fn unquote_ident(s: &str) -> String {
    let trimmed = s.trim();
    if let Some(inner) = trimmed
        .strip_prefix('\'')
        .and_then(|x| x.strip_suffix('\''))
    {
        return inner.replace("''", "'");
    }
    trimmed.to_owned()
}

fn split_decl_and_expr(rest: &str) -> (String, String) {
    let trimmed = rest.trim();
    if let Some(after_quote) = trimmed.strip_prefix('\'') {
        // Scan until unescaped closing single quote.
        let mut name = String::new();
        let mut chars = after_quote.char_indices().peekable();
        let mut end_idx = after_quote.len();
        while let Some((idx, ch)) = chars.next() {
            if ch == '\'' {
                if let Some(&(_, '\'')) = chars.peek() {
                    chars.next();
                    name.push('\'');
                } else {
                    end_idx = idx + 1;
                    break;
                }
            } else {
                name.push(ch);
            }
        }
        let tail = after_quote[end_idx..].trim();
        let expr = tail
            .strip_prefix('=')
            .map_or_else(String::new, |x| x.trim().to_owned());
        return (name, expr);
    }

    if let Some((left, right)) = trimmed.split_once('=') {
        (unquote_ident(left), right.trim().to_owned())
    } else {
        (unquote_ident(trimmed), String::new())
    }
}

fn split_qualified_column(spec: &str) -> (String, String) {
    let trimmed = spec.trim();
    if let Some(after_q) = trimmed.strip_prefix('\'')
        && let Some(end_q) = after_q.find("'.")
    {
        let table = after_q[..end_q].replace("''", "'");
        let col = unquote_ident(&after_q[end_q + 2..]);
        return (table, col);
    }
    if let Some((t, c)) = trimmed.split_once('.') {
        (unquote_ident(t), unquote_ident(c))
    } else {
        (unquote_ident(trimmed), String::new())
    }
}

fn take_doc(pending: &mut Vec<String>) -> Option<String> {
    if pending.is_empty() {
        None
    } else {
        let joined = pending.join("\n");
        pending.clear();
        Some(joined)
    }
}

fn is_known_member_property(t: &str) -> bool {
    t.starts_with("lineageTag:")
        || t.starts_with("summarizeBy:")
        || t.starts_with("annotation ")
        || t.starts_with("changedProperty ")
        || t.starts_with("sortByColumn:")
        || t.starts_with("dataCategory:")
        || t.starts_with("isKey")
        || t.starts_with("isNameInferred")
        || t.starts_with("isDataTypeInferred")
        || t.starts_with("expression:")
}

fn is_expression_property(t: &str) -> bool {
    t.starts_with("kind:")
        || t.starts_with("lineageTag:")
        || t.starts_with("queryGroup:")
        || t.starts_with("annotation ")
        || t.starts_with("resultType:")
}
