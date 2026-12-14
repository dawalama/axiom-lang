const fs = require("fs");
const path = require("path");
const mod = require("../ts/dist/checkout.js");

const suite = JSON.parse(
  fs.readFileSync(path.join(__dirname, "adversarial_cases.json"), "utf8")
);

let passed = 0;
let failed = 0;
const failures = [];

function deepEq(a, b) {
  return JSON.stringify(a) === JSON.stringify(b);
}

for (const c of suite.cases) {
  try {
    let actual;
    if (c.fn === "vip_discount_pct_batch") {
      actual = c.args.map((x) => mod.vip_discount_pct(x));
    } else {
      actual = mod[c.fn](...c.args);
    }

    if ("expect" in c) {
      if (deepEq(actual, c.expect)) {
        passed++;
      } else {
        failed++;
        failures.push(`${c.id}: expected ${JSON.stringify(c.expect)}, got ${JSON.stringify(actual)}`);
      }
    } else if ("expect_ok" in c) {
      if (actual && actual.ok === true && deepEq(actual.value, c.expect_ok)) {
        passed++;
      } else {
        failed++;
        failures.push(`${c.id}: expected ok ${JSON.stringify(c.expect_ok)}, got ${JSON.stringify(actual)}`);
      }
    } else if (c.expect_err) {
      if (actual && actual.ok === false) {
        passed++;
      } else {
        failed++;
        failures.push(`${c.id}: expected err, got ${JSON.stringify(actual)}`);
      }
    }
  } catch (e) {
    failed++;
    failures.push(`${c.id}: threw ${e.message}`);
  }
}

for (const j of suite.json_boundary_cases) {
  try {
    const res = mod.parse_checkout_request_json(j.json);
    const isOk = Boolean(res && res.ok === true);
    if (isOk === j.expect_ok) {
      passed++;
    } else {
      failed++;
      failures.push(`${j.id}: expected ok=${j.expect_ok}, got ${JSON.stringify(res)}`);
    }
  } catch (e) {
    failed++;
    failures.push(`${j.id}: threw ${e.message}`);
  }
}

console.log(`TS hidden adversarial suite: ${passed}/${passed + failed} passed, ${failed} failed`);
for (const f of failures) console.log("  FAIL:", f);
process.exit(failed === 0 ? 0 : 1);
