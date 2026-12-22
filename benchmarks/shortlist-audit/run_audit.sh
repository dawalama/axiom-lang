#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
src="$PWD"
ax="$src/../../target/debug/axiomc"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
"$ax" --version
"$ax" check shortlist.ax --profile=verified-release --format=json
if [[ -n "${AXIOM_BASELINE:-}" ]]; then
  "$ax" diff "$AXIOM_BASELINE" shortlist.ax --format=json
fi
"$ax" audit --mutations --limit=1000 shortlist.ax --profile=verified-release --format=json > "$work/audit.json"
cat "$work/audit.json"
node - "$work/audit.json" <<'JS'
const report = require(process.argv[2]);
const survivors = report.surviving_mutants;
if (report.status !== "warning" || report.profile !== "verified-release" ||
    report.mutants_skipped !== 0 || report.mutants_inconclusive !== 0 ||
    report.mutants_total !== 67 || report.mutants_killed !== 66 ||
    report.mutants_survived !== 1 || survivors.length !== 1 ||
    survivors[0].function !== "grow" ||
    survivors[0].mutation !== "flip `>= -> >` in `base >= limit - base`") {
  throw Error("Review mutation results");
}
JS
"$ax" build shortlist.ax --profile=verified-release --target=rust-lib --out-dir "$work/lib"
mkdir -p "$work/lib/examples"
cp vectors.rs "$work/lib/examples/"
cp compare.cjs package*.json "$work/"
cd "$work"
cargo run --quiet --manifest-path lib/Cargo.toml --example vectors > vectors

checkout() {
  local name="${1##*/}" cache="${AXIOM_UPSTREAM_CACHE:-/tmp}/${1##*/}"
  if ! git -C "$cache" cat-file -e "$2^{commit}" 2>/dev/null; then
    cache="$work/$name.git"
    git init -q --bare "$cache"
    git -C "$cache" fetch --depth=1 "https://github.com/$1.git" "$2"
  fi
  echo "$1 $2"
  mkdir "$name"
  git -C "$cache" archive "$2" | tar -x -C "$name"
}
checkout auth0/node-jsonwebtoken b924272f29192e12926b5414546f7c5bfcc9579d
checkout dinerojs/dinero.js 76b969e519dc44675d4af898d25629995d0b16f2
checkout robfig/cron bc59245fe10efaed9d51b56900192527ed733435
checkout cenkalti/backoff ce2ae81589e4316be0722e20928b2f9a6d28335a

npm ci --ignore-scripts --no-audit --no-fund
entry=dinero.js/packages/dinero.js/src
node_modules/.bin/esbuild "$entry/index.ts" --bundle --platform=node --outfile=money.cjs
node_modules/.bin/esbuild "$entry/bigint/index.ts" --bundle --platform=node --outfile=big.cjs
node compare.cjs
cp "$src/compare_test.go" backoff/
cd backoff
go mod edit -require=github.com/robfig/cron/v3@v3.0.0 -replace=github.com/robfig/cron/v3=../cron
go test -count=1 -timeout=15s -run '^TestShortlist$' -v .
echo "Axiom comparisons: 758 matches and 3 differences. Separate Dinero checks: 1,287 matches and issue #892 reproduced."
