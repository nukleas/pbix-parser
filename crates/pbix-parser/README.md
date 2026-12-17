# pbix-parser

Pure-Rust, zero-C-FFI library for parsing Power BI artifacts (`.pbix`, `.pbit`, `.pbip`, `.abf`, and PowerPivot `.xlsx`), decoding embedded VertiPaq tables, cataloging upstream Power Query M data sources, normalizing legacy and PBIR report layouts, and exporting tables to Apache Arrow / Snappy Parquet (`--features parquet`).

- **`#![forbid(unsafe_code)]`** across the entire workspace
- **`wasm32-unknown-unknown`** compatible (including optional `arrow` and `parquet` features)

## Example

```rust,no_run
use pbix_parser::PbixPackage;

fn main() -> pbix_parser::Result<()> {
    let mut pkg = PbixPackage::open("report.pbix")?;
    let (bundle, data_model) = pkg.export_bundle_with_model()?;
    println!("External data sources: {}", bundle.data_sources.len());

    if let Some(mut model) = data_model {
        for table_name in model.decodable_table_names() {
            let table = model.decode_table(&table_name)?;
            println!("{table_name}: {} rows x {} cols", table.row_count(), table.columns.len());
        }
    }
    Ok(())
}
```

## License

Dual-licensed under `MIT OR Apache-2.0`. See the [`pbix-parser` repository](https://github.com/nukleas/pbix-parser) for full documentation.
