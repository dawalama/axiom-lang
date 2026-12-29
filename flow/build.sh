#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
src=flow
out=target/flow/tables
cargo build --locked -q -p axiom-cli
# The library build runs cargo check on existing binaries in the output tree.
mkdir -p "$out/src"
cp "$src/worker.rs" "$out/src/main.rs"
target/debug/axiomc build "$src/tables.ax" --target=rust-lib --profile=verified-release --out-dir "$out"
cargo build -q --offline --manifest-path "$out/Cargo.toml" --target-dir "$out/target"
