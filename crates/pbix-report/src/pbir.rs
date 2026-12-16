//! Modern Power BI Enhanced Report Format (PBIR) parser.
//!
//! Supports both PBIR embedded inside `.pbix` archives (`Report/definition/...`)
//! and standalone `.pbip` report folders (`definition/...`).

use std::collections::HashMap;

use serde_json::Value;

use crate::error::{Error, Result};
use crate::ir::{Page, Report, ReportFormat, Visual, VisualBounds};

/// Parses a map of PBIR file paths (relative to `Report/definition/` or `definition/`)
/// and their UTF-8 JSON bytes into a normalized [`Report`] IR.
pub fn parse_pbir_entries<S: std::hash::BuildHasher>(
    files: &HashMap<String, Vec<u8>, S>,
) -> Result<Report> {
    // Normalize paths by converting backslashes and stripping leading `Report/definition/` or `definition/`.
    let slash_keys: Vec<(String, &[u8])> = files
        .iter()
        .map(|(k, v)| (k.replace('\\', "/"), v.as_slice()))
        .collect();
    let normalized: HashMap<&str, &[u8]> = slash_keys
        .iter()
        .map(|(k, v)| {
            let trimmed = k
                .strip_prefix("Report/definition/")
                .or_else(|| k.strip_prefix("definition/"))
                .unwrap_or(k.as_str());
            (trimmed, *v)
        })
        .collect();

    // 1. Optional report.json for theme name.
    let theme_name = normalized
        .get("report.json")
        .and_then(|bytes| parse_json_bytes(bytes).ok())
        .and_then(|val| {
            val.pointer("/themeCollection/baseTheme/name")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        });

    // 2. Determine page ordering from pages/pages.json (fallback: sorted discovered page folders).
    let mut page_order: Vec<String> = normalized
        .get("pages/pages.json")
        .and_then(|bytes| parse_json_bytes(bytes).ok())
        .and_then(|val| {
            val.get("pageOrder").and_then(Value::as_array).map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                    .collect()
            })
        })
        .unwrap_or_default();

    // Collect page.json and visual.json files grouped by page ID.
    let mut page_files: HashMap<&str, &[u8]> = HashMap::new();
    let mut visuals_by_page: HashMap<&str, Vec<(&str, &[u8])>> = HashMap::new();

    for (&path, &bytes) in &normalized {
        let Some(rest) = path.strip_prefix("pages/") else {
            continue;
        };
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() == 2 && parts[1] == "page.json" {
            page_files.insert(parts[0], bytes);
            if !page_order.iter().any(|p| p == parts[0]) {
                page_order.push(parts[0].to_owned());
            }
        } else if parts.len() == 4 && parts[1] == "visuals" && parts[3] == "visual.json" {
            visuals_by_page
                .entry(parts[0])
                .or_default()
                .push((parts[2], bytes));
        }
    }

    let mut pages = Vec::with_capacity(page_order.len());
    for page_id in page_order {
        let Some(&page_bytes) = page_files.get(page_id.as_str()) else {
            continue;
        };
        let page_val = parse_json_bytes(page_bytes)?;
        let id = page_val
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(&page_id)
            .to_owned();
        let display_name = page_val
            .get("displayName")
            .and_then(Value::as_str)
            .unwrap_or(&id)
            .to_owned();
        let width = page_val
            .get("width")
            .and_then(Value::as_f64)
            .unwrap_or(1280.0);
        let height = page_val
            .get("height")
            .and_then(Value::as_f64)
            .unwrap_or(720.0);

        let mut raw_visuals = visuals_by_page.remove(page_id.as_str()).unwrap_or_default();
        raw_visuals.sort_by_key(|(vid, _)| *vid);

        let mut visuals = Vec::with_capacity(raw_visuals.len());
        for (_, vbytes) in raw_visuals {
            let vval = parse_json_bytes(vbytes)?;
            visuals.push(parse_pbir_visual(&vval));
        }

        pages.push(Page {
            id,
            display_name,
            width,
            height,
            visuals,
        });
    }

    Ok(Report {
        format: ReportFormat::Pbir,
        pages,
        theme_name,
    })
}

fn parse_pbir_visual(val: &Value) -> Visual {
    let id = val
        .get("name")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    let pos = val.get("position");
    let bounds = VisualBounds {
        x: pos
            .and_then(|p| p.get("x"))
            .and_then(Value::as_f64)
            .unwrap_or_default(),
        y: pos
            .and_then(|p| p.get("y"))
            .and_then(Value::as_f64)
            .unwrap_or_default(),
        width: pos
            .and_then(|p| p.get("width"))
            .and_then(Value::as_f64)
            .unwrap_or_default(),
        height: pos
            .and_then(|p| p.get("height"))
            .and_then(Value::as_f64)
            .unwrap_or_default(),
    };

    let visual_type = val
        .pointer("/visual/visualType")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_owned();

    let title = val
        .pointer("/visual/visualContainerObjects/title/0/properties/text/expr/Literal/Value")
        .and_then(Value::as_str)
        .map(|s| s.trim_matches('\'').to_owned());

    let mut referenced_fields = Vec::new();
    if let Some(query_state) = val
        .pointer("/visual/query/queryState")
        .and_then(Value::as_object)
    {
        for role_val in query_state.values() {
            if let Some(projections) = role_val.get("projections").and_then(Value::as_array) {
                for proj in projections {
                    if let Some(qref) = proj.get("queryRef").and_then(Value::as_str) {
                        referenced_fields.push(qref.to_owned());
                    }
                }
            }
        }
    }

    Visual {
        id,
        visual_type,
        title,
        bounds,
        referenced_fields,
    }
}

fn parse_json_bytes(bytes: &[u8]) -> Result<Value> {
    let slice = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let text = core::str::from_utf8(slice).map_err(|e| Error::InvalidEncoding(e.to_string()))?;
    Ok(serde_json::from_str(text)?)
}
