# pbix-parser

A **100% pure-Rust, cross-platform, zero-C-FFI** workspace of crates and CLI tools for parsing Power BI artifacts (`.pbix`, `.pbit`, `.pbip`, `.abf`, PowerPivot `.xlsx`) and extracting everything needed to modernize onto open-source data and BI platforms (DuckDB, Apache Arrow/Parquet, Postgres, dbt, Superset/Evidence, or custom web apps).

## Supported Formats

| Format | Container / Layout | Metadata | Report IR | Data Extraction |
| --- | --- | --- | --- | --- |
| `.pbix` | ZIP + XPress9 / uncompressed ABF | TMSCHEMA (pure-Rust SQLite 3) + `DataMashup` M | Legacy `Report/Layout` & 2026 PBIR | VertiPaq tables -> Arrow / Parquet / CSV |
| `.pbit` | ZIP template (`DataModelSchema`) | BIM JSON + `DataMashup` M | Legacy `Report/Layout` & 2026 PBIR | Schema, DAX, M & sources |
| `.pbip` | Project directory or `.pbip` file (`*.SemanticModel` / `SemanticModel` + `*.Report` / `Report`) | TMDL + Power Query M | Modern PBIR (`definition/pages/...`) | Schema, DAX, M & sources |
| `.abf` | Standalone Analysis Services backup (raw or XPress8 compressed) | TMSCHEMA SQLite / XML | — | VertiPaq tables -> Arrow / Parquet / CSV |
| `.xlsx` | Excel workbook with embedded PowerPivot (`xl/model/item.data`) | MS-XLDM XML metadata | — | VertiPaq tables -> Arrow / Parquet / CSV |

## Workspace Crates

| Crate | Purpose |
| --- | --- |
| [`xpress9`](crates/xpress9) | Pure-Rust (`no_std` + `alloc`, zero dependencies) XPress9 decompressor and PBIX single/multi-threaded `DataModel` framing |
| [`ms-abf`](crates/ms-abf) | MS-XLDM Analysis Services Backup Format (`.abf`) header, backup log, lazy virtual directory, and pure-Rust MS-XCA `XPress8` reader |
| [`vertipaq`](crates/vertipaq) | VertiPaq columnar storage decoder (`.idfmeta`, `.idf` hybrid RLE + bit-packing, hash & value encoding, and `[MS-XLDM] §2.7.4` canonical Huffman strings) |
| [`pbix-model`](crates/pbix-model) | Pure-Rust SQLite 3 TMSCHEMA reader, `.pbit` `DataModelSchema`/BIM parser, `.pbip` TMDL parser, PowerPivot `.xlsx` XML metadata parser, `DataMashup` M extractor, and SharePoint/SQL/API data source cataloger |
| [`pbix-report`](crates/pbix-report) | Normalized dashboard IR covering both legacy UTF-16LE `Report/Layout` JSON and modern 2026 PBIR (`Report/definition/...`) |
| [`pbix-parser`](crates/pbix-parser) | Unified high-level library, `.pbip` loader, optional pure-Rust Apache Arrow / Parquet exporter (`--features parquet`), and `ModernizationBundle` |
| [`pbix-parser-cli`](crates/pbix-parser-cli) | Cross-platform static CLI (`inspect`, `sources`, `schema`, `export-table`, `export-data`, `export-bundle`) |

## Quick CLI Usage

```bash
# Inspect any .pbix, .pbit, .pbip file/directory, .abf, or PowerPivot .xlsx
cargo run --release -p pbix-parser-cli -- inspect report.pbix

# Extract upstream SharePoint / SQL / OData / Web / file connections as JSON
cargo run --release -p pbix-parser-cli -- sources report.pbix

# Export the semantic model (tables, DAX measures, relationships, RLS roles)
cargo run --release -p pbix-parser-cli -- schema report.pbix

# Export every user table as Snappy-compressed Parquet (DuckDB/Arrow ready)
cargo run --release -p pbix-parser-cli -- export-data report.pbix --out ./parquet_out

# Export a full open-source modernization kit (bundle.json + Parquet tables)
cargo run --release -p pbix-parser-cli -- export-bundle report.pbix --out ./modernize_kit
```

## Library Usage

```rust,no_run
use pbix_parser::PbixPackage;

fn main() -> pbix_parser::Result<()> {
    let mut pkg = PbixPackage::open("report.pbix")?;
    let bundle = pkg.export_bundle()?;
    println!("External data sources: {}", bundle.data_sources.len());

    if let Some(mut model) = pkg.open_data_model()? {
        for table_name in model.decodable_table_names() {
            let table = model.decode_table(&table_name)?;
            println!("{table_name}: {} rows x {} cols", table.row_count(), table.columns.len());
        }
    }
    Ok(())
}
```

## Design Guarantees & Verification

- **Pure Rust (`#![forbid(unsafe_code)]`)**: Zero C libraries, zero FFI, zero Power BI Desktop dependency. Enforced by [`deny.toml`](deny.toml) and `wasm32-unknown-unknown` cross-compilation.
- **Panic-Free Parsing**: Clippy denies `.unwrap()`, `.expect()`, and `panic!()` in library code; all binary offsets, lengths, and allocations are bounds-checked.
- **8-Stage Quality Gate**: Run `./scripts/check.sh` (`rustfmt`, strict `clippy -D warnings`, `xpress9 --no-default-features`, WASM check, `cargo-nextest` + doc-tests, `rustdoc -D warnings`, `cargo-deny`, `cargo-machete`).
- **Differential Oracle**: Verified cell-by-cell against MIT-licensed `PBIXRay` across **15,056,603 cells** spanning 16 real-world files (PBIX, PBIR, ABF, XPress8, 2.09M-row multi-segment, RLS/OLS, PowerPivot `.xlsx`) with **0 mismatches** (`uv run --with pbixray --python 3.12 python scripts/verify_oracle.py`).
- **Fuzzing**: Four `cargo-fuzz` targets live in [`fuzz/`](fuzz) (`xpress9_datamodel`, `abf_archive`, `vertipaq_dictionary`, `sqlite_tmschema`).
- **Publishing Order (crates.io)**: `xpress9` -> `ms-abf` -> `vertipaq` -> `pbix-model` + `pbix-report` -> `pbix-parser` -> `pbix-parser-cli`.
- **Dual-Licensed**: `MIT OR Apache-2.0` (see [`LICENSE-MIT`](LICENSE-MIT), [`LICENSE-APACHE`](LICENSE-APACHE), and [`NOTICE`](NOTICE)).
