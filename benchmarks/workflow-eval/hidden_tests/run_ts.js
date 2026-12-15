const fs = require("fs");
const path = require("path");
const mod = require("../ts/dist/workflow.js");

const suite = JSON.parse(
  fs.readFileSync(path.join(__dirname, "adversarial_workflow.json"), "utf8")
);

let passed = 0;
let failed = 0;
const failures = [];
const deepEq = (a, b) => JSON.stringify(a) === JSON.stringify(b);

for (const c of suite.cases) {
  try {
    if (c.fn === "complete_step_sequence") {
      const [stepId, ts] = c.args;
      const base = { step_1: 1700000000 };
      const r1 = mod.complete_step(base, stepId, ts);
      const r2 = r1.ok ? mod.complete_step(r1.value, stepId, ts) : { ok: true };
      if (r1.ok === true && r1.value.step_1 === 1700000000 && r1.value[stepId] === ts && r2.ok === false) passed++;
      else { failed++; failures.push(`${c.id}: r1=${JSON.stringify(r1)} r2=${JSON.stringify(r2)}`); }
      continue;
    }
    const actual = mod[c.fn](...c.args);
    if ("expect" in c) {
      if (deepEq(actual, c.expect)) passed++;
      else { failed++; failures.push(`${c.id}: expected ${JSON.stringify(c.expect)}, got ${JSON.stringify(actual)}`); }
    } else if ("expect_ok" in c) {
      if (actual && actual.ok === true && deepEq(actual.value, c.expect_ok)) passed++;
      else { failed++; failures.push(`${c.id}: expected ok ${JSON.stringify(c.expect_ok)}, got ${JSON.stringify(actual)}`); }
    } else if (c.expect_err) {
      if (actual && actual.ok === false) passed++;
      else { failed++; failures.push(`${c.id}: expected err, got ${JSON.stringify(actual)}`); }
    }
  } catch (e) {
    failed++;
    failures.push(`${c.id}: threw ${e.message}`);
  }
}

for (const j of suite.json_boundary_cases) {
  try {
    const res = mod.parse_job_spec_json(j.json);
    const isOk = Boolean(res && res.ok === true);
    if (isOk === j.expect_ok) passed++;
    else { failed++; failures.push(`${j.id}: expected ok=${j.expect_ok}, got ${JSON.stringify(res)}`); }
  } catch (e) {
    failed++;
    failures.push(`${j.id}: threw ${e.message}`);
  }
}

console.log(`Flash TS hidden workflow suite: ${passed}/${passed + failed} passed, ${failed} failed`);
for (const f of failures) console.log("  FAIL:", f);
process.exit(failed === 0 ? 0 : 1);
