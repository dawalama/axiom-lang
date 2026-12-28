#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
src=examples/flow/durable
out=target/flow/leases
cargo build --locked -q -p axiom-cli
target/debug/axiomc build "$src/leases.ax" --target=rust-lib --profile=verified-release --out-dir "$out"
cp "$src/worker.rs" "$out/src/main.rs"
cargo build -q --offline --manifest-path "$out/Cargo.toml" --target-dir "$out/target"
