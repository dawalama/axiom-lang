#!/usr/bin/env bash
# Build the Axiom examples and measure them with hyperfine when available.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
AXIOMC="$ROOT/target/debug/axiomc"
OUT="$ROOT/benchmarks/results"

if [[ ! -x "$AXIOMC" ]]; then
  echo "axiomc not found at $AXIOMC - run 'cargo build -p axiom-cli' first" >&2
  exit 1
fi

mkdir -p "$OUT/bin"
for example in "$ROOT"/examples/*.ax; do
  "$AXIOMC" build "$example" --out-dir "$OUT/bin"
done

echo
echo "Binaries: $OUT/bin"
if command -v hyperfine >/dev/null 2>&1; then
  hyperfine --warmup 3 "$OUT"/bin/*
else
  echo "hyperfine not found - falling back to /usr/bin/time"
  for binary in "$OUT"/bin/*; do
    echo "== $binary"
    if [[ "$(uname -s)" == "Darwin" ]]; then
      /usr/bin/time -l "$binary" 2>&1 | tail -8 || true
    else
      /usr/bin/time -v "$binary" 2>&1 | rg "Maximum resident|Elapsed" || true
    fi
  done
fi
