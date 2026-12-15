#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
REPOSITORY="iamkun/dayjs"
UPSTREAM_COMMIT="7e639f33c992332df1acc9aeba5b53be9d69def6"
source "$ROOT/benchmarks/audit_setup.sh"


export ESM="$UPSTREAM/src" TZ=UTC
echo '{"type":"module"}' > "$ESM/package.json"
python3 -c '
from pathlib import Path
import os
for p in Path(os.environ["ESM"]).rglob("*.js"):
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
const {default: dayjs} = await import(process.env.ESM + "/index.js");
console.log("dayjs(2023-02-29).isValid() =", dayjs("2023-02-29").isValid(), "->", dayjs("2023-02-29").format("YYYY-MM-DD"));
console.log("dayjs(2024-04-31).isValid() =", dayjs("2024-04-31").isValid(), "->", dayjs("2024-04-31").format("YYYY-MM-DD"));
import assert from "node:assert/strict";
function dateInYear(y) {
  const d = new Date(2000, 1, 15);
  d.setFullYear(y);
  const result = dayjs(d);
  assert.equal(result.year(), y);
  return result;
}
for (const unit of ["year", "month"]) {
  assert.equal(dateInYear(50).startOf(unit).year(), 1950);
  assert.equal(dateInYear(100).startOf(unit).year(), 100);
}
const y50 = dateInYear(50);
assert.equal(y50.isSame(y50, "year"), false);
assert.equal(y50.isAfter(y50, "year"), true);
assert.equal(dateInYear(0).daysInMonth(), 28);
assert.equal(dateInYear(400).daysInMonth(), 29);
console.log("Confirmed early-year and February findings");

'

echo "=== 3. Run 520-case differential equivalence vs upstream day.js ==="
mkdir -p "$OUT_LIB/examples"
cat > "$OUT_LIB/examples/diff_runner.rs" << 'EOF'
use calendar::CalendarDate;
fn fmt(d: &CalendarDate) -> String { format!("{:04}-{:02}-{:02}", d.year, d.month, d.day) }
fn main() {
    let early = CalendarDate { year: 50, month: 2, day: 15 };
    assert_eq!(calendar::start_of_year(early.clone()).year, 50);
    assert_eq!(calendar::start_of_month(early.clone()).year, 50);
    assert!(calendar::is_same_year(early.clone(), early.clone()));
    assert!(!calendar::is_after_year(early.clone(), early));
    assert_eq!(calendar::days_in_month(0, 2), 29);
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
cargo run --offline --manifest-path "$OUT_LIB/Cargo.toml" --example diff_runner > "$VECTORS"
node --input-type=module -e '
import fs from "node:fs";
const {default: dayjs} = await import(process.env.ESM + "/index.js");
const lines = fs.readFileSync(process.env.VECTORS, "utf8").trim().split("\n");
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
if (total !== 520 || matched !== total) process.exit(1);
'
