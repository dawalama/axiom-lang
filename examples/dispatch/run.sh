#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
ax=target/debug/axiomc
src=examples/dispatch/job.ax
"$ax" test "$src" --profile=verified-release >&2
"$ax" build "$src" --profile=verified-release --target=rust-lib --out-dir "$work/job" >&2
cp examples/dispatch/dispatch.rs "$work/job/src/main.rs"
cargo run --quiet --offline --manifest-path "$work/job/Cargo.toml" -- "$@"
