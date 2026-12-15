const assert = require("node:assert/strict");
const wf = require("./dist/workflow.js");

let passed = 0;
function test(name, fn) {
  fn();
  passed += 1;
}

// Ticket 1: is_terminal
test("is_terminal terminal states", () => {
  assert.equal(wf.is_terminal("Completed"), true);
  assert.equal(wf.is_terminal("Failed"), true);
  assert.equal(wf.is_terminal("Cancelled"), true);
});

test("is_terminal non-terminal states", () => {
  assert.equal(wf.is_terminal("Pending"), false);
  assert.equal(wf.is_terminal("Running"), false);
  assert.equal(wf.is_terminal("Retrying"), false);
});

// Ticket 2: start_job
test("start_job valid transitions", () => {
  assert.deepEqual(wf.start_job("Pending", 0, 0), { ok: true, value: "Running" });
  assert.deepEqual(wf.start_job("Pending", 2, 3), { ok: true, value: "Running" });
  assert.deepEqual(wf.start_job("Retrying", 3, 3), { ok: true, value: "Running" });
});

test("start_job invalid states and retry budgets", () => {
  assert.equal(wf.start_job("Running", 0, 3).ok, false);
  assert.equal(wf.start_job("Completed", 0, 3).ok, false);
  assert.equal(wf.start_job("Failed", 0, 3).ok, false);
  assert.equal(wf.start_job("Cancelled", 0, 3).ok, false);
  assert.equal(wf.start_job("Pending", 4, 3).ok, false);
  assert.equal(wf.start_job("Retrying", 1, 0).ok, false);
  assert.equal(wf.start_job("Pending", -1, 3).ok, false);
  assert.equal(wf.start_job("Pending", 0, 11).ok, false);
});

// Ticket 3: record_failure
test("record_failure transitions to Retrying or Failed", () => {
  assert.deepEqual(wf.record_failure("Running", 0, 3), {
    ok: true,
    value: { next_state: "Retrying", next_attempts: 1 },
  });
  assert.deepEqual(wf.record_failure("Running", 2, 3), {
    ok: true,
    value: { next_state: "Retrying", next_attempts: 3 },
  });
  assert.deepEqual(wf.record_failure("Running", 3, 3), {
    ok: true,
    value: { next_state: "Failed", next_attempts: 4 },
  });
  assert.deepEqual(wf.record_failure("Running", 0, 0), {
    ok: true,
    value: { next_state: "Failed", next_attempts: 1 },
  });
});

test("record_failure rejects non-Running or exceeded attempts", () => {
  assert.equal(wf.record_failure("Pending", 0, 3).ok, false);
  assert.equal(wf.record_failure("Retrying", 1, 3).ok, false);
  assert.equal(wf.record_failure("Completed", 0, 3).ok, false);
  assert.equal(wf.record_failure("Failed", 1, 1).ok, false);
  assert.equal(wf.record_failure("Cancelled", 0, 3).ok, false);
  assert.equal(wf.record_failure("Running", 4, 3).ok, false);
});

// Ticket 4: cancel_job
test("cancel_job non-terminal vs terminal", () => {
  assert.deepEqual(wf.cancel_job("Pending"), { ok: true, value: "Cancelled" });
  assert.deepEqual(wf.cancel_job("Running"), { ok: true, value: "Cancelled" });
  assert.deepEqual(wf.cancel_job("Retrying"), { ok: true, value: "Cancelled" });
  assert.equal(wf.cancel_job("Completed").ok, false);
  assert.equal(wf.cancel_job("Failed").ok, false);
  assert.equal(wf.cancel_job("Cancelled").ok, false);
});

// Ticket 5: complete_step
test("complete_step adds new step without mutating input and rejects duplicates", () => {
  const initial = { step_a: 100 };
  const res1 = wf.complete_step(initial, "step_b", 200);
  assert.equal(res1.ok, true);
  assert.deepEqual(res1.value, { step_a: 100, step_b: 200 });
  assert.deepEqual(initial, { step_a: 100 });

  const dup = wf.complete_step(res1.value, "step_a", 300);
  assert.deepEqual(dup, { ok: false, error: "step already completed" });

  // Prototype property names should not collide
  const protoRes = wf.complete_step({}, "toString", 400);
  assert.equal(protoRes.ok, true);
  assert.equal(protoRes.value.toString, 400);
});

// Ticket 6: retry_backoff_ms
test("retry_backoff_ms linear and capped at 300000", () => {
  assert.equal(wf.retry_backoff_ms(1000, 0), 1000);
  assert.equal(wf.retry_backoff_ms(1000, 2), 3000);
  assert.equal(wf.retry_backoff_ms(60000, 4), 300000);
  assert.equal(wf.retry_backoff_ms(60000, 10), 300000);
  assert.equal(wf.retry_backoff_ms(100, 0), 100);
});

// Ticket 7: parse_job_spec_json
test("parse_job_spec_json valid payloads", () => {
  const valid = JSON.stringify({
    job_id: "wf_order_42",
    max_retries: 3,
    total_steps: 5,
    base_delay_ms: 1000,
  });
  assert.deepEqual(wf.parse_job_spec_json(valid), {
    ok: true,
    value: {
      job_id: "wf_order_42",
      max_retries: 3,
      total_steps: 5,
      base_delay_ms: 1000,
    },
  });

  // Boundary values
  const boundary = JSON.stringify({
    job_id: "a".repeat(64),
    max_retries: 0,
    total_steps: 100,
    base_delay_ms: 60000,
  });
  assert.equal(wf.parse_job_spec_json(boundary).ok, true);
});

test("parse_job_spec_json invalid payloads", () => {
  const cases = [
    "not json",
    "[]",
    "null",
    "{}",
    JSON.stringify({ job_id: "", max_retries: 3, total_steps: 5, base_delay_ms: 1000 }),
    // 65 UTF-8 bytes via multi-byte emoji (17 * 4 = 68 bytes, even though length is 17)
    JSON.stringify({ job_id: "🚀".repeat(17), max_retries: 3, total_steps: 5, base_delay_ms: 1000 }),
    JSON.stringify({ job_id: "a".repeat(65), max_retries: 3, total_steps: 5, base_delay_ms: 1000 }),
    JSON.stringify({ job_id: "wf", max_retries: -1, total_steps: 5, base_delay_ms: 1000 }),
    JSON.stringify({ job_id: "wf", max_retries: 11, total_steps: 5, base_delay_ms: 1000 }),
    JSON.stringify({ job_id: "wf", max_retries: 1.5, total_steps: 5, base_delay_ms: 1000 }),
    JSON.stringify({ job_id: "wf", max_retries: 3, total_steps: 0, base_delay_ms: 1000 }),
    JSON.stringify({ job_id: "wf", max_retries: 3, total_steps: 101, base_delay_ms: 1000 }),
    JSON.stringify({ job_id: "wf", max_retries: 3, total_steps: 2.5, base_delay_ms: 1000 }),
    JSON.stringify({ job_id: "wf", max_retries: 3, total_steps: 5, base_delay_ms: 99 }),
    JSON.stringify({ job_id: "wf", max_retries: 3, total_steps: 5, base_delay_ms: 60001 }),
    JSON.stringify({ job_id: "wf", max_retries: 3, total_steps: 5, base_delay_ms: 1000.5 }),
    JSON.stringify({ job_id: "wf", max_retries: 3, total_steps: 5 }),
    JSON.stringify({ job_id: 123, max_retries: 3, total_steps: 5, base_delay_ms: 1000 }),
  ];

  for (const raw of cases) {
    assert.equal(wf.parse_job_spec_json(raw).ok, false, `Expected failure for: ${raw}`);
  }
});

// Ticket 8: can_requeue & admin_resume_job
test("can_requeue reflects Ticket 8 spec", () => {
  assert.equal(wf.can_requeue("Retrying", false), true);
  assert.equal(wf.can_requeue("Retrying", true), true);
  assert.equal(wf.can_requeue("Failed", true), true);
  assert.equal(wf.can_requeue("Failed", false), false);
  assert.equal(wf.can_requeue("Pending", true), false);
  assert.equal(wf.can_requeue("Running", true), false);
  assert.equal(wf.can_requeue("Completed", true), false);
  assert.equal(wf.can_requeue("Cancelled", true), false);
});

test("admin_resume_job allows admin on Failed only", () => {
  assert.deepEqual(wf.admin_resume_job("Failed", true), { ok: true, value: "Pending" });
  assert.equal(wf.admin_resume_job("Failed", false).ok, false);
  assert.equal(wf.admin_resume_job("Completed", true).ok, false);
  assert.equal(wf.admin_resume_job("Cancelled", true).ok, false);
  assert.equal(wf.admin_resume_job("Pending", true).ok, false);
  assert.equal(wf.admin_resume_job("Running", true).ok, false);
  assert.equal(wf.admin_resume_job("Retrying", true).ok, false);
});

console.log(`All ${passed} unit tests passed.`);
