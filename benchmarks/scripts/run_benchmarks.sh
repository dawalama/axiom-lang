#!/usr/bin/env bash
# Keep one manifest per program. Only time executables from this invocation.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
AXIOMC="${AXIOMC:-$ROOT/target/debug/axiomc}"
OUT="${AXIOM_RESULTS:-$ROOT/benchmarks/results}"

if [[ ! -x "$AXIOMC" ]]; then
  echo "axiomc not found at $AXIOMC - run 'cargo build -p axiom-cli' first" >&2
  exit 1
fi

mkdir -p "$OUT"
run_dir="$(mktemp -d "$OUT/run.XXXXXXXX")"
binaries=()
for example in "$ROOT"/examples/{01_safe_math,02_realworld_articles,03_resp_parser}.ax; do
  dir="$run_dir/$(basename "$example" .ax)"
  "$AXIOMC" build "$example" --profile=verified-release --out-dir "$dir"
  [[ -s "$dir/axiom.manifest.json" ]]
  count=${#binaries[@]}
  for file in "$dir"/*; do
    if [[ -f "$file" && -x "$file" ]]; then
      binaries+=("$file")
    fi
  done
  if [[ ${#binaries[@]} -ne $((count + 1)) ]]; then
    echo "expected one executable in $dir" >&2
    exit 1
  fi
done

echo "Binaries: $run_dir"
if command -v hyperfine >/dev/null 2>&1; then
  hyperfine --shell=none --warmup 3 "${binaries[@]}"
else
  for binary in "${binaries[@]}"; do
    echo "== $binary"
    /usr/bin/time -p "$binary"
  done
fi
