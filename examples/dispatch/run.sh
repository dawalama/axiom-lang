#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
ax=target/debug/axiomc
if [[ ${1:-} == --schedule ]]; then
    shift
    src=examples/dispatch/schedule.ax
    host=examples/dispatch/schedule.rs
else
    src=examples/dispatch/job.ax
    host=examples/dispatch/dispatch.rs
    "$ax" test "$src" --profile=verified-release >&2
fi
"$ax" build "$src" --profile=verified-release --target=rust-lib --out-dir "$work/job" >&2
cp "$host" "$work/job/src/main.rs"
cargo run --quiet --offline --manifest-path "$work/job/Cargo.toml" -- "$@"
