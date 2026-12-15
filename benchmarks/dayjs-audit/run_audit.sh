#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
UPSTREAM="/tmp/dayjs"
UPSTREAM_COMMIT="7e639f3"
ESM="/tmp/dayjs_esm"
OUT_LIB="/tmp/dayjs-axiom-lib"

if [ ! -d "$UPSTREAM" ]; then
  git clone --filter=blob:none https://github.com/iamkun/dayjs.git "$UPSTREAM"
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

rm -rf "$ESM"
cp -r "$UPSTREAM/src" "$ESM"
python3 -c '
from pathlib import Path
for p in Path("/tmp/dayjs_esm").rglob("*.js"):
    s = p.read_text()
    s = s.replace("from \x27./constant\x27", "from \x27./constant.js\x27")
    s = s.replace("from \x27./locale/en\x27", "from \x27./locale/en.js\x27")
    s = s.replace("from \x27./utils\x27", "from \x27./utils.js\x27")
    p.write_text(s)
'

echo "=== 1. Verify calendar.ax under --profile=verified-release ==="
"$ROOT/target/debug/axiomc" build "$ROOT/benchmarks/dayjs-audit/calendar.ax" --profile=verified-release --target=rust-lib --out-dir "$OUT_LIB"

echo "=== 2. Reproduce upstream day.js findings locally ==="
node --input-type=module -e '
import dayjs from "/tmp/dayjs_esm/index.js";
console.log("dayjs(2023-02-29).isValid() =", dayjs("2023-02-29").isValid(), "->", dayjs("2023-02-29").format("YYYY-MM-DD"));
console.log("dayjs(2024-04-31).isValid() =", dayjs("2024-04-31").isValid(), "->", dayjs("2024-04-31").format("YYYY-MM-DD"));
const y50 = dayjs("2000-06-15").subtract(1950, "year");
console.log("y50.startOf(year)           =", y50.startOf("year").format("YYYY-MM-DD"));
console.log("y50.isSame(y50, year)       =", y50.isSame(y50, "year"));
console.log("y50.isAfter(y50, year)      =", y50.isAfter(y50, "year"));
const y00 = dayjs("2000-02-15").subtract(2000, "year");
console.log("year 0000 daysInMonth()     =", y00.daysInMonth());
'

echo "=== 3. Run 520-case differential equivalence vs upstream day.js ==="
mkdir -p "$OUT_LIB/examples"
cat > "$OUT_LIB/examples/diff_runner.rs" << 'EOF'
use calendar::CalendarDate;
fn fmt(d: &CalendarDate) -> String { format!("{:04}-{:02}-{:02}", d.year, d.month, d.day) }
fn main() {
    let dates = vec![
        CalendarDate { year: 1900, month: 2, day: 28 }, CalendarDate { year: 1999, month: 12, day: 31 },
        CalendarDate { year: 2000, month: 2, day: 29 }, CalendarDate { year: 2023, month: 1, day: 31 },
        CalendarDate { year: 2023, month: 2, day: 28 }, CalendarDate { year: 2023, month: 3, day: 31 },
        CalendarDate { year: 2024, month: 1, day: 31 }, CalendarDate { year: 2024, month: 2, day: 29 },
        CalendarDate { year: 2024, month: 4, day: 30 }, CalendarDate { year: 2025, month: 8, day: 15 },
    ];
    for d in &dates {
        println!("META|{}|{}|{}|{}|{}|{}", fmt(d), calendar::days_in_month(d.year, d.month),
            fmt(&calendar::start_of_year(d.clone())), fmt(&calendar::end_of_year(d.clone())),
            fmt(&calendar::start_of_month(d.clone())), fmt(&calendar::end_of_month(d.clone())));
    }
    for a in &dates {
        for b in &dates {
            println!("CMP|{}|{}|{}|{}|{}", fmt(a), fmt(b),
                calendar::is_same_year(a.clone(), b.clone()),
                calendar::is_same_month(a.clone(), b.clone()),
                calendar::is_after_year(a.clone(), b.clone()));
        }
    }
    for d in &dates {
        for m in [-25, -13, -12, -1, 0, 1, 2, 12, 13, 25] {
            println!("ADDM|{}|{}|{}", fmt(d), m, fmt(&calendar::add_months(d.clone(), m).unwrap()));
        }
        for y in [-100, -4, -1, 0, 1, 4, 100] {
            println!("ADDY|{}|{}|{}", fmt(d), y, fmt(&calendar::add_years(d.clone(), y).unwrap()));
        }
    }
}
EOF
cargo run --offline --manifest-path "$OUT_LIB/Cargo.toml" --example diff_runner > /tmp/axiom_dayjs_out.txt
node --input-type=module -e '
import fs from "node:fs";
import dayjs from "/tmp/dayjs_esm/index.js";
const lines = fs.readFileSync("/tmp/axiom_dayjs_out.txt", "utf8").trim().split("\n");
let total = 0, matched = 0;
for (const line of lines) {
  const p = line.split("|");
  if (p[0] === "META") {
    const [, ds, dim, soy, eoy, som, eom] = p;
    const d = dayjs(ds);
    for (const [ax, js] of [[dim, String(d.daysInMonth())], [soy, d.startOf("year").format("YYYY-MM-DD")], [eoy, d.endOf("year").format("YYYY-MM-DD")], [som, d.startOf("month").format("YYYY-MM-DD")], [eom, d.endOf("month").format("YYYY-MM-DD")]]) {
      total++; if (ax === js) matched++;
    }
  } else if (p[0] === "CMP") {
    const [, a, b, sy, sm, ay] = p;
    const da = dayjs(a), db = dayjs(b);
    for (const [ax, js] of [[sy, String(da.isSame(db, "year"))], [sm, String(da.isSame(db, "month"))], [ay, String(da.isAfter(db, "year"))]]) {
      total++; if (ax === js) matched++;
    }
  } else if (p[0] === "ADDM") {
    total++; if (p[3] === dayjs(p[1]).add(Number(p[2]), "month").format("YYYY-MM-DD")) matched++;
  } else if (p[0] === "ADDY") {
    total++; if (p[3] === dayjs(p[1]).add(Number(p[2]), "year").format("YYYY-MM-DD")) matched++;
  }
}
console.log(`Differential equivalence: ${matched}/${total} matched`);
if (matched !== total) process.exit(1);
'
