"use strict";
const $ = (id) => document.getElementById(id);
const text = (id, s) => ($(id).textContent = s);
const sample = ["Reserve", "Capture", "Ship", "Refund"].map((event, expected) => ({
  event,
  expected,
  amount: expected === 3 ? 70 : 0,
}));
let events = [],
  variant = "original";
function render({ states, proof }) {
  const current = states.at(-1);
  text("balance", "$" + (100 - current.refunded) + " unrefunded · " + current.phase);
  $("used").style.width = current.refunded + "%";
  $("history").replaceChildren();
  let outcome = "Choose an action to begin.";
  events.forEach(({ event, amount, expected }, i) => {
    const row = $("history").insertRow(),
      state = states[i + 1],
      prior = states[i];
    const rejected = state.revision === prior.revision;
    const label = event === "Refund" ? "Refund $" + amount : event;
    row.classList.toggle("bad", rejected);
    for (const val of [label, rejected ? "Rejected" : "Accepted", state.revision, "$" + state.refunded])
      row.insertCell().textContent = val;
    outcome = !rejected
      ? label + " accepted. Revision advanced to " + state.revision + "."
      : expected !== prior.revision
        ? "Stale request. Expected revision " + expected + ", current revision " + state.revision + "."
        : event === "Refund" && prior.phase === "Shipped"
          ? "Refund must be positive and fit within the $" + (100 - prior.refunded) + " remaining."
          : event + " is unavailable while the order is " + prior.phase + ".";
  });
  text("outcome", outcome);
  $("expected").value = current.revision;
  $("actions").hidden = events.length > 0 && current.phase === "Shipped";
  $("actions").style.display = $("actions").hidden ? "none" : "flex";
  for (const v of ["strict", "original"]) $(v).setAttribute("aria-pressed", String(v === variant));
  text("operator", variant === "strict" ? ">=" : ">");
  const box = $("proof"),
    bad = proof.status === "rejected";
  box.classList.toggle("bad", bad);
  const title = document.createElement("strong");
  title.textContent = bad
    ? "Rejected · " + proof.diagnostic
    : "Verified · " + proof.proved + " checks proved";
  box.replaceChildren(title);
  const body = document.createElement("p");
  body.textContent = bad
    ? "With $70 already refunded, $30 equals the remaining balance. This edit rejects it. The customer loses a valid refund."
    : "In the example, $30 is allowed and $31 is refused. The contract also requires valid refunds to succeed.";
  box.append(body);
  if (bad) {
    const details = document.createElement("details"),
      summary = document.createElement("summary"),
      code = document.createElement("code");
    summary.textContent = "Actual solver counterexample";
    code.textContent = Object.entries(proof.witness)
      .map(([k, v]) => k + " = " + v)
      .join("\n");
    details.append(summary, code);
    box.append(details);
  }
}
async function run(next, mode = variant) {
  const buttons = document.querySelectorAll("button");
  buttons.forEach((b) => (b.disabled = true));
  text("error", "");
  text("proof", "Checking the order contract…");
  try {
    const result = await studioRequest({ op: "order", total: 100, events: next, variant: mode });
    events = next;
    variant = mode;
    render(result);
  } catch (e) {
    text("error", e.message);
    text("proof", "No verification result for this request.");
  } finally {
    buttons.forEach((b) => (b.disabled = false));
    $("duplicate").disabled = !events.length;
  }
}
function submit(event) {
  run([
    ...events,
    {
      event,
      expected: $("expected").valueAsNumber,
      amount: event === "Refund" ? $("amount").valueAsNumber : 0,
    },
  ]);
}
for (const b of $("actions").children) b.onclick = () => submit(b.textContent);
$("refund").onclick = () => submit("Refund");
$("duplicate").onclick = () => run([...events, events.at(-1)]);
$("clear").onclick = () => run([]);
$("reset").onclick = () => {
  $("amount").value = 30;
  run(sample, "original");
};
for (const v of ["strict", "original"]) $(v).onclick = () => run(events, v);
run(sample);
