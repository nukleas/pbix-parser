# vertipaq

Pure-Rust VertiPaq / xVelocity columnar storage decoder supporting:

- `.idfmeta` segment statistics and bit-packing class resolution
- `.idf` hybrid run-length encoding (RLE) + bit-packed 64-bit word vectors
- Hash-encoded `.dictionary` files (`Int64`, `Float64`, uncompressed UTF-16LE strings, and `[MS-XLDM] §2.7.4` canonical Huffman compressed string pages)
- Value-encoded numeric, decimal, boolean, and millisecond-accurate OLE `DateTime` columns
- **`#![forbid(unsafe_code)]`**, zero C FFI, and `wasm32-unknown-unknown` compatibility

## License

Dual-licensed under `MIT OR Apache-2.0`. Part of the [`pbix-parser`](https://github.com/nukleas/pbix-parser) workspace.
