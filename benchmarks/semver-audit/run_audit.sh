#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
UPSTREAM="/tmp/node-semver"
UPSTREAM_COMMIT="b37b033"
OUT_LIB="/tmp/semver-axiom-lib"

if [ ! -d "$UPSTREAM" ]; then
  git clone --filter=blob:none https://github.com/npm/node-semver.git "$UPSTREAM"
fi
git -C "$UPSTREAM" fetch --quiet origin "$UPSTREAM_COMMIT" || true
git -C "$UPSTREAM" checkout --quiet "$UPSTREAM_COMMIT"
ACTUAL_COMMIT="$(git -C "$UPSTREAM" rev-parse --short HEAD)"
if [ "$ACTUAL_COMMIT" != "$UPSTREAM_COMMIT" ]; then
  echo "ERROR: expected upstream commit $UPSTREAM_COMMIT, got $ACTUAL_COMMIT" >&2
  exit 1
fi
echo "Pinned upstream commit: $ACTUAL_COMMIT"
echo "axiomc SHA-256:         $(shasum -a 256 "$ROOT/target/debug/axiomc" | awk '{print $1}')"

echo "=== 1. Verify semver.ax under --profile=verified-release ==="
"$ROOT/target/debug/axiomc" build "$ROOT/benchmarks/semver-audit/semver.ax" --profile=verified-release --target=rust-lib --out-dir "$OUT_LIB"

echo "=== 2. Reproduce upstream node-semver findings locally ==="
node -e '
const semver = require("/tmp/node-semver");
const v1 = semver.inc("9007199254740991.0.0", "major");
console.log("inc(MAX_SAFE, major) =", v1, "valid =", semver.valid(v1));
console.log("compare(1.0.0-9007199254740992, 1.0.0-9007199254740993) =", semver.compare("1.0.0-9007199254740992", "1.0.0-9007199254740993"));
console.log("satisfies(MAX_SAFE.0.0, ^MAX_SAFE.0.0) =", semver.satisfies("9007199254740991.0.0", "^9007199254740991.0.0"));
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
cargo run --offline --manifest-path "$OUT_LIB/Cargo.toml" --example diff_runner > /tmp/axiom_semver_out.txt
node -e '
const fs = require("fs");
const semver = require("/tmp/node-semver");
const lines = fs.readFileSync("/tmp/axiom_semver_out.txt", "utf8").trim().split("\n");
let total = 0, matched = 0;
for (const line of lines) {
  const p = line.split("|");
  total++;
  if (p[0] === "CMP" && p[3] === String(semver.compare(p[1], p[2])) && p[4] === String(semver.diff(p[1], p[2]))) matched++;
  else if (p[0] === "INC" && p[3] === String(semver.inc(p[1], p[2]))) matched++;
  else if (p[0] === "SAT" && p[4] === String(semver.satisfies(p[1], p[2] + p[3]))) matched++;
}
console.log(`Differential equivalence: ${matched}/${total} matched`);
if (matched !== total) process.exit(1);
'
