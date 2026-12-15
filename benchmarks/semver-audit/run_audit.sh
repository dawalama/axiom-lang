#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
REPOSITORY="npm/node-semver"
UPSTREAM_COMMIT="b37b033b585ad5e575afeccadb426ea41bc6cea4"
source "$ROOT/benchmarks/audit_setup.sh"


echo "=== 1. Verify semver.ax under --profile=verified-release ==="
"$ROOT/target/debug/axiomc" build "$ROOT/benchmarks/semver-audit/semver.ax" --profile=verified-release --target=rust-lib --out-dir "$OUT_LIB"

echo "=== 2. Reproduce upstream node-semver findings locally ==="
node -e '
const semver = require(process.env.UPSTREAM);
const assert = require("node:assert/strict");
const m = Number.MAX_SAFE_INTEGER;
for (const [part, version] of [["major", x => x+".0.0"], ["minor", x => "1."+x+".0"], ["patch", x => "1.0."+x]]) {
  assert.equal(semver.inc(version(m-1), part), version(m));
  const invalid = version(m+1);
  assert.equal(semver.inc(version(m), part), invalid);
  assert.equal(semver.valid(invalid), null);
  assert.equal(semver.inc(invalid, part), null);
  const instance = new semver.SemVer(version(m));
  assert.equal(instance.inc(part).inc(part).version, invalid);
}
const a = BigInt(m)+1n, b = a+1n;
const pre = x => "1.0.0-"+x;
assert.equal(semver.valid(pre(a)), pre(a));
assert.equal(semver.valid(pre(b)), pre(b));
assert.equal(semver.compare(pre(m-1), pre(m)), -1);
assert.equal(semver.compare(pre(a), pre(b)), 0);
assert.equal(semver.eq(pre(a), pre(b)), true);
for (const [op, v] of [["^", m+".0.0"], ["~", "1."+m+".0"]]) {
  assert.equal(semver.validRange(op+v), null);
  assert.equal(semver.satisfies(v, op+v), false);
}
assert(semver.satisfies(m+".0.0", "~"+m+".0.0"));
assert(semver.satisfies("1."+m+".0", "^1."+m+".0"));
console.log("Confirmed increment, numeric precedence and range findings");

'

echo "=== 3. Run 1,045-case differential equivalence vs upstream node-semver ==="
mkdir -p "$OUT_LIB/examples"
cat > "$OUT_LIB/examples/diff_runner.rs" << 'EOF'
use semver::{CompOp, DiffKind, ReleaseType, Version};
fn ver_str(v: &Version) -> String {
    if v.has_pre { format!("{}.{}.{}-{}", v.major, v.minor, v.patch, v.pre_num) } else { format!("{}.{}.{}", v.major, v.minor, v.patch) }
}
fn diff_str(d: DiffKind) -> &'static str {
    match d {
        DiffKind::NoneDiff => "null", DiffKind::Major => "major", DiffKind::Minor => "minor",
        DiffKind::Patch => "patch", DiffKind::Premajor => "premajor", DiffKind::Preminor => "preminor",
        DiffKind::Prepatch => "prepatch", DiffKind::Prerelease => "prerelease",
    }
}
fn main() {
    let max = Version { major: 9_007_199_254_740_991, minor: 0, patch: 0, has_pre: false, pre_num: 0 };
    assert!(semver::inc(max.clone(), ReleaseType::Major).is_err());
    assert!(semver::satisfies(max.clone(), CompOp::Caret, max));
    let minor = Version { major: 1, minor: 9_007_199_254_740_991, patch: 0, has_pre: false, pre_num: 0 };
    assert!(semver::inc(minor.clone(), ReleaseType::Minor).is_err());
    assert!(semver::satisfies(minor.clone(), CompOp::Tilde, minor));
    let pre = |pre_num| Version { major: 1, minor: 0, patch: 0, has_pre: true, pre_num };
    assert_eq!(semver::compare(pre(9_007_199_254_740_992), pre(9_007_199_254_740_993)), -1);
    let versions = vec![
        Version { major: 0, minor: 0, patch: 0, has_pre: false, pre_num: 0 },
        Version { major: 0, minor: 0, patch: 0, has_pre: true, pre_num: 1 },
        Version { major: 0, minor: 0, patch: 1, has_pre: false, pre_num: 0 },
        Version { major: 0, minor: 1, patch: 0, has_pre: false, pre_num: 0 },
        Version { major: 0, minor: 1, patch: 2, has_pre: true, pre_num: 0 },
        Version { major: 1, minor: 0, patch: 0, has_pre: true, pre_num: 0 },
        Version { major: 1, minor: 0, patch: 0, has_pre: true, pre_num: 1 },
        Version { major: 1, minor: 0, patch: 0, has_pre: false, pre_num: 0 },
        Version { major: 1, minor: 2, patch: 3, has_pre: true, pre_num: 42 },
        Version { major: 1, minor: 2, patch: 3, has_pre: false, pre_num: 0 },
        Version { major: 2, minor: 0, patch: 0, has_pre: false, pre_num: 0 },
    ];
    for a in &versions { for b in &versions { println!("CMP|{}|{}|{}|{}", ver_str(a), ver_str(b), semver::compare(a.clone(), b.clone()), diff_str(semver::diff(a.clone(), b.clone()))); } }
    for v in &versions {
        for (rn, r) in [("major", ReleaseType::Major), ("minor", ReleaseType::Minor), ("patch", ReleaseType::Patch), ("premajor", ReleaseType::Premajor), ("preminor", ReleaseType::Preminor), ("prepatch", ReleaseType::Prepatch), ("prerelease", ReleaseType::Prerelease)] {
            println!("INC|{}|{}|{}", ver_str(v), rn, ver_str(&semver::inc(v.clone(), r).unwrap()));
        }
    }
    for v in &versions { for t in &versions {
        for (on, op) in [("=", CompOp::Eq), ("<", CompOp::Lt), ("<=", CompOp::Le), (">", CompOp::Gt), (">=", CompOp::Ge), ("^", CompOp::Caret), ("~", CompOp::Tilde)] {
            println!("SAT|{}|{}|{}|{}", ver_str(v), on, ver_str(t), semver::satisfies(v.clone(), op, t.clone()));
        }
    }}
}
EOF
cargo run --offline --manifest-path "$OUT_LIB/Cargo.toml" --example diff_runner > "$VECTORS"
node -e '
const fs = require("fs");
const semver = require(process.env.UPSTREAM);
const lines = fs.readFileSync(process.env.VECTORS, "utf8").trim().split("\n");
let total = 0, matched = 0;
for (const line of lines) {
  const p = line.split("|");
  total++;
  if (p[0] === "CMP" && p[3] === String(semver.compare(p[1], p[2])) && p[4] === String(semver.diff(p[1], p[2]))) matched++;
  else if (p[0] === "INC" && p[3] === String(semver.inc(p[1], p[2]))) matched++;
  else if (p[0] === "SAT" && p[4] === String(semver.satisfies(p[1], p[2] + p[3]))) matched++;
}
console.log(`Differential equivalence: ${matched}/${total} matched`);
if (total !== 1045 || matched !== total) process.exit(1);
'
