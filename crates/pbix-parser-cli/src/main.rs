//! Cross-platform CLI for `pbix-parser`.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use pbix_parser::vertipaq::{ColumnValues, DecodedTable};
use pbix_parser::{LoadedDataModel, ModernizationBundle, PbixPackage, write_table_parquet};

/// Pure-Rust Power BI (`.pbix`, `.pbit`, `.pbip`, `.abf`, PowerPivot `.xlsx`)
/// modernization and extraction CLI.
#[derive(Debug, Parser)]
#[command(name = "pbix-parser", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ExportFormat {
    /// Apache Parquet (Snappy-compressed, DuckDB/Arrow/Spark ready).
    Parquet,
    /// RFC-4180 CSV.
    Csv,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Inspect a `.pbix`, `.pbit`, `.xlsx`, `.abf`, or `.pbip` project directory.
    Inspect {
        /// Path to the Power BI file or `.pbip` directory.
        path: PathBuf,
    },
    /// Extract upstream data sources (SharePoint, SQL, APIs, files) as JSON.
    Sources {
        /// Path to the Power BI file or `.pbip` directory.
        path: PathBuf,
    },
    /// Export the extracted semantic model schema (tables, columns, DAX measures, relationships, RLS) as JSON.
    Schema {
        /// Path to the Power BI file or `.pbip` directory.
        path: PathBuf,
    },
    /// Decode a single VertiPaq table and emit CSV to stdout.
    ExportTable {
        /// Path to the `.pbix`, `.xlsx`, or `.abf` file.
        file: PathBuf,
        /// Exact table name to decode.
        #[arg(long)]
        table: String,
        /// Optional comma-separated subset of column names to project.
        #[arg(long, value_delimiter = ',')]
        columns: Option<Vec<String>>,
        /// Optional maximum number of rows to print.
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Export every user table from an embedded VertiPaq model to Parquet or CSV files.
    ExportData {
        /// Path to the `.pbix`, `.xlsx`, or `.abf` file.
        file: PathBuf,
        /// Output directory where table files will be written.
        #[arg(long)]
        out: PathBuf,
        /// Output file format (`parquet` or `csv`).
        #[arg(long, value_enum, default_value_t = ExportFormat::Parquet)]
        format: ExportFormat,
        /// Include auto-generated `LocalDateTable_*` / `DateTableTemplate_*` tables.
        #[arg(long)]
        include_auto_date_tables: bool,
    },
    /// Export a complete modernization bundle (`bundle.json` + optional Parquet data tables).
    ExportBundle {
        /// Path to the Power BI file or `.pbip` directory.
        path: PathBuf,
        /// Optional output directory (if omitted, prints `bundle.json` to stdout).
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if is_broken_pipe(err.as_ref()) {
                return ExitCode::SUCCESS;
            }
            let _ = writeln!(std::io::stderr(), "error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn is_broken_pipe(err: &(dyn std::error::Error + 'static)) -> bool {
    if let Some(io_err) = err.downcast_ref::<std::io::Error>()
        && io_err.kind() == std::io::ErrorKind::BrokenPipe
    {
        return true;
    }
    if let Some(json_err) = err.downcast_ref::<serde_json::Error>()
        && json_err.io_error_kind() == Some(std::io::ErrorKind::BrokenPipe)
    {
        return true;
    }
    false
}

#[allow(clippy::too_many_lines)]
fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let stdout = std::io::stdout();
    let mut out = BufWriter::new(stdout.lock());

    match cli.command {
        Command::Inspect { path } => {
            let bundle = load_bundle(&path)?;
            writeln!(out, "Path: {}", path.display())?;
            writeln!(out, "Entries: {}", bundle.entries.len())?;
            writeln!(out, "Embedded DataModel: {}", bundle.has_data_model)?;
            writeln!(
                out,
                "Discovered Data Sources: {}",
                bundle.data_sources.len()
            )?;
            for src in &bundle.data_sources {
                writeln!(
                    out,
                    "  - [{:?}] {} {:?}",
                    src.kind, src.connector, src.arguments
                )?;
            }
            if let Some(model) = &bundle.model {
                let total_measures: usize = model.tables.iter().map(|t| t.measures.len()).sum();
                let visible_tables: Vec<_> = model
                    .tables
                    .iter()
                    .filter(|t| !is_auto_date_table(&t.name))
                    .collect();
                writeln!(
                    out,
                    "Semantic Model: {} tables ({} user tables), {} measures, {} relationships, {} RLS roles",
                    model.tables.len(),
                    visible_tables.len(),
                    total_measures,
                    model.relationships.len(),
                    model.roles.len()
                )?;
                for t in visible_tables.iter().take(15) {
                    writeln!(
                        out,
                        "  - {} ({} cols, {} measures, {} partitions)",
                        t.name,
                        t.columns.len(),
                        t.measures.len(),
                        t.partitions.len()
                    )?;
                }
            }
            if let Some(report) = &bundle.report {
                writeln!(
                    out,
                    "Report: {:?} ({} pages)",
                    report.format,
                    report.pages.len()
                )?;
                for page in &report.pages {
                    writeln!(
                        out,
                        "  - {} ({} visuals)",
                        page.display_name,
                        page.visuals.len()
                    )?;
                }
            }
        }
        Command::Sources { path } => {
            let bundle = load_bundle(&path)?;
            serde_json::to_writer_pretty(&mut out, &bundle.data_sources)?;
            writeln!(out)?;
        }
        Command::Schema { path } => {
            let bundle = load_bundle(&path)?;
            let Some(model) = bundle.model else {
                return Err("input does not contain a semantic model".into());
            };
            serde_json::to_writer_pretty(&mut out, &model)?;
            writeln!(out)?;
        }
        Command::ExportTable {
            file,
            table,
            columns,
            limit,
        } => {
            let mut dm = open_data_model_any(&file)?;
            let decoded = if let Some(ref cols) = columns {
                let refs: Vec<&str> = cols.iter().map(String::as_str).collect();
                dm.decode_table_columns(&table, Some(&refs))?
            } else {
                dm.decode_table(&table)?
            };
            write_table_csv(&decoded, &mut out, limit)?;
        }
        Command::ExportData {
            file,
            out: out_dir,
            format,
            include_auto_date_tables,
        } => {
            fs::create_dir_all(&out_dir)?;
            let mut dm = open_data_model_any(&file)?;
            let count = export_all_tables(&mut dm, &out_dir, format, include_auto_date_tables)?;
            writeln!(out, "Exported {count} tables to {}", out_dir.display())?;
        }
        Command::ExportBundle { path, out: out_opt } => {
            if let Some(out_dir) = out_opt {
                let (bundle, loaded_dm) = load_bundle_with_model(&path)?;
                fs::create_dir_all(&out_dir)?;
                let bundle_file = File::create(out_dir.join("bundle.json"))?;
                serde_json::to_writer_pretty(BufWriter::new(bundle_file), &bundle)?;
                if let Some(mut dm) = loaded_dm {
                    let data_dir = out_dir.join("data");
                    fs::create_dir_all(&data_dir)?;
                    let count =
                        export_all_tables(&mut dm, &data_dir, ExportFormat::Parquet, false)?;
                    writeln!(
                        out,
                        "Wrote modernization bundle and {count} Parquet tables to {}",
                        out_dir.display()
                    )?;
                } else {
                    writeln!(out, "Wrote modernization bundle to {}", out_dir.display())?;
                }
            } else {
                let bundle = load_bundle(&path)?;
                serde_json::to_writer_pretty(&mut out, &bundle)?;
                writeln!(out)?;
            }
        }
    }
    out.flush()?;
    Ok(())
}

fn load_bundle(path: &Path) -> Result<ModernizationBundle, Box<dyn std::error::Error>> {
    let (bundle, _) = load_bundle_with_model(path)?;
    Ok(bundle)
}

fn load_bundle_with_model(
    path: &Path,
) -> Result<(ModernizationBundle, Option<LoadedDataModel>), Box<dyn std::error::Error>> {
    if path.is_dir()
        || path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pbip"))
    {
        return Ok((pbix_parser::load_pbip_directory(path)?, None));
    }
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("abf"))
    {
        let raw = fs::read(path)?;
        let dm = LoadedDataModel::from_stream_bytes(&raw)?;
        let entries = dm.abf().entries().iter().map(|e| e.path.clone()).collect();
        let data_sources = dm.partition_data_sources();
        let bundle = ModernizationBundle {
            entries,
            has_data_model: true,
            data_sources,
            expressions: dm.expressions().to_vec(),
            power_query_m: None,
            report: None,
            model: Some(dm.model().clone()),
        };
        return Ok((bundle, Some(dm)));
    }
    let mut pkg = PbixPackage::open(path)?;
    Ok(pkg.export_bundle_with_model()?)
}

fn open_data_model_any(path: &Path) -> Result<LoadedDataModel, Box<dyn std::error::Error>> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("abf"))
    {
        let raw = fs::read(path)?;
        return Ok(LoadedDataModel::from_stream_bytes(&raw)?);
    }
    let mut pkg = PbixPackage::open(path)?;
    let Some(dm) = pkg.open_data_model()? else {
        return Err("file does not contain an embedded DataModel".into());
    };
    Ok(dm)
}

fn export_all_tables(
    dm: &mut LoadedDataModel,
    out_dir: &Path,
    format: ExportFormat,
    include_auto_date_tables: bool,
) -> Result<usize, Box<dyn std::error::Error>> {
    let tables: Vec<String> = dm
        .decodable_table_names()
        .into_iter()
        .filter(|name| include_auto_date_tables || !is_auto_date_table(name))
        .collect();
    let ext = match format {
        ExportFormat::Parquet => "parquet",
        ExportFormat::Csv => "csv",
    };

    let mut used_stems: HashSet<String> = HashSet::with_capacity(tables.len());
    for table_name in &tables {
        let decoded = dm.decode_table(table_name)?;
        let base_stem = sanitize_filename(table_name);
        let mut unique_stem = base_stem.clone();
        let mut suffix = 2usize;
        while !used_stems.insert(unique_stem.to_ascii_lowercase()) {
            unique_stem = format!("{base_stem}_{suffix}");
            suffix += 1;
        }
        let target = out_dir.join(format!("{unique_stem}.{ext}"));
        let file = File::create(&target)?;
        match format {
            ExportFormat::Parquet => write_table_parquet(&decoded, BufWriter::new(file))?,
            ExportFormat::Csv => write_table_csv(&decoded, BufWriter::new(file), None)?,
        }
    }
    Ok(tables.len())
}

fn is_auto_date_table(name: &str) -> bool {
    name.starts_with("LocalDateTable_") || name.starts_with("DateTableTemplate_")
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "table".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn write_table_csv<W: Write>(
    decoded: &DecodedTable,
    mut w: W,
    limit: Option<usize>,
) -> std::io::Result<()> {
    let headers: Vec<String> = decoded
        .columns
        .iter()
        .map(|(name, _)| csv_escape(name))
        .collect();
    writeln!(w, "{}", headers.join(","))?;

    let rows = decoded.row_count().min(limit.unwrap_or(usize::MAX));
    for row_idx in 0..rows {
        let cells: Vec<String> = decoded
            .columns
            .iter()
            .map(|(_, col)| format_cell(col, row_idx))
            .collect();
        writeln!(w, "{}", cells.join(","))?;
    }
    Ok(())
}

fn format_cell(col: &ColumnValues, row_idx: usize) -> String {
    match col {
        ColumnValues::Int64(v) => v
            .get(row_idx)
            .and_then(|o| o.map(|n| n.to_string()))
            .unwrap_or_default(),
        ColumnValues::Float64(v) => v
            .get(row_idx)
            .and_then(|o| o.map(|n| n.to_string()))
            .unwrap_or_default(),
        ColumnValues::String(v) => v
            .get(row_idx)
            .and_then(|o| o.as_deref().map(csv_escape))
            .unwrap_or_default(),
        ColumnValues::Boolean(v) => v
            .get(row_idx)
            .and_then(|o| o.map(|b| b.to_string()))
            .unwrap_or_default(),
        ColumnValues::DateTimeMicros(v) => v
            .get(row_idx)
            .and_then(|o| o.map(format_unix_micros))
            .unwrap_or_default(),
        ColumnValues::DecimalScaled4(v) => v
            .get(row_idx)
            .and_then(|o| o.map(format_scaled4))
            .unwrap_or_default(),
        ColumnValues::Binary(v) => v
            .get(row_idx)
            .and_then(|o| o.as_ref().map(|b| format!("<{} bytes>", b.len())))
            .unwrap_or_default(),
    }
}

fn format_scaled4(raw: i64) -> String {
    let sign = if raw < 0 { "-" } else { "" };
    let abs = raw.unsigned_abs();
    let whole = abs / 10_000;
    let frac = abs % 10_000;
    format!("{sign}{whole}.{frac:04}")
}

/// Formats Unix microseconds as an ISO-8601 UTC date-time string without external date crates.
fn format_unix_micros(micros: i64) -> String {
    let secs = micros.div_euclid(1_000_000);
    let subsec_micros = micros.rem_euclid(1_000_000);
    let days = secs.div_euclid(86_400);
    let secs_of_day = secs.rem_euclid(86_400);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;

    // Howard Hinnant's civil-from-days algorithm (pure integer math).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    #[allow(clippy::cast_sign_loss)]
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    #[allow(clippy::cast_possible_wrap)]
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);

    if hour == 0 && minute == 0 && second == 0 && subsec_micros == 0 {
        format!("{year:04}-{m:02}-{d:02}")
    } else if subsec_micros == 0 {
        format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
    } else if subsec_micros % 1_000 == 0 {
        let millis = subsec_micros / 1_000;
        format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
    } else {
        format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}.{subsec_micros:06}Z")
    }
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_iso8601_dates_seconds_and_subseconds() {
        assert_eq!(format_unix_micros(0), "1970-01-01");
        assert_eq!(format_unix_micros(3_661_000_000), "1970-01-01T01:01:01Z");
        assert_eq!(
            format_unix_micros(3_661_789_000),
            "1970-01-01T01:01:01.789Z"
        );
        assert_eq!(
            format_unix_micros(3_661_789_042),
            "1970-01-01T01:01:01.789042Z"
        );
    }

    #[test]
    fn sanitizes_empty_and_special_filenames() {
        assert_eq!(sanitize_filename("   "), "table");
        assert_eq!(sanitize_filename("Sales/East:2026"), "Sales_East_2026");
    }
}
