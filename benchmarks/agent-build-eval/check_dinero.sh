#!/usr/bin/env bash
# Compare the valid allocation part of the oracle with Dinero's exact BigInt backend.
set -euo pipefail
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
rev=76b969e519dc44675d4af898d25629995d0b16f2
repo="${AXIOM_UPSTREAM_CACHE:-/tmp}/dinero.js"
if ! git -C "$repo" cat-file -e "$rev^{commit}" 2>/dev/null; then
  repo="$work/upstream"
  git init -q --bare "$repo"
  git -C "$repo" fetch --quiet --depth=1 https://github.com/dinerojs/dinero.js.git "$rev"
fi
git -C "$repo" archive "$rev" | tar -x -C "$work"
mkdir "$work/tools"
cp ../shortlist-audit/package*.json "$work/tools/"
npm ci --prefix "$work/tools" --ignore-scripts --no-audit --no-fund
"$work/tools/node_modules/.bin/esbuild" "$work/packages/dinero.js/src/bigint/index.ts" \
  --bundle --platform=node --outfile="$work/big.cjs"
python3 -B - <<'PY' > "$work/cases.json"
from cases import cases
import json
print(json.dumps([[args[1],args[-1],result] for _,args,result in cases("money",3)
                  if args[0] in (4,5) and result]))
PY
cd "$work"
node <<'JS'
const assert = require('node:assert/strict');
const {dinero, allocate, USD} = require('./big.cjs');
const rows = require('./cases.json');
let different = 0;
assert(rows.length > 0);
for (const [amount,weights,expected] of rows) {
  const shares = allocate(dinero({amount:BigInt(amount),currency:USD}),weights.map(BigInt));
  const actual = shares.map(v => v.toJSON().amount);
  const total = weights.reduce((a,b) => a + BigInt(b),0n);
  const floor = weights.map(w => BigInt(amount) * BigInt(w) / total);
  const n = Number(BigInt(amount) - floor.reduce((a,b) => a+b,0n));
  const priority = weights.map((w,i) => i).filter(i => weights[i] > 0);
  const distribute = order => floor.map((v,i) => v + BigInt(order.slice(0,n).includes(i)));
  assert.deepEqual(distribute(priority),expected.map(BigInt));
  assert.deepEqual(actual,distribute(priority.sort((a,b) => weights[b]-weights[a])));
  if(actual.some((v,i) => v !== BigInt(expected[i]))) different++;
}
console.log(rows.length, 'allocations checked,', different, 'priority differences');
JS
