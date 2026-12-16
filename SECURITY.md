# Security Policy

## Threat Model

`pbix-parser` parses complex, untrusted binary formats (`.pbix` ZIP archives, XPress9 and XPress8 compressed streams, MS-XLDM `.abf` backups, VertiPaq `.idf`/`.dictionary`/Huffman streams, SQLite 3 database pages, and XML/JSON payloads).

The workspace enforces:
- `#![forbid(unsafe_code)]` across every crate (zero memory-unsafe Rust, zero C FFI).
- Panic-free library parsing (Clippy `deny` on `unwrap_used`, `expect_used`, `panic`).
- Bounded allocations and configurable decompression output limits (`xpress9::Decoder::with_max_output_bytes`) to mitigate zip/decompression bombs and OOM/CPU denial-of-service attacks.

## Reporting a Vulnerability

If you discover a denial-of-service vector (panic, infinite loop, unbounded memory allocation), logic bypass, or other security issue when parsing crafted inputs:

1. Please open a **private security advisory** via GitHub's *Security -> Advisories -> Report a vulnerability* workflow rather than a public issue.
2. Include a minimal reproducing input (or fuzz crash artifact), the crate/version affected, and the observed failure mode.

Confirmed parser panics, OOM crashes, or unbounded loops on untrusted binary inputs are treated as high-priority bugs and fixed with regression tests.
