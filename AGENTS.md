# Agent Engineering & Code Quality Contract (`pbix-parser`)

All human contributors and coding agents working in this repository **must** follow these standards so every crate remains idiomatic, safe, cross-platform, and ready to publish on crates.io.

## Core Invariants

1. **100% Pure Rust, Zero C FFI**:
   - `#![forbid(unsafe_code)]` is enforced workspace-wide.
   - Never add `cc`, `bindgen`, `cmake`, `pkg-config`, or C `*-sys` crates (enforced by `deny.toml`).
   - All library crates (`xpress9`, `ms-abf`, `vertipaq`, `pbix-model`, `pbix-report`, `pbix-parser`) must compile for `wasm32-unknown-unknown`.
   - `xpress9` must continue to compile under `--no-default-features` (`no_std` + `alloc`).

2. **Panic-Free Parsing**:
   - Never use `.unwrap()`, `.expect()`, `panic!()`, `todo!()`, `unimplemented!()`, or `dbg!()` in library code (enforced by workspace Clippy `deny` lints; permitted only in tests via `clippy.toml`).
   - Treat all binary inputs (`.pbix`, `.abf`, XPress9 streams, VertiPaq segments, SQLite pages, JSON) as untrusted: bounds-check every offset/length with checked arithmetic (`checked_add`, `checked_mul`, `.get(...)`).

3. **Clean-Room Licensing (`MIT OR Apache-2.0`)**:
   - Only add dependencies with licenses allowed in `deny.toml` (MIT / Apache-2.0 / BSD / ISC / Zlib / Unicode-3.0).
   - Never copy code from GPL/AGPL repositories (including `pbi-tools`).
   - When porting algorithms from MIT or Apache-2.0 references (`PBIXRay`, `ntcompress`, `xmhuffman`, Microsoft ESE XPress9 C reference), preserve attribution notices.

4. **Crates.io API & Documentation Polish**:
   - Document every public module, struct, enum, variant, field, and function (`missing_docs` + `RUSTDOCFLAGS="-D warnings"`).
   - Derive `Debug` on all public types (`missing_debug_implementations`).
   - Prefer typed error enums via `thiserror` (or `core::error::Error` in `no_std` `xpress9`).
   - Write unit tests for both happy paths and malformed/truncated inputs; add fuzz targets for binary parsers.

## Required Verification Gate

Before finishing any task or opening a PR, run the full quality gate and ensure it passes cleanly:

```bash
./scripts/check.sh
```
