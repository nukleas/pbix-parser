//! Legacy `Report/Layout` (UTF-16LE JSON) parser.

use serde_json::Value;

use crate::error::{Error, Result};
use crate::ir::{Page, Report, ReportFormat, Visual, VisualBounds};

/// Decodes a raw `Report/Layout` byte buffer (UTF-16LE with optional BOM, or UTF-8)
/// into a normalized [`Report`] IR.
pub fn parse_legacy_layout(bytes: &[u8]) -> Result<Report> {
    let text = decode_layout_text(bytes)?;
    let root: Value = serde_json::from_str(&text)?;

    let mut pages = Vec::new();
    if let Some(sections) = root.get("sections").and_then(Value::as_array) {
        for section in sections {
            let id = section
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let display_name = section
                .get("displayName")
                .and_then(Value::as_str)
                .unwrap_or(&id)
                .to_owned();
            let width = section
                .get("width")
                .and_then(Value::as_f64)
                .unwrap_or(1280.0);
            let height = section
                .get("height")
                .and_then(Value::as_f64)
                .unwrap_or(720.0);

            let mut visuals = Vec::new();
            if let Some(containers) = section.get("visualContainers").and_then(Value::as_array) {
                for vc in containers {
                    visuals.push(parse_visual_container(vc));
                }
            }

            pages.push(Page {
                id,
                display_name,
                width,
                height,
                visuals,
            });
        }
    }

    let theme_name = root
        .get("theme")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    Ok(Report {
        format: ReportFormat::LegacyLayout,
        pages,
        theme_name,
    })
}

fn parse_visual_container(vc: &Value) -> Visual {
    let bounds = VisualBounds {
        x: vc.get("x").and_then(Value::as_f64).unwrap_or_default(),
        y: vc.get("y").and_then(Value::as_f64).unwrap_or_default(),
        width: vc.get("width").and_then(Value::as_f64).unwrap_or_default(),
        height: vc.get("height").and_then(Value::as_f64).unwrap_or_default(),
    };

    let config_val: Option<Value> = vc
        .get("config")
        .and_then(Value::as_str)
        .and_then(|s| serde_json::from_str(s).ok());

    let id = config_val
        .as_ref()
        .and_then(|c| c.get("name"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    let visual_type = config_val
        .as_ref()
        .and_then(|c| c.pointer("/singleVisual/visualType"))
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_owned();

    let mut referenced_fields = Vec::new();
    if let Some(projections) = config_val
        .as_ref()
        .and_then(|c| c.pointer("/singleVisual/projections"))
        .and_then(Value::as_object)
    {
        for items in projections.values() {
            if let Some(arr) = items.as_array() {
                for item in arr {
                    if let Some(query_ref) = item.get("queryRef").and_then(Value::as_str) {
                        referenced_fields.push(query_ref.to_owned());
                    }
                }
            }
        }
    }

    let title = config_val
        .as_ref()
        .and_then(|c| {
            c.pointer("/singleVisual/vcObjects/title/0/properties/text/expr/Literal/Value")
        })
        .and_then(Value::as_str)
        .map(|s| s.trim_matches('\'').to_owned());

    Visual {
        id,
        visual_type,
        title,
        bounds,
        referenced_fields,
    }
}

fn decode_layout_text(bytes: &[u8]) -> Result<String> {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return decode_utf16le(&bytes[2..]);
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8(bytes[3..].to_vec())
            .map_err(|e| Error::InvalidEncoding(e.to_string()));
    }
    // Legacy PBIX `Report/Layout` is typically UTF-16LE without BOM (`{` = 0x7B, 0x00).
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
        return Err(Error::InvalidEncoding(
            "odd byte length in UTF-16LE Report/Layout".into(),
        ));
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes)
        .collect();
    String::from_utf16(&units).map_err(|e| Error::InvalidEncoding(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_utf16le_legacy_layout() {
        let json = r#"{
            "sections": [{
                "name": "ReportSection1",
                "displayName": "Executive Overview",
                "width": 1280,
                "height": 720,
                "visualContainers": [{
                    "x": 10,
                    "y": 20,
                    "width": 400,
                    "height": 300,
                    "config": "{\"name\":\"v1\",\"singleVisual\":{\"visualType\":\"clusteredBarChart\",\"projections\":{\"Y\":[{\"queryRef\":\"Sales.Total Revenue\"}]},\"vcObjects\":{\"title\":[{\"properties\":{\"text\":{\"expr\":{\"Literal\":{\"Value\":\"'Revenue by Region'\"}}}}}]}}}"
                }]
            }]
        }"#;
        let utf16le: Vec<u8> = json.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let report = parse_legacy_layout(&utf16le).expect("parse legacy layout");
        assert_eq!(report.format, ReportFormat::LegacyLayout);
        assert_eq!(report.pages.len(), 1);
        assert_eq!(report.pages[0].display_name, "Executive Overview");
        assert_eq!(report.pages[0].visuals.len(), 1);
        assert_eq!(report.pages[0].visuals[0].visual_type, "clusteredBarChart");
        assert_eq!(
            report.pages[0].visuals[0].title.as_deref(),
            Some("Revenue by Region")
        );
        assert_eq!(
            report.pages[0].visuals[0].referenced_fields,
            vec!["Sales.Total Revenue"]
        );
    }
}
