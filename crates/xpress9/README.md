# xpress9

Pure-Rust, zero-dependency XPress9 decompressor and Power BI `DataModel` chunk framing reader (uncompressed, single-threaded, and multi-threaded).

- **`#![no_std]` + `alloc`** (`--no-default-features`) and `wasm32-unknown-unknown` ready
- **`#![forbid(unsafe_code)]`** and panic-free parsing on untrusted streams
- **CRC-32C** block header verification and configurable decompression-bomb limits

## Usage

```rust
use xpress9::Decoder;

let decoder = Decoder::new().with_max_output_bytes(512 * 1024 * 1024);
// Pass raw `DataModel` or `.abf` bytes:
// let abf_bytes = decoder.decompress_datamodel(&raw_datamodel)?;
```

## License

Dual-licensed under `MIT OR Apache-2.0`. Part of the [`pbix-parser`](https://github.com/nukleas/pbix-parser) workspace.
