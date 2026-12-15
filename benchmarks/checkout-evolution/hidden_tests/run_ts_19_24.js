const fs = require("fs");
const path = require("path");
const mod = require("../ts/dist/checkout.js");

const suite = JSON.parse(
  fs.readFileSync(path.join(__dirname, "adversarial_19_24.json"), "utf8")
);

let passed = 0;
let failed = 0;
const failures = [];
const deepEq = (a, b) => JSON.stringify(a) === JSON.stringify(b);

for (const c of suite.cases) {
  try {
    if (c.fn === "bulk_discount_pct_batch") {
      const actual = c.args.map((q) => mod.bulk_discount_pct(q));
      if (deepEq(actual, c.expect)) passed++;
      else { failed++; failures.push(`${c.id}: got ${JSON.stringify(actual)}`); }
      continue;
    }
    if (c.fn === "redeem_coupon_once_sequence") {
      const [code, orderId] = c.args;
      const base = { OLD_COUPON: 99 };
      const r1 = mod.redeem_coupon_once(base, code, orderId);
      const r2 = r1.ok ? mod.redeem_coupon_once(r1.value, code, orderId) : { ok: true };
      if (r1.ok === true && r1.value.OLD_COUPON === 99 && r1.value[code] === orderId && r2.ok === false) passed++;
      else { failed++; failures.push(`${c.id}: r1=${JSON.stringify(r1)} r2=${JSON.stringify(r2)}`); }
      continue;
    }
    const actual = mod[c.fn](...c.args);
    if (deepEq(actual, c.expect)) passed++;
    else { failed++; failures.push(`${c.id}: expected ${JSON.stringify(c.expect)}, got ${JSON.stringify(actual)}`); }
  } catch (e) {
    failed++;
    failures.push(`${c.id}: threw ${e.message}`);
  }
}

console.log(`TS hidden adversarial suite (T19-24): ${passed}/${passed + failed} passed, ${failed} failed`);
for (const f of failures) console.log("  FAIL:", f);
process.exit(failed === 0 ? 0 : 1);
