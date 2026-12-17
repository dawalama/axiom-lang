#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
ax="$PWD/../../target/debug/axiomc"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
"$ax" --version
"$ax" check states.ax --profile=verified-release --format=json
if [[ -n "${AXIOM_BASELINE:-}" ]]; then
  "$ax" diff "$AXIOM_BASELINE" states.ax --format=json
fi
"$ax" audit --mutations states.ax --profile=verified-release --format=json > "$work/mutations.json"
cat "$work/mutations.json"
node - "$work/mutations.json" <<'JS'
const r = require(process.argv[2]);
if (r.status !== 'warning' || r.profile !== 'verified-release' ||
    r.mutants_total !== 27 || r.mutants_killed !== 23 ||
    r.mutants_inconclusive !== 0 || r.mutants_survived !== 4 ||
    r.surviving_mutants.some(m => m.function !== "trace_step" || !m.mutation.includes("cur."))) {
  throw Error('Review state audit mutation results');
}
JS
"$ax" build states.ax --profile=verified-release --target=rust-lib --out-dir "$work/lib"
mkdir -p "$work/lib/examples"
cp vectors.rs "$work/lib/examples/"
cp machine.cjs graph.py csv.go package*.json "$work/"
cd "$work"
cargo run --quiet --manifest-path lib/Cargo.toml --example vectors
npm ci --ignore-scripts --no-audit --no-fund
node machine.cjs
python3 -I graph.py
go version
python3 -I - "$(go env GOROOT)/src/encoding/csv/reader.go" <<'PY'
import hashlib, pathlib, sys
digest = hashlib.sha256(pathlib.Path(sys.argv[1]).read_bytes()).hexdigest()
if digest != "c37960d74220590547febce08339aa321f4d85c524740451e14692ebbc9fef1e":
    sys.exit("Expected the pinned Go encoding/csv reader")
PY
go run csv.go
