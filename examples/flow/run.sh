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
orders=target/flow/order
"$ax" build examples/orders/order.ax --profile=verified-release --target=rust-lib --out-dir "$orders" >&2
cp examples/orders/main.rs "$orders/src/main.rs"
cargo build --quiet --offline --target-dir "$orders/target" --manifest-path "$orders/Cargo.toml"
export PYTHONDONTWRITEBYTECODE=1
if [[ ${1:-} != --json && ${1:-} != --replay ]]; then
    bash flow/build.sh >&2
    python3 -B flow/flowctl.py sample >target/flow/tables/inspect.html
fi
case ${1:-} in
    test)
        cd examples/flow
        ../../target/debug/axiomc audit --contracts flow.ax
        ../../target/debug/axiomc test flow.ax --profile=verified-release
        ../../target/debug/axiomc audit --mutations flow.ax --profile=verified-release --swap-args --limit=1000 --fail-on-survivors
        ../../target/debug/axiomc test edit.ax --profile=verified-release
        ../../target/debug/axiomc test ../orders/order.ax --profile=verified-release
        ../../target/debug/axiomc check release.ax --profile=verified-release
        ../../target/debug/axiomc test release.ax --profile=verified-release
        ../../target/debug/axiomc audit --contracts studio.ax
        ../../target/debug/axiomc test studio.ax --profile=verified-release
        ../../target/debug/axiomc audit --mutations studio.ax --profile=verified-release --limit=1000 --fail-on-survivors
        ../../target/debug/axiomc audit --contracts --timeout-ms=20000 ../../flow/tables.ax
        ../../target/debug/axiomc test ../../flow/tables.ax --profile=verified-release
        ../../target/debug/axiomc audit --mutations ../../flow/tables.ax --profile=verified-release --limit=1000 --fail-on-survivors
        (cd ../../flow && python3 -m unittest -v test_runtime test_graph test_workspace test_tables)
        exec python3 -m unittest -v test_flow test_board test_orders ;;
    *) exec python3 examples/flow/app.py "$@" ;;
esac
