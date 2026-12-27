#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build --locked --quiet -p axiom-cli
ax=target/debug/axiomc
src=examples/flow/studio.ax
out=target/flow/studio
"$ax" build "$src" --profile=verified-release --target=rust-lib --out-dir "$out" >&2
cp examples/flow/bridge.rs "$out/src/main.rs"
cargo build --quiet --offline --target-dir "$out/target" --manifest-path "$out/Cargo.toml"
export PYTHONDONTWRITEBYTECODE=1
case ${1:-} in
    test)
        cd examples/flow
        ../../target/debug/axiomc audit --contracts flow.ax
        ../../target/debug/axiomc test flow.ax --profile=verified-release
        ../../target/debug/axiomc audit --mutations flow.ax --profile=verified-release --swap-args --limit=1000 --fail-on-survivors
        ../../target/debug/axiomc check release.ax --profile=verified-release
        ../../target/debug/axiomc test release.ax --profile=verified-release
        ../../target/debug/axiomc audit --contracts studio.ax
        ../../target/debug/axiomc test studio.ax --profile=verified-release
        ../../target/debug/axiomc audit --mutations studio.ax --profile=verified-release --limit=1000 --fail-on-survivors
        exec python3 -m unittest -v test_flow test_board ;;
    *) exec python3 examples/flow/app.py "$@" ;;
esac
