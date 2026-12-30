"use strict";
const $ = (id) => document.getElementById(id);
const kinds = {
  csv: ["CSV input", "▤", [], {}],
  filter: [
    "Filter rows",
    "≡",
    ["csv", "filter", "summary"],
    { mode: "all", rules: [{ column: "", op: "eq", value: "" }] },
  ],
  summary: [
    "Group rows",
    "Σ",
    ["csv", "filter", "summary"],
    { groups: [""], metrics: ["Count"] },
  ],
  report: [
    "Build report",
    "▥",
    ["csv", "filter", "summary"],
    { title: "My report" },
  ],
  signal: ["Approval", "✓", ["report"], {}],
  publish: ["Export report", "↓", ["signal"], {}],
};
const labels = {
  title: "Report title",
};
let library,
  flow,
  selected,
  record,
  frame,
  dirty = false,
  busy = false,
  notice;
const graph = () => (record ? record.run.graph : flow.graph);
const node = (id) => graph().find((n) => n.id === id);
function el(tag, text, cls) {
  const e = document.createElement(tag);
  if (text != null) e.textContent = text;
  if (cls) e.className = cls;
  return e;
}
function button(text, fn, cls) {
  const b = el("button", text, cls);
  b.onclick = fn;
  return b;
}
function tell(message, error = false) {
  clearTimeout(notice);
  $("notice").hidden = false;
  $("notice").className = error ? "error" : "";
  $("notice").textContent = message;
  notice = setTimeout(() => ($("notice").hidden = true), error ? 6500 : 3000);
}
async function api(req) {
  const result = await fetch("/api", {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      "X-Flow": document.querySelector("meta[name=flow-token]").content,
    },
    body: JSON.stringify(req),
  });
  const json = await result.json();
  if (!result.ok) throw Error(json.error);
  return json;
}
let issues = new Map(),
  revision = 0,
  inspection,
  checkError = "";
function inspectDraft() {
  const current = ++revision;
  clearTimeout(inspection);
  issues.clear();
  checkError = "";
  showIssues();
  if (!flow.graph.length) return;
  inspection = setTimeout(async () => {
    if (record || current !== revision) return;
    try {
      const result = await api({ op: "inspect", flow });
      if (record || current !== revision) return;
      issues = new Map(Object.entries(result.issues));
    } catch (error) {
      if (record || current !== revision) return;
      checkError = error.message;
    }
    showIssues();
  }, 120);
}
function showIssues() {
  if (record) return;
  const summary = $("checks");
  if (summary) {
    summary.replaceChildren();
    if (checkError) summary.append(el("p", checkError, "danger"));
    const causes = [...issues].filter(([key, issue]) => issue.cause === key);
    if (causes.length) {
      const blocked = issues.size - causes.length;
      summary.append(
        el(
          "strong",
          causes.length +
            " to fix" +
            (blocked ? " · " + blocked + " blocked" : ""),
        ),
      );
      for (const [key, issue] of causes) {
        const b = button(key, () => select(key, true), "issue-link");
        b.append(el("small", issue.message));
        summary.append(b);
      }
    }
  }
  for (const b of $("nodes").children) {
    if (!b.dataset.id) continue;
    const issue = issues.get(b.dataset.id);
    b.removeAttribute("data-issue");
    b.removeAttribute("aria-description");
    if (issue) {
      b.dataset.issue = issue.cause === b.dataset.id ? "fix" : "blocked";
      b.setAttribute("aria-description", issue.message);
    }
  }
  const detail = $("step-check");
  if (!detail) return;
  detail.replaceChildren();
  const issue = issues.get(selected);
  if (!issue) return;
  const blocked = issue.cause !== selected;
  const target = blocked ? issue.cause : issue.source;
  detail.className = blocked ? "blocked" : "fix";
  detail.append(el("strong", issue.message));
  if (target)
    detail.append(
      button((blocked ? "Fix " : "Inspect columns · ") + target, () =>
        select(target, true),
      ),
    );
}

function edit() {
  inspectDraft();
  dirty = true;
  $("incoming").hidden = true;
  $("version").textContent = "Unsaved changes";
}
function openFlow(definition) {
  flow = structuredClone(definition);
  record = null;
  frame = null;
  selected = flow.graph[0]?.id;
  dirty = false;
  draw(true);
  inspectDraft();
}
function abandon() {
  return !busy && (!dirty || confirm("Discard unsaved changes?"));
}
async function choose(mode) {
  if (!abandon()) return;
  try {
    library = await api({ op: "list" });
  } catch (e) {
    tell(e.message, true);
    return;
  }
  $("ptitle").textContent = mode === "runs" ? "Recent runs" : "Workflows";
  $("items").replaceChildren();
  const items =
    mode === "runs"
      ? library.runs
      : [...library.flows, library.unit_example, library.example].filter(
          Boolean,
        );
  if (!items.length)
    $("items").append(el("p", "Run a workflow to see its history here."));
  for (const item of items) {
    const b = button(
      item.event ? item.name + " · " + item.event : item.name,
      () => {
        $("picker").close();
        if (mode === "runs") {
          send("open", { run: item.id });
        } else openFlow(item);
      },
      "entry",
    );
    b.append(
      el(
        "small",
        mode === "runs"
          ? "v" + item.version + " · " + item.id.slice(0, 8)
          : item.version
            ? "v" + item.version
            : "Example",
      ),
    );
    $("items").append(b);
  }
  $("picker").showModal();
}
function parents(n, ids) {
  if (n.activity === "publish") {
    const gate = node(ids[0]);
    n.after = gate ? [...gate.after, gate.id] : [];
    if (gate) n.when = [gate.id, "approve"];
    else delete n.when;
  } else n.after = ids;
  if (n.activity === "signal")
    for (const child of graph())
      if (child.when?.[0] === n.id) parents(child, [n.id]);
}
function add(activity) {
  const k = kinds[activity];
  let i = 1;
  while (node(activity + i)) i++;
  const n = { id: activity + i, activity };
  if (Object.keys(k[3]).length) n.payload = structuredClone(k[3]);
  if (activity === "signal") n.choices = ["approve", "deny"];
  const prev = flow.graph.filter((v) => k[2].includes(v.activity));
  const best = prev.find((v) => v.id === selected) || prev.at(-1);
  parents(n, best ? [best.id] : []);
  flow.graph.push(n);
  selected = n.id;
  edit();
  draw(true);
}
function remove(n) {
  flow.graph = flow.graph.filter((v) => v !== n);
  for (const v of flow.graph)
    if (v.after?.includes(n.id)) {
      if (v.activity === "publish") parents(v, []);
      else
        parents(
          v,
          v.after.filter((id) => id !== n.id),
        );
    }
  selected = flow.graph.at(-1)?.id;
  edit();
  draw(true);
}
function icon(kind) {
  return el("span", kinds[kind][1], "icon " + kind);
}
function select(id, scroll = false) {
  if (!node(id)) return;
  selected = id;
  map(scroll);
  panel();
}
// Reconstruct only metadata. A completed node's output is immutable.
function inspect(index) {
  const events = record.events.slice(0, index + 1);
  const nodes = Object.assign({}, ...events.map((e) => e.changes));
  frame = { index, events, nodes };
  selected = events.at(-1).node || graph()[0].id;
  draw(true);
  $("tools")
    .querySelector('[aria-current="step"]')
    .scrollIntoView({ block: "nearest", inline: "nearest" });
}
function stateOf(id) {
  return frame ? frame.nodes[id] : record?.run.nodes[id];
}
function map(scroll) {
  $("nodes").replaceChildren();
  $("lines").replaceChildren();
  const pos = new Map(),
    levels = [];
  for (const n of graph()) {
    const level = Math.max(
      0,
      ...(n.after || []).map((p) => pos.get(p).level + 1),
    );
    pos.set(n.id, { level });
    (levels[level] ??= []).push(n);
  }
  const width = Math.max(300, ...levels.map((l) => l.length * 252 + 30)),
    height = levels.length * 104 + 36;
  $("map").style.cssText = "width:" + width + "px;height:" + height + "px";
  $("lines").setAttribute("width", width);
  $("lines").setAttribute("height", height);
  if (!levels.length)
    $("nodes").append(el("p", "Add a CSV input to start your workflow."));
  for (const [level, row] of levels.entries())
    for (const [i, n] of row.entries()) {
      const x = width / 2 + (i - (row.length - 1) / 2) * 252,
        y = level * 104 + 54;
      Object.assign(pos.get(n.id), { x, y });
      const b = button("", () => select(n.id), "node " + n.activity + "node");
      b.setAttribute("aria-pressed", selected === n.id);
      b.dataset.id = n.id;
      b.style.left = x - 109 + "px";
      b.style.top = y - 34 + "px";
      const state = stateOf(n.id);
      b.dataset.state = state?.status || "";
      const info = el("div");
      info.append(
        el(
          "b",
          n.destination === "reports" ? "Deliver JSON" : kinds[n.activity][0],
        ),
        el("small", state ? n.id + " · " + state.status : describeStep(n)),
      );
      b.title = n.id + " · " + describeStep(n);
      b.append(icon(n.activity), info);
      $("nodes").append(b);
      for (const p of n.after || []) {
        const a = pos.get(p),
          top = a.y + 34,
          bottom = y - 34;
        const line = document.createElementNS(
          "http://www.w3.org/2000/svg",
          "path",
        );
        const side = width - 10;
        const d =
          level === a.level + 1
            ? "M" +
              a.x +
              " " +
              top +
              " C" +
              a.x +
              " " +
              (top + 20) +
              " " +
              x +
              " " +
              (bottom - 20) +
              " " +
              x +
              " " +
              bottom
            : "M" +
              a.x +
              " " +
              top +
              " v10 H" +
              side +
              " V" +
              (bottom - 10) +
              " H" +
              x +
              " V" +
              bottom;
        line.setAttribute("d", d);
        line.setAttribute(
          "stroke",
          stateOf(p)?.status === "done" ? "#22886f" : "#97aaaf",
        );
        line.setAttribute("stroke-width", 1.8);
        line.setAttribute("fill", "none");
        line.setAttribute("stroke-linejoin", "round");
        $("lines").append(line);
      }
    }
  showIssues();
  const focus = pos.get(selected);
  if (scroll && focus) {
    const c = $("canvas");
    c.scrollTop = focus.y - c.clientHeight / 2;
    c.scrollLeft = focus.x - c.clientWidth / 2;
  }
}
function columnTitle(table, key) {
  return Object.hasOwn(table.units || {}, key)
    ? key + " [" + table.units[key] + "]"
    : key;
}
function table(value) {
  const box = el("div", null, "table"),
    t = el("table"),
    h = t.createTHead().insertRow();
  value.columns.forEach((c) => h.append(el("th", columnTitle(value, c))));
  const body = t.createTBody();
  for (const row of value.rows) {
    const tr = body.insertRow();
    row.forEach((c) => tr.append(el("td", c)));
  }
  box.append(t);
  return box;
}
function output(box, out) {
  if (out?.columns) {
    box.append(el("h3", out.rows.length + " rows"), table(out));
  } else if (out?.sections) {
    box.append(el("h2", out.title));
    for (const section of out.sections)
      box.append(el("h3", section.name), table(section));
  } else if (out !== undefined)
    box.append(el("pre", JSON.stringify(out, null, 2)));
}
function download(report) {
  const doc = document.implementation.createHTMLDocument(report.title);
  doc.head.append(el("meta"));
  doc.head.lastChild.setAttribute("charset", "utf-8");
  doc.head.append(
    el(
      "style",
      "body{font:16px system-ui;max-width:800px;margin:5% auto;padding:24px}table{width:100%;border-collapse:collapse}td,th{padding:10px;border-bottom:1px solid #ccc;text-align:left}th{background:#def3ec}",
    ),
  );
  output(doc.body, report);
  const a = el("a");
  a.href = URL.createObjectURL(
    new Blob(["<!doctype html>", doc.documentElement.outerHTML], {
      type: "text/html",
    }),
  );
  a.download = "report.html";
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}
function eventName(e) {
  if (e.op === "signal")
    return record.run.nodes[e.node].output === "approve"
      ? "Approved"
      : "Denied";
  return (
    {
      Claim: "Started",
      Commit: "Completed",
      Retry: "Retry scheduled",
      Stop: "Attempts exhausted",
      Wait: "Late reply ignored",
      Cancelled: "Cancelled",
    }[e.decision] ||
    e.decision ||
    "Run started"
  );
}
function traceHeader(box) {
  const e = frame.events.at(-1);
  const controls = el("div", null, "actions");
  for (const [step, label] of [
    [-1, "Previous"],
    [1, "Next"],
  ]) {
    const index = frame.index + step;
    const b = button(label, () => inspect(index));
    b.disabled = !record.events[index];
    controls.append(b);
  }
  box.append(
    el("div", "History · read only", "eyebrow"),
    el("h2", eventName(e)),
    el(
      "p",
      (e.node || "Workflow") + " · " + new Date(e.at * 1000).toLocaleString(),
    ),
    controls,
    el("hr"),
  );
}
function deliverySettings(box, n) {
  const option = el("label", null, "option"),
    check = el("input");
  check.type = "checkbox";
  check.id = "deliver";
  check.checked = n.destination === "reports";
  check.disabled = !library.folder;
  check.onchange = () => {
    if (check.checked) n.destination = "reports";
    else delete n.destination;
    edit();
    map(false);
    panel();
  };
  option.append(
    check,
    document.createTextNode("Send JSON to the reports folder"),
  );
  box.append(el("h3", "After approval"), option);
  if (check.checked)
    box.append(
      el(
        "p",
        "A local process can collect one file per run and export step. Keep the file here for safe retries.",
      ),
      el("p", library.folder, "event-id"),
    );
}
function panel() {
  const box = $("panel");
  box.replaceChildren();
  const n = node(selected);
  document
    .querySelector("main")
    .classList.toggle(
      "configuring",
      !!n && !record && ["filter", "summary"].includes(n.activity),
    );
  if (!n) {
    box.append(
      el("h2", "Build a workflow"),
      el("p", "Start with CSV input. Add steps and select their inputs here."),
    );
    return;
  }
  if (frame) traceHeader(box);
  const [name, , accepts, defaults] = kinds[n.activity];
  box.append(
    el("div", record ? "Run details" : "Step settings", "eyebrow"),
    el("h2", name),
    el("p", n.id),
  );
  if (!record) {
    const detail = el("div");
    detail.id = "step-check";
    detail.setAttribute("role", "status");
    box.append(detail);
    showIssues();
  }
  if (record) {
    const s = stateOf(n.id);
    const value =
      s.status === "done" ? record.run.nodes[n.id].output : undefined;
    const attempts = s.attempt
      ? " · " + s.attempt + (s.attempt === 1 ? " attempt" : " attempts")
      : "";
    box.append(el("p", s.status + attempts));
    if (["blocked", "skipped"].includes(s.status) && n.after?.length) {
      box.append(el("h3", "Inputs at this step"));
      for (const id of n.after) {
        const input = stateOf(id);
        const decision =
          node(id).activity === "signal" && input.status === "done"
            ? record.run.nodes[id].output
            : input.status;
        box.append(
          button(
            id + " · " + decision,
            () => select(id, true),
            "entry dependency",
          ),
        );
      }
    }
    if (!frame && record.eligibility[n.id]) {
      const action = record.eligibility[n.id];
      const when = new Date(s.deadline * 1000).toLocaleTimeString();
      const note =
        action === "Wait"
          ? "Resume at " + when + " or later."
          : action === "Stop"
            ? "No attempts remain. Resume to close this run."
            : "Resume to process available work.";
      box.append(el("p", note, "event-id"));
    }
    if (s.status === "waiting") {
      if (!frame && record.run.status !== "open") {
        box.append(el("p", "This run is closed. Approval is unavailable."));
        return;
      }
      output(box, record.run.nodes[n.after[0]].output);
      const targets = graph().filter(
        (v) => v.when?.[0] === n.id && v.destination === "reports",
      );
      if (targets.length)
        box.append(
          el("h3", "This approval delivers JSON"),
          el(
            "p",
            targets.map((t) => t.id).join(", ") + " → " + library.folder,
            "event-id",
          ),
        );
      if (frame) return;
      const actions = el("div", null, "actions");
      for (const v of ["approve", "deny"])
        actions.append(
          button(
            v === "approve" ? "Approve" : "Deny",
            () =>
              send("signal", {
                node: n.id,
                value: v,
                seq: record.events.length - 1,
              }),
            v === "approve" ? "primary" : "danger",
          ),
        );
      box.append(actions);
    } else if (value?.artifact) {
      if (value.receipt) {
        const r = value.receipt;
        const details = el("details");
        details.append(
          el("summary", "Delivery receipt"),
          el("p", "Key · " + r.key, "event-id"),
          el("p", "SHA-256 · " + r.sha256, "event-id"),
        );
        box.append(
          el("h3", r.reused ? "Existing delivery confirmed" : "JSON delivered"),
          el("p", r.path, "event-id"),
          details,
          el("hr"),
        );
      }
      box.append(
        button(
          "Download HTML report",
          () => download(value.artifact),
          "primary",
        ),
      );
      output(box, value.artifact);
    } else output(box, value);
    const failure = (frame?.events || record.events)
      .filter((e) => e.node === n.id && e.op === "fail" && e.error)
      .at(-1);
    if (failure)
      box.append(
        el(
          "p",
          "Last failure: " + failure.error,
          s.status === "done" ? "hint" : "danger",
        ),
      );
    if (
      n.destination === "reports" &&
      s.attempt > 0 &&
      s.status !== "done" &&
      !frame
    )
      box.append(
        el(
          "p",
          "Check for an existing file before starting another run. A new run creates a different delivery key.",
        ),
        el(
          "p",
          library.folder + "/" + record.run.id + "-" + n.id + ".json",
          "event-id",
        ),
      );
    return;
  }
  if (n.activity === "csv") {
    const upload = el("input");
    upload.type = "file";
    upload.accept = ".csv,text/csv";
    const area = el("textarea");
    area.value = flow.csv;
    area.setAttribute("aria-label", "CSV data");
    area.oninput = () => {
      flow.csv = area.value;
      refreshUnits();
      edit();
    };
    upload.onchange = async () => {
      const f = upload.files[0];
      if (!f) return;
      if (f.size > 100000) return tell("CSV must fit in 100 KB", true);
      const data = await f.text();
      if (area.isConnected && upload.files[0] === f && !busy) {
        area.value = data;
        area.oninput();
      }
    };
    box.append(
      el(
        "p",
        "All CSV inputs read this workflow’s local dataset. Up to 1,000 rows.",
      ),
      upload,
      el(
        "p",
        !flow.version || dirty
          ? "Save the workflow to run it on incoming files without replacing this dataset."
          : "Choose Run with CSV above to use a file just once or get a local script command.",
      ),
      el("h3", "CSV data"),
      area,
    );
    const refreshUnits = unitEditor(box, n);
  } else {
    const candidates = flow.graph
      .slice(0, flow.graph.indexOf(n))
      .filter((v) => accepts.includes(v.activity));
    if (n.activity === "filter" || n.activity === "summary") {
      tableEditor(box, n, candidates);
    } else {
      box.append(el("h3", "Connect inputs"));
      if (!candidates.length)
        box.append(el("p", "Add a compatible step earlier in the workflow."));
      for (const input of candidates) {
        const label = el("label", null, "option"),
          choice = el("input");
        choice.type = n.activity === "report" ? "checkbox" : "radio";
        choice.name = "parents";
        choice.checked = n.after.includes(input.id);
        choice.onchange = () => {
          const ids =
            choice.type === "radio"
              ? [input.id]
              : choice.checked
                ? [...n.after, input.id]
                : n.after.filter((v) => v !== input.id);
          parents(n, ids);
          edit();
          map(false);
        };
        label.append(choice, document.createTextNode(input.id));
        box.append(label);
      }
      for (const k of Object.keys(defaults)) {
        const l = el("label", labels[k]),
          f = el("input");
        f.value = n.payload[k];
        f.oninput = () => {
          n.payload[k] = f.value;
          edit();
        };
        l.append(f);
        box.append(l);
      }
    }
    if (n.activity === "signal")
      box.append(
        el(
          "p",
          "This run waits for a person to approve or deny the connected report.",
        ),
      );
    if (n.activity === "signal" && flow.version)
      box.append(
        button(
          "Check past approvals",
          () => compareImpact(n.id, true),
          "compare",
        ),
      );
    if (n.activity === "publish") deliverySettings(box, n);
    if (n.activity === "publish")
      box.append(
        el(
          "p",
          "Only the report connected to the approval can be exported. Denial skips this step.",
        ),
      );
  }
  box.append(
    el("hr"),
    button("Remove step", () => remove(n), "danger"),
  );
}
function draw(scroll) {
  const tools = $("tools");
  tools.replaceChildren();
  const active = !frame && record?.run.status === "open";
  $("latest").hidden = !frame;
  $("back").hidden = !record || !!frame;
  for (const k of ["save", "run"]) $(k).hidden = !!record;
  $("incoming").hidden = !!record || dirty || !flow?.version;

  $("cancel").hidden = $("resume").hidden = !active;
  $("name").disabled = !!record;
  $("name").value = record?.run.data.workspace.name || flow.name;
  $("version").textContent = record
    ? "v" +
      record.run.data.workspace.version +
      " · Run " +
      record.run.id.slice(0, 8) +
      " · " +
      (frame ? "Event " + frame.index : record.run.status)
    : dirty
      ? "Unsaved changes"
      : flow.version
        ? "Version " + flow.version
        : "Draft";
  tools.append(el("div", record ? "Run history" : "Add a step", "eyebrow"));
  if (record) {
    if (record.run.data.event)
      tools.append(el("div", "Event · " + record.run.data.event, "event-id"));
    record.events.forEach((e, i) => {
      const b = button(
        "#" + i + "  " + eventName(e),
        () => inspect(i),
        "event",
      );
      if (frame?.index === i) b.setAttribute("aria-current", "step");
      b.append(
        el(
          "small",
          (e.node || "Workflow") +
            " · " +
            new Date(e.at * 1000).toLocaleTimeString(),
        ),
      );
      tools.append(b);
    });
  } else {
    for (const [type, k] of Object.entries(kinds)) {
      const b = button("", () => add(type), "tool");
      b.append(icon(type), document.createTextNode(k[0]));
      tools.append(b);
    }
    const checks = el("section");
    checks.id = "checks";
    checks.setAttribute("aria-live", "polite");
    tools.append(checks);
    tools.append(
      el("hr"),
      el(
        "p",
        "Select a step to configure it. New steps connect to the selected compatible input.",
      ),
    );
  }
  map(scroll);
  panel();
}
async function send(op, extra = {}) {
  if (busy) return;
  busy = true;
  document.querySelector("main").inert = true;
  $("name").disabled = true;
  try {
    const response = await api({
      op,
      run: record?.run.id,
      flow: op === "save" || op === "run" ? flow : undefined,
      ...extra,
    });
    if (op === "save") {
      flow = response.flow;
      dirty = false;
      draw();
      tell("Workflow saved");
      return;
    }
    if (op === "submit") $("intake").close();
    record = response;
    frame = null;
    dirty = false;
    const r = record.run;
    const target =
      graph().find((n) => r.nodes[n.id].status === "waiting") ||
      graph().find((n) =>
        ["failed", "ready", "running"].includes(r.nodes[n.id].status),
      ) ||
      graph().find((n) => r.nodes[n.id].output?.artifact) ||
      graph()
        .filter((n) => r.nodes[n.id].status === "done")
        .at(-1);
    selected = target?.id;
    draw(true);
    if (record.message) tell(record.message, !record.duplicate);
  } catch (e) {
    if (op === "submit") $("problem").textContent = e.message;
    else tell(e.message, true);
  } finally {
    busy = false;
    document.querySelector("main").inert = false;
    $("name").disabled = !!record;
  }
}
$("incoming").onclick = () => {
  if (busy || dirty || record || !flow?.version) return;
  $("submission").reset();
  $("origin").textContent =
    flow.name +
    " · v" +
    flow.version +
    " — This file applies to one run. Your saved data stays unchanged.";
  $("eventId").value = crypto.randomUUID();
  $("problem").textContent = "";
  $("command").textContent = /^[a-f0-9]{32}$/.test(flow.id)
    ? `python3 -B flow/submit.py ${flow.id} ${flow.version} batch-001 flow/invoices.csv`
    : "Save a new workflow to get a command.";
  $("intake").showModal();
};
$("dismiss").onclick = () => $("intake").close();
$("intake").oncancel = (e) => {
  if ($("submitEvent").disabled) e.preventDefault();
};
$("submission").onsubmit = async (e) => {
  e.preventDefault();
  const file = $("dataset").files[0],
    event = $("eventId").value;
  if (!file.size || file.size > 100000) {
    $("problem").textContent = "Choose a nonempty CSV up to 100 KB.";
    return;
  }
  $("submitEvent").disabled = $("dismiss").disabled = true;
  try {
    const csv = new TextDecoder("utf-8", { fatal: true }).decode(
      await file.arrayBuffer(),
    );
    await send("submit", { id: flow.id, version: flow.version, csv, event });
  } catch {
    $("problem").textContent = "Choose a readable UTF-8 file.";
  } finally {
    $("submitEvent").disabled = $("dismiss").disabled = false;
  }
};
$("library").onclick = () => choose("flows");
$("history").onclick = () => choose("runs");
$("close").onclick = () => $("picker").close();
$("fresh").onclick = () => {
  if (abandon()) openFlow({ name: "Untitled workflow", csv: "", graph: [] });
};
$("name").oninput = (e) => {
  flow.name = e.target.value;
  edit();
};
$("save").onclick = () => send("save");
$("run").onclick = () => send("run");
$("latest").onclick = () => send("open");
$("resume").onclick = () => send("resume");
$("cancel").onclick = () => send("cancel");
$("back").onclick = async () => {
  if (busy) return;
  try {
    library = await api({ op: "list" });
    openFlow(library.flows.find((f) => f.id === record.run.data.workspace.id));
  } catch (e) {
    tell(e.message, true);
  }
};
window.onbeforeunload = (e) => {
  if (dirty) {
    e.preventDefault();
    e.returnValue = "";
  }
};
api({ op: "list" })
  .then((l) => {
    library = l;
    openFlow(l.flows[0] || l.example);
  })
  .catch((e) => tell(e.message, true));
