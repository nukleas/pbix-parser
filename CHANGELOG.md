# Changelog

All notable changes to this workspace are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and all crates follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-16

### Added
- **`xpress9`**: Zero-dependency, `#![no_std]` + `alloc`, `#![forbid(unsafe_code)]` XPress9 decompressor and Power BI `DataModel` single-threaded, multi-threaded, and uncompressed framing decoder with CRC-32C header validation and output-size bomb protection.
- **`ms-abf`**: Pure-Rust MS-XLDM Analysis Services Backup Format (`.abf`) header, `BackupLog` XML, lazy `VirtualDirectory`, and pure-Rust MS-XCA Plain LZ77 (`XPress8`) compressed stream reader.
- **`vertipaq`**: Pure-Rust VertiPaq columnar storage decoder supporting `.idfmeta`, `.idf` hybrid RLE + bit-packed vectors, hash-encoded numeric/string `.dictionary` files, value-encoded numeric columns, and `[MS-XLDM] §2.7.4` canonical Huffman string pages.
- **`pbix-model`**:
  - Pure-Rust read-only SQLite 3 B-tree and overflow page reader for TMSCHEMA `metadata.sqlitedb` (retaining calculated/measure tables while filtering `H$`/`U$`/`R$` internal storage tables).
  - `.pbit` `DataModelSchema` / `model.bim` JSON parser, `.pbip` TMDL folder parser, and PowerPivot `.xlsx` XML metadata parser.
  - MS-QDEFF `DataMashup` Power Query M extractor and upstream data source cataloger (SharePoint, SQL Server, Postgres, Snowflake, OData, Web API, files) with nested M record-options filtering.
- **`pbix-report`**: Normalized report IR covering both legacy UTF-16LE `Report/Layout` JSON and modern 2026 PBIR (`Report/definition/...`).
- **`pbix-parser`**: Unified high-level API (`PbixPackage`, `LoadedDataModel`, `load_pbip_directory`, `ModernizationBundle`), supporting `.pbix`, `.pbit`, `.pbip` (both `<Name>.SemanticModel`/`<Name>.Report` and bare `SemanticModel`/`Report` layouts), `.abf`, and PowerPivot `.xlsx`, plus optional pure-Rust Apache Arrow and Snappy Parquet export (`--features parquet`).
- **`pbix-parser-cli`**: Cross-platform CLI (`inspect`, `sources`, `schema`, `export-table`, `export-data`, `export-bundle`) with buffered stdout and clean `BrokenPipe` handling.
- **Verification & Tooling**: 4 `cargo-fuzz` targets (covering XPress9, ABF/XPress8, VertiPaq dictionary/IDF segments, SQLite TMSCHEMA, `DataMashup`, and BIM), `scripts/check.sh` 8-stage quality gate, `scripts/verify_oracle.py` millisecond-precision differential verifier against MIT `PBIXRay` (15M+ cells verified with 0 mismatches), bounded ZIP/ABF/IDF memory ceilings, `PascalCase` schema normalization across all 4 model formats, column projection (`LoadedDataModel::decode_table_columns` / `--columns`), and multi-OS CI + release workflows.
