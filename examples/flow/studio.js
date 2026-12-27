"use strict";
const $ = (id) => document.getElementById(id);
const put = (id, content) => {
  $(id).textContent = content;
};
const inputs = ["amount", "failures", "route", "confidence", "why"];
const icons = { start: "▶", suggest: "✦", route: "⑂", note: "≡", join: "⋈", action: "↗", end: "◎" };
let templates,
  name,
  nodes,
  state,
  selected,
  busy = false,
  mode;
const template = () => templates[name];
const policy = () => state?.policy || template().policy;
const data = () => ({
  amount: $("amount").valueAsNumber,
  failures: $("failures").valueAsNumber,
  advice: { route: $("route").value, confidence: $("confidence").valueAsNumber, reason: $("why").value },
});
function populate(input) {
  for (const key of ["amount", "failures"]) $(key).value = input[key];
  $("route").value = input.advice.route;
  $("confidence").value = input.advice.confidence;
  $("why").value = input.advice.reason;
}
const api = (op, args = {}) => studioRequest({ op, ...args });
async function historyList() {
  const list = await api("list");
  templates = list.templates;
  $("history").replaceChildren(new Option("Saved runs", ""));
  for (const item of list.recent) {
    $("history").add(
      new Option(
        templates[item.template].title + " · " + item.id.slice(0, 6) + " · " + item.status,
        item.id,
      ),
    );
  }
}
function show(key, saved = null, graph = null, input = null) {
  name = key;
  $("workflow").value = key;
  state = saved;
  nodes = saved?.nodes || graph || template().nodes;
  populate(saved?.input || input || template().input);
  selected = state?.events.at(-1)?.node || nodes[0].id;
  $("canvas").scrollLeft = 0;
  render();
}
function graph() {
  const root = $("graph");
  root.replaceChildren();
  const coords = new Map(),
    levels = [];
  for (const node of nodes) {
    const parents = (node.after || []).map((p) => coords.get(p.split(".")[0]));
    const depth = Math.max(-1, ...parents.map((p) => p.depth)) + 1;
    const col = (levels[depth] ||= []);
    coords.set(node.id, { depth, index: col.length });
    col.push(node);
  }
  const w = Math.max($("canvas").clientWidth, levels.length * 190 + 12);
  const h = Math.max(288, 138 * Math.max(...levels.map((col) => col.length)) + 40);
  root.style.width = w + "px";
  root.style.height = h + "px";
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  root.append(svg);
  for (const node of nodes) {
    const c = coords.get(node.id);
    c.x = ((c.depth + 0.5) * w) / levels.length;
    c.y = h / 2 + (c.index - (levels[c.depth].length - 1) / 2) * 138;
    const last = state?.steps[node.id];
    for (const ref of node.after || []) {
      const [id, port] = ref.split(".");
      const from = coords.get(id),
        old = state?.steps[id];
      const live = old?.status === "Done" && (!port || old.fast === (port === "fast"));
      const line = document.createElementNS(svg.namespaceURI, "path");
      const x = from.x + 76,
        y = from.y,
        end = c.x - 76,
        mid = (x + end) / 2;
      line.setAttribute(
        "d",
        "M" + x + " " + y + " C" + mid + " " + y + " " + mid + " " + c.y + " " + end + " " + c.y,
      );
      line.setAttribute("stroke", live ? "#138268" : "#aebfbc");
      line.setAttribute("stroke-width", live ? "2.6" : "1.6");
      if (old && !live) line.setAttribute("stroke-dasharray", "5 4");
      line.setAttribute("fill", "none");
      svg.append(line);
    }
    const btn = document.createElement("button");
    btn.className = "node";
    btn.dataset.kind = node.kind;
    btn.dataset.state = last?.status || "";
    btn.style.left = c.x + "px";
    btn.style.top = c.y + "px";
    btn.setAttribute("aria-pressed", selected === node.id);
    btn.title = node.label + " · " + (last?.status || "Pending");
    const top = document.createElement("div");
    top.className = "flex";
    const icon = document.createElement("i");
    icon.textContent = last?.status === "Done" ? "✓" : icons[node.kind];
    const type = document.createElement("span");
    type.className = "tag";
    type.textContent = last && last.status !== "Done" ? last.status : node.kind;
    const label = document.createElement("strong");
    label.textContent = node.label;
    top.append(icon, type);
    btn.append(top, label);
    btn.onclick = () => inspect(node.id);
    root.append(btn);
  }
}
function inspect(id, event) {
  selected = id;
  const node = nodes.find((n) => n.id === id);
  const entry = event || state?.steps[id];
  const detail = $("detail");
  const label = document.createElement("b"),
    desc = document.createElement("p");
  label.textContent = node.label + " · " + (entry?.status || "Pending");
  desc.textContent = entry
    ? entry.detail + " · event " + entry.revision + " · " + entry.remaining + " credits left"
    : node.after
      ? "Depends on " + node.after.join(", ")
      : "Receives the run inputs.";
  detail.replaceChildren(label, desc);
  if (node.kind === "action") {
    const text = document.createElement("p");
    text.textContent = "Fixed action · " + policy().actions[id];
    detail.append(text);
  }
  const buttons = document.querySelectorAll(".node");
  buttons.forEach((b, i) => b.setAttribute("aria-pressed", nodes[i].id === id));
  const b = document.querySelector(".node[aria-pressed=true]");
  const canvas = $("canvas");
  if (
    b.offsetLeft < canvas.scrollLeft + 82 ||
    b.offsetLeft > canvas.scrollLeft + canvas.clientWidth - 82
  )
    canvas.scrollLeft = b.offsetLeft - canvas.clientWidth / 2;
}
function render() {
  const status = state?.status || "Draft",
    waiting = status === "Waiting";
  const active = ["Ready", "Retry", "Draft"].includes(status);
  put("title", template().title);
  put("summary", template().summary);
  put("flag", status);
  $("flag").dataset.state = status;
  put(
    "progress",
    (state?.index || 0) + " / " + nodes.length + " nodes · " + (state?.revision || 0) + " events",
  );
  put("ref", state ? "Run " + state.id.slice(0, 8) : "Editable draft");
  for (const key of inputs) $(key).disabled = !!state || busy;
  for (const key of ["workflow", "history", "new", "edit", "agent"]) $(key).disabled = busy;
  put("edit", state ? "Compare edit" : "Edit graph");
  $("preview").hidden = !!state;
  $("preview").disabled = busy;
  $("export").disabled = !state || busy;
  $("replay").disabled = busy || !state?.events.length;
  for (const key of ["step", "run"]) {
    $(key).hidden = waiting;
    $(key).disabled = busy || !active;
  }
  for (const key of ["approve", "reject"]) {
    $(key).hidden = !waiting;
    $(key).disabled = busy;
  }
  $("cancel").hidden = !state || !(active || waiting);
  $("cancel").disabled = busy;
  put("run", status === "Draft" ? "▶ Run" : "▶ Continue");
  const last = state?.events.at(-1);
  put("headline", waiting ? "Approval required" : last ? last.node : "Ready to run");
  put("reason", last?.detail || "Step through the graph or run until a decision is needed.");
  if (waiting) put("approve", "Approve " + state.input.amount + " credits");
  const p = policy(),
    balance = state?.remaining ?? p.budget;
  put("budget", balance + " / " + p.budget + " credits");
  $("meter").firstElementChild.style.width = (balance / p.budget) * 100 + "%";
  put(
    "limits",
    "Automatic below " +
      p.review_at +
      " credits with a proceed suggestion at " +
      p.minimum +
      "% or higher. Up to " +
      p.attempts +
      " attempts per action.",
  );
  put("outbox", state?.outbox.map((o) => o.label + " · " + o.amount).join(" / ") || "No receipts yet.");
  graph();
  inspect(selected);
  const log = $("log");
  log.replaceChildren();
  if (!last)
    put(
      "log",
      "Select a node to inspect its dependencies. Each step saves its decision and remaining budget.",
    );
  for (const event of [...(state?.events || [])].reverse()) {
    const row = document.createElement("button");
    row.className = "row";
    const num = document.createElement("b"),
      body = document.createElement("span"),
      note = document.createElement("small"),
      badge = document.createElement("b");
    num.textContent = String(event.revision).padStart(2, "0");
    body.textContent = event.node + (event.attempt ? " · attempt " + event.attempt : "");
    note.textContent = event.detail;
    body.append(note);
    badge.textContent = event.status;
    row.append(num, body, badge);
    row.onclick = () => inspect(event.node, event);
    log.append(row);
  }
}
async function task(fn) {
  if (busy) return;
  busy = true;
  $("notice").hidden = true;
  try {
    if (nodes) render();
    await fn();
  } catch (err) {
    put("notice", err.message);
    $("notice").hidden = false;
  } finally {
    busy = false;
    if (nodes) render();
  }
}
async function execute(command, auto) {
  if (!state) state = await api("start", { template: name, input: data(), nodes });
  do {
    state = await api("step", { id: state.id, revision: state.revision, command });
    selected = state.events.at(-1).node;
    render();
    if (!auto || !["Ready", "Retry"].includes(state.status)) break;
    await new Promise((resolve) => setTimeout(resolve, 300));
  } while (true);
  await historyList();
}
for (const key of ["step", "run", "approve", "reject", "cancel"]) {
  $(key).onclick = () =>
    task(() => execute(["step", "run"].includes(key) ? "advance" : key, key === "run"));
}
$("workflow").onchange = () => show($("workflow").value);
$("new").onclick = () => show(name, null, nodes, data());
$("history").onchange = () =>
  task(async () => {
    const id = $("history").value;
    if (id) {
      const saved = await api("read", { id });
      show(saved.template, saved);
    }
    $("history").value = "";
  });
$("preview").onclick = () =>
  task(async () => {
    const result = await api("preview", { template: name, input: data(), nodes });
    openDialog("export");
    put("dialogTitle", "Dry run · " + result.status);
    put(
      "hint",
      "In memory only. No run saved. " +
        result.outbox.length +
        " simulated receipts. " +
        result.events.at(-1).detail,
    );
    $("json").value = JSON.stringify(result, null, 2);
  });
function openDialog(kind) {
  mode = kind;
  const edit = kind === "edit",
    agent = kind === "agent";
  const content = edit
    ? nodes
    : agent
      ? {
          task: "Suggest proceed or review. Never grant approval. Return only the three fields in output.",
          workflow: template().title,
          amount: data().amount,
          policy: policy(),
          output: {
            route: "proceed or review",
            confidence: "integer 0 through 100",
            reason: "one short sentence",
          },
        }
      : state;
  put("dialogTitle", edit ? "Edit dependencies" : agent ? "Model handoff" : "Run record");
  put(
    "hint",
    edit
      ? "Use earlier IDs in after. Route outputs use .fast and .manual. Keep the fixed action IDs. Saving creates a run at step zero."
      : agent
        ? "Copy the packet to a local model with your case context. Replace the text with its JSON suggestion in a draft."
        : "Includes the original inputs, policy, graph, trace and local receipts.",
  );
  const compare = edit && !!state;
  $("example").hidden = !compare || nodes.length >= 32 || !!state.steps[nodes.at(-1).id];
  if (compare) {
    put("dialogTitle", "Compare a graph edit");
    put(
      "hint",
      "Keep visited nodes unchanged. Both graphs replay in memory and simulate approval at every future pause. Nothing is saved.",
    );
  }
  $("json").value = JSON.stringify(content, null, 2);
  $("json").readOnly = kind === "export" || (agent && !!state);
  $("apply").hidden = $("json").readOnly;
  put("apply", compare ? "Compare" : edit ? "Validate and save" : "Import suggestion");
  put("problem", "");
  $("editor").showModal();
}
for (const kind of ["edit", "agent", "export"]) $(kind).onclick = () => openDialog(kind);
$("replay").onclick = () =>
  task(async () => {
    const result = await api("replay", { id: state.id });
    openDialog("export");
    put("dialogTitle", result.status === "matched" ? "Replay matched" : "Replay diverged");
    put(
      "hint",
      result.status === "matched"
        ? result.events +
            " events and " +
            result.receipts +
            " receipts matched in memory. No saved run changed."
        : "Check " + result.field + " at event " + result.revision + ".",
    );
    $("json").value = JSON.stringify(result, null, 2);
  });
$("close").onclick = () => $("editor").close();
$("copy").onclick = async () => {
  try {
    await navigator.clipboard.writeText($("json").value);
    put("problem", "Copied");
  } catch {
    $("json").select();
    put("problem", "Use your system copy shortcut.");
  }
};
$("json").oninput = () => put("problem", "");
$("example").onclick = () => {
  const proposal = structuredClone(nodes);
  const end = proposal.pop();
  let id = "summary";
  while (nodes.some((n) => n.id === id)) id += "_";
  proposal.push({ id, kind: "note", label: "Summarize actions", after: end.after });
  proposal.push({ ...end, after: [id] });
  $("json").value = JSON.stringify(proposal, null, 2);
  $("json").scrollTop = $("json").scrollHeight;
  put("problem", "Example loaded. Compare to check the extra step before the end.");
};
function comparison(result) {
  if (result.status === "compatible")
    return `Compatible for this scenario · ${result.events} events and ${result.receipts} receipts matched. Both simulations end at ${result.future.status}.`;
  if (result.field === "history")
    return `History changed · ${result.node} was already visited at event ${result.revision}.`;
  if (result.field === "decision") {
    const describe = (d) =>
      d
        ? `${d.action} · ${d.command} → ${d.status} (${d.remaining} credits left, approval ${d.approved ? "held" : "clear"})`
        : "no action";
    return `Decision changed from ${describe(result.before)} to ${describe(result.after)}.`;
  }
  return "Final status or receipts changed.";
}
$("apply").onclick = async () => {
  $("apply").disabled = true;
  try {
    const value = JSON.parse($("json").value);
    if (mode === "edit" && state) {
      const original = $("json").value;
      const result = await api("compare", { id: state.id, revision: state.revision, nodes: value });
      if (mode === "edit" && original === $("json").value) put("problem", comparison(result));
      return;
    }
    const draft = data();
    if (mode === "agent") draft.advice = value;
    const saved = await api("start", {
      template: name,
      input: draft,
      nodes: mode === "edit" ? value : nodes,
    });
    show(name, saved);
    $("editor").close();
    await historyList();
  } catch (err) {
    put("problem", err.message);
  } finally {
    $("apply").disabled = false;
  }
};
window.addEventListener("resize", () => {
  if (nodes) graph();
});
task(async () => {
  await historyList();
  for (const key of Object.keys(templates)) $("workflow").add(new Option(templates[key].title, key));
  show("invoice");
});
