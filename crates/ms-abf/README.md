# ms-abf

Pure-Rust reader for Microsoft Analysis Services Backup Format (`.abf`, `[MS-XLDM]`), including `BackupLogHeader`, lazy `VirtualDirectory` random-access extraction, and pure-Rust `[MS-XCA]` Plain LZ77 (`XPress8`) stream decompression.

- **`#![forbid(unsafe_code)]`**, zero C FFI, `wasm32-unknown-unknown` compatible
- Reads decompressed Power BI `DataModel` streams, standalone SSAS `.abf` backups, and PowerPivot `xl/model/item.data` archives

## Usage

```rust,no_run
use std::fs::File;
use ms_abf::AbfArchive;

fn main() -> ms_abf::Result<()> {
    let mut abf = AbfArchive::open(File::open("backup.abf")?)?;
    for entry in abf.entries() {
        println!("{} ({} bytes)", entry.path, entry.logical_size);
    }
    let sqlite_bytes = abf.read_file("metadata.sqlitedb")?;
    println!("Extracted metadata.sqlitedb: {} bytes", sqlite_bytes.len());
    Ok(())
}
```

## License

Dual-licensed under `MIT OR Apache-2.0`. Part of the [`pbix-parser`](https://github.com/nukleas/pbix-parser) workspace.
