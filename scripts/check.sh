#!/usr/bin/env bash
set -euo pipefail

echo "==> 1/8 Format check (rustfmt)"
cargo fmt --all -- --check

echo "==> 2/8 Strict lint check (clippy -D warnings)"
cargo clippy --workspace --all-targets --all-features -- -D warnings

echo "==> 3/8 no_std verification (xpress9)"
cargo check -p xpress9 --no-default-features

echo "==> 4/8 WASM target verification (pure-Rust library crates)"
if rustup target list --installed | grep -q '^wasm32-unknown-unknown$'; then
    cargo check \
        -p xpress9 \
        -p ms-abf \
        -p vertipaq \
        -p pbix-model \
        -p pbix-report \
        -p pbix-parser \
        --target wasm32-unknown-unknown
    cargo check -p pbix-parser --all-features --target wasm32-unknown-unknown
else
    echo "    (skipped: wasm32-unknown-unknown target not installed)"
fi

echo "==> 5/8 Unit & integration tests"
if command -v cargo-nextest >/dev/null 2>&1; then
    cargo nextest run --workspace --all-features --no-tests=pass
else
    cargo test --workspace --all-features
fi
cargo test --doc --workspace --all-features

echo "==> 6/8 Rustdoc warnings check"
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features

echo "==> 7/8 Supply-chain, license & zero-C-FFI policy (cargo-deny)"
if command -v cargo-deny >/dev/null 2>&1; then
    cargo deny check
else
    echo "error: cargo-deny is not installed (run: cargo binstall cargo-deny)" >&2
    exit 1
fi

echo "==> 8/8 Unused dependency check (cargo-machete)"
if command -v cargo-machete >/dev/null 2>&1; then
    cargo machete
else
    echo "error: cargo-machete is not installed (run: cargo binstall cargo-machete)" >&2
    exit 1
fi

echo "All quality checks passed."
