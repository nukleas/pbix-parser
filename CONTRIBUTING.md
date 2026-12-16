# Contributing to `pbix-parser`

Pull requests, bug reports, parser edge cases, and format coverage improvements are welcome.

## Engineering Standards

Every crate in this workspace is built for crates.io and cross-platform embedding (including `wasm32-unknown-unknown`):

1. **100% Pure Rust, Zero C FFI**:
   - `#![forbid(unsafe_code)]` is enforced workspace-wide.
   - Never introduce `cc`, `bindgen`, `cmake`, `pkg-config`, or C `*-sys` dependencies (checked by `deny.toml`).
   - All six library crates must compile for `wasm32-unknown-unknown`, and `xpress9` must compile under `--no-default-features` (`no_std` + `alloc`).
2. **Panic-Free Parsing**:
   - Never use `.unwrap()`, `.expect()`, `panic!()`, `todo!()`, `unimplemented!()`, or `dbg!()` in library code (enforced by Clippy `deny` lints; permitted in tests via `clippy.toml`).
   - Treat all binary inputs as untrusted: use checked arithmetic (`checked_add`, `checked_mul`, `.get(...)`) and bound pre-allocations against remaining input bytes or explicit size ceilings.
3. **Clean-Room Licensing (`MIT OR Apache-2.0`)**:
   - Only add dependencies with licenses allowed in `deny.toml`.
   - Do not copy code from GPL/AGPL repositories.
   - Preserve upstream attribution notices in `NOTICE` when porting algorithms from MIT/Apache-2.0 references.
4. **Documentation & Tests**:
   - Document every public module, struct, enum, variant, field, and function (`RUSTDOCFLAGS="-D warnings"`).
   - Derive `Debug` on all public types.
   - Include unit tests covering both valid inputs and malformed/truncated inputs.

## Local Verification

Before opening a PR, run the full 8-stage quality gate:

```bash
./scripts/check.sh
```

If you modify XPress9, ABF, VertiPaq, or SQLite decoding, also run the differential oracle against MIT-licensed `PBIXRay` when local corpus files are available:

```bash
cargo build --release -p pbix-parser-cli
uv run --with pbixray --python 3.12 python scripts/verify_oracle.py
```

And consider running the relevant fuzz target under `fuzz/`:

```bash
cd fuzz && cargo +nightly fuzz run xpress9_datamodel -- -max_total_time=60
```
