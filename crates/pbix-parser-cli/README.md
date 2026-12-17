# pbix-parser-cli

Cross-platform pure-Rust CLI (`pbix-parser`) for inspecting and extracting Power BI files (`.pbix`, `.pbit`, `.pbip`, `.abf`, and PowerPivot `.xlsx`) into open formats (`bundle.json`, Snappy Parquet, and RFC-4180 CSV).

## Installation

```bash
cargo install pbix-parser-cli
```

## Commands

```bash
pbix-parser inspect report.pbix
pbix-parser sources report.pbix
pbix-parser schema report.pbix
pbix-parser export-table report.pbix --table Sales --columns OrderDate,Amount --limit 20
pbix-parser export-data report.pbix --out ./parquet_out --format parquet
pbix-parser export-bundle report.pbix --out ./modernize_kit
```

## License

Dual-licensed under `MIT OR Apache-2.0`. Part of the [`pbix-parser`](https://github.com/nukleas/pbix-parser) workspace.
