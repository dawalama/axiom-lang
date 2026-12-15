const fs = require("fs");
const path = require("path");
const mod = require("../ts/dist/checkout.js");

const suite = JSON.parse(
  fs.readFileSync(path.join(__dirname, "adversarial_13_18.json"), "utf8")
);

let passed = 0;
let failed = 0;
const failures = [];

function deepEq(a, b) {
  return JSON.stringify(a) === JSON.stringify(b);
}

for (const c of suite.cases) {
  try {
    if (c.fn === "record_refund_tx_sequence") {
      const [id, amt] = c.args;
      const r1 = mod.record_refund_tx({}, id, amt);
      const r2 = r1.ok ? mod.record_refund_tx(r1.value, id, amt) : { ok: true };
      if (r1.ok === true && r2.ok === false) {
        passed++;
      } else {
        failed++;
        failures.push(`${c.id}: r1=${JSON.stringify(r1)} r2=${JSON.stringify(r2)}`);
      }
      continue;
    }
    const actual = mod[c.fn](...c.args);
    if ("expect" in c) {
      if (deepEq(actual, c.expect)) passed++;
      else {
        failed++;
        failures.push(`${c.id}: expected ${JSON.stringify(c.expect)}, got ${JSON.stringify(actual)}`);
      }
    } else if ("expect_ok" in c) {
      if (actual && actual.ok === true && deepEq(actual.value, c.expect_ok)) passed++;
      else {
        failed++;
        failures.push(`${c.id}: expected ok ${JSON.stringify(c.expect_ok)}, got ${JSON.stringify(actual)}`);
      }
    } else if (c.expect_err) {
      if (actual && actual.ok === false) passed++;
      else {
        failed++;
        failures.push(`${c.id}: expected err, got ${JSON.stringify(actual)}`);
      }
    }
  } catch (e) {
    failed++;
    failures.push(`${c.id}: threw ${e.message}`);
  }
}

console.log(`TS hidden adversarial suite (T13-18): ${passed}/${passed + failed} passed, ${failed} failed`);
for (const f of failures) console.log("  FAIL:", f);
process.exit(failed === 0 ? 0 : 1);
