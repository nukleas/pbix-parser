//! Power BI Project (`.pbip`) directory loader (TMDL `.SemanticModel` + PBIR `.Report`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use pbix_model::{extract_sources_from_m, parse_bim_bytes, parse_tmdl_dir};
use pbix_report::pbir::parse_pbir_entries;

use crate::bundle::ModernizationBundle;
use crate::error::Result;

/// Loads a Power BI Project directory (`.pbip` file, `.pbip` parent folder,
/// `.SemanticModel`/`SemanticModel` folder, or `.Report`/`Report` folder)
/// into a unified [`ModernizationBundle`].
pub fn load_pbip_directory<P: AsRef<Path>>(root: P) -> Result<ModernizationBundle> {
    let raw = root.as_ref();
    let root = if raw.is_file()
        && raw
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pbip"))
    {
        raw.parent().unwrap_or(raw)
    } else {
        raw
    };
    let (model_dir, report_dir) = discover_project_dirs(root)?;

    let mut data_sources = Vec::new();
    let mut entries = Vec::new();

    // 1. Semantic model: TMDL (`definition/`) or `model.bim`.
    let (model, expressions) = if let Some(mdir) = model_dir {
        let def_dir = mdir.join("definition");
        let bim_path = mdir.join("model.bim");
        if def_dir.is_dir() {
            collect_relative_paths(root, &def_dir, &mut entries)?;
            let bim = parse_tmdl_dir(&def_dir)?;
            collect_model_sources(&bim.model, &bim.expressions, &mut data_sources);
            (Some(bim.model), bim.expressions)
        } else if bim_path.is_file() {
            entries.push(bim_path.to_string_lossy().into_owned());
            let bytes = std::fs::read(&bim_path)?;
            let bim = parse_bim_bytes(&bytes)?;
            collect_model_sources(&bim.model, &bim.expressions, &mut data_sources);
            (Some(bim.model), bim.expressions)
        } else {
            (None, Vec::new())
        }
    } else {
        (None, Vec::new())
    };

    // 2. Report: PBIR (`definition/`) or legacy `report.json`.
    let report = if let Some(rdir) = report_dir {
        let def_dir = rdir.join("definition");
        let legacy_json = rdir.join("report.json");
        if def_dir.is_dir() {
            let mut pbir_files = HashMap::new();
            collect_json_files(&def_dir, &def_dir, &mut pbir_files)?;
            for k in pbir_files.keys() {
                entries.push(format!("definition/{k}"));
            }
            Some(parse_pbir_entries(&pbir_files)?)
        } else if legacy_json.is_file() {
            entries.push("report.json".to_owned());
            let bytes = std::fs::read(&legacy_json)?;
            Some(pbix_report::legacy::parse_legacy_layout(&bytes)?)
        } else {
            None
        }
    } else {
        None
    };

    entries.sort();
    Ok(ModernizationBundle {
        entries,
        has_data_model: false,
        data_sources,
        expressions,
        power_query_m: None,
        report,
        model,
    })
}

fn discover_project_dirs(root: &Path) -> Result<(Option<PathBuf>, Option<PathBuf>)> {
    if is_semantic_model_dir(root) {
        return Ok((Some(root.to_path_buf()), None));
    }
    if is_report_dir(root) {
        return Ok((None, Some(root.to_path_buf())));
    }

    let mut model_dir = None;
    let mut report_dir = None;
    if root.is_dir() {
        for entry in std::fs::read_dir(root)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if is_semantic_model_dir(&path) && model_dir.is_none() {
                model_dir = Some(path);
            } else if is_report_dir(&path) && report_dir.is_none() {
                report_dir = Some(path);
            }
        }
    }
    Ok((model_dir, report_dir))
}

fn is_semantic_model_dir(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    name == "SemanticModel"
        || name.ends_with(".SemanticModel")
        || name.ends_with(".Dataset")
        || path.join("definition.pbism").is_file()
}

fn is_report_dir(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    name == "Report" || name.ends_with(".Report") || path.join("definition.pbir").is_file()
}

fn collect_model_sources(
    model: &pbix_model::SemanticModel,
    expressions: &[pbix_model::ModelExpression],
    out: &mut Vec<pbix_model::DataSource>,
) {
    for table in &model.tables {
        for part in &table.partitions {
            for src in extract_sources_from_m(&part.expression) {
                if !out.contains(&src) {
                    out.push(src);
                }
            }
        }
    }
    for expr in expressions {
        for src in extract_sources_from_m(&expr.expression) {
            if !out.contains(&src) {
                out.push(src);
            }
        }
    }
}

fn collect_json_files(base: &Path, dir: &Path, out: &mut HashMap<String, Vec<u8>>) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_json_files(base, &path, out)?;
        } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            && let Ok(rel) = path.strip_prefix(base)
        {
            let key = rel.to_string_lossy().replace('\\', "/");
            out.insert(key, std::fs::read(&path)?);
        }
    }
    Ok(())
}

fn collect_relative_paths(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_relative_paths(root, &path, out)?;
        } else if let Ok(rel) = path.strip_prefix(root) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}
