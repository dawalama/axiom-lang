"use strict";
const $ = (id) => document.getElementById(id);
const show = (id, value) => ($(id).textContent = value);
const choices = {
  pause: "Approve staging only",
  approve: "Approve whenever asked",
  "reject-stage": "Reject staging",
  "reject-ship": "Reject production",
  cancel: "Cancel during retry",
};
let report;
function trace() {
  const choice = $("paths").value;
  const path = choice === "pause" ? report.trace : report.paths[choice];
  const replay = choice === "pause" ? report.replay : path.replay;
  show("diagnostics", JSON.stringify({ proof: report.proof, replay }, null, 2));
  show(
    "replay",
    replay.status === "matched"
      ? `Replay matched all ${replay.events} events in this run.`
      : `First different event · ${replay.revision}. Production attempts work where the installed rule waits for approval.`,
  );
  const unsafe = path.events.some((e) => e.status === "Done" && e.after);
  const scenario = report.mode === "bug" || report.mode === "weakened";
  show("title", unsafe ? "Production used staging approval" : "Simulated release");
  show(
    "scenario",
    unsafe
      ? "At event 7, staging finishes but keeps its approval. Watch what production does next."
      : scenario
        ? "This run stops before staging completes, so it never reaches the bug."
        : "Each action costs 40 credits. A retry keeps approval only for that same action.",
  );
  $("events").replaceChildren();
  for (const e of path.events) {
    const card = document.createElement("div");
    const leak = (e.status === "Done" && e.after) || (e.node === "ship" && unsafe && e.before);
    card.className = "event" + (leak ? " leak" : e.status === "Waiting" ? " wait" : "");
    const status =
      {
        Waiting: "Needs approval",
        Retry: "Attempt failed",
        Done: "Recorded",
        Rejected: "Rejected",
        Cancelled: "Cancelled",
      }[e.status] || e.status;
    const grant = e.after
      ? leak
        ? "Grant leaked"
        : "Grant retained"
      : e.before
        ? "Grant cleared"
        : "No grant";
    for (const [tag, value] of [
      ["small", e.revision + " · " + (e.node === "stage" ? "STAGING" : "PRODUCTION")],
      ["strong", status],
      ["span", grant],
      ["span", e.remaining + " credits left"],
    ]) {
      const el = document.createElement(tag);
      el.textContent = value;
      card.append(el);
    }
    $("events").append(card);
  }
  show(
    "balance",
    path.status +
      " · " +
      path.receipts.length +
      " of 2 actions recorded · " +
      path.balance +
      " credits remaining",
  );
  show(
    "note",
    unsafe
      ? "Production ran without a separate approval."
      : path.status === "Waiting"
        ? "Staging succeeded. Production is waiting for its own approval."
        : path.status === "Done"
          ? "Both actions received separate approvals."
          : "The run stopped before production.",
  );
}
function display(result) {
  report = result;
  const { proof, mode } = result;
  const bug = mode === "bug",
    weak = mode === "weakened";
  show("rule", "ensures (result.approved == (" + proof.rule + "))");
  show("body", "approved: " + proof.body);
  $("rule").classList.toggle("changed", weak);
  $("body").classList.toggle("changed", bug || weak);
  $("badge").classList.toggle("bad", bug || weak);
  show(
    "badge",
    bug
      ? "AX-PROOF-001 · REJECTED"
      : weak
        ? "AX-COMPAT-005 · RULE CHANGED"
        : "VERIFIED · " + proof.downstream.proved + " OBLIGATIONS",
  );
  show(
    "summary",
    bug
      ? "Approval escapes staging"
      : weak
        ? "The code passes its weaker rule"
        : mode === "restored"
          ? "The retry-only rule is restored"
          : "Approval ends at completion",
  );
  show(
    "why",
    bug
      ? "The solver found a completed action with an active grant. The implementation carries it to the next step, violating the retry-only rule."
      : weak
        ? "The original contract forbids this outcome. The independent release proof also fails because the next action can inherit approval."
        : "A retry keeps its grant. Finishing staging advances the cursor and resets approval and attempts.",
  );
  show(
    "evidence",
    bug
      ? `granted = ${proof.witness.granted} · event = ${proof.witness.event.split("::")[1]} · returned approval = ${proof.witness["Cursor.approved"]}`
      : weak
        ? proof.proved + " local proofs passed · " + proof.downstream.failed + " release obligations failed"
        : "Approval can only persist at the node that received it.",
  );
  const previous = $("paths").value;
  $("paths").replaceChildren(
    ...["pause", ...Object.keys(result.paths)].map((k) => new Option(choices[k], k)),
  );
  if (Object.hasOwn(result.paths, previous)) $("paths").value = previous;
  trace();
}
async function check(mode) {
  $("results").hidden = true;
  show("message", "Checking a temporary copy with axiomc…");
  const buttons = document.querySelectorAll("[data-mode]");
  for (const button of buttons) {
    button.disabled = true;
    button.setAttribute("aria-pressed", String(button.dataset.mode === mode));
  }
  try {
    display(await studioRequest({ op: "verify", mode }));
    $("results").hidden = false;
    show("message", "");
  } catch (e) {
    show("message", e.message);
  } finally {
    for (const button of buttons) button.disabled = false;
  }
}
$("paths").onchange = trace;
for (const button of document.querySelectorAll("[data-mode]"))
  button.onclick = () => check(button.dataset.mode);
check("original");
