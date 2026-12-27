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
  const unsafe = path.events.some((e) => e.status === "Done" && e.after);
  const scenario = report.mode === "bug" || report.mode === "weakened";
  show("title", scenario ? "Simulated approval leak" : "Verified release rules");
  show(
    "scenario",
    scenario
      ? "The altered rule keeps a grant after completion."
      : "An approval can survive a retry at the same step.",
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
  const { proof, mode, replay } = result;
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
          ? "Production waits again"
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
        ? proof.proved +
          " local proofs passed · " +
          proof.downstream.failed +
          " release obligations failed"
        : "Replay matched " + replay.events + " events · " + replay.receipts + " staging receipt",
  );
  if (bug || weak) $("evidence").append(" · Replay diverged at event " + replay.revision);
  $("paths").replaceChildren(
    ...["pause", ...Object.keys(result.paths)].map((k) => new Option(choices[k], k)),
  );
  show("diagnostics", JSON.stringify({ proof, replay }, null, 2));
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
