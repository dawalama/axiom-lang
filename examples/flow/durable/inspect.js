const $ = (id) => document.getElementById(id),
  { id, nodes, events, data, sample } = JSON.parse($("record").textContent);
const write = (id, text) => ($(id).textContent = text);
write("id", "Run / " + id.slice(0, 10));
write("data", JSON.stringify(data, null, 2));
if (sample) {
  $("proof").hidden = false;
  write("good", sample.original);
  write("bad", sample.changed);
  const m = sample.inputs;
  write(
    "witness",
    sample.diagnostic +
      " · Ticket " +
      m.ticket +
      " would be accepted during attempt " +
      m.s.attempt +
      " of " +
      m.limit +
      ". Only the current ticket can commit.",
  );
  write("model", JSON.stringify(m, null, 2));
}
const depth = new Map(),
  cols = [],
  pos = new Map(),
  buttons = new Map();
for (const n of nodes) {
  const x = Math.max(0, ...(n.after || []).map((p) => depth.get(p) + 1));
  depth.set(n.id, x);
  (cols[x] ??= []).push(n);
}
const height = Math.max(370, ...cols.map((c) => c.length * 136 + 48)),
  width = cols.length * 222;
$("map").style.cssText = "height:" + height + "px;width:" + width + "px";
$("edges").setAttribute("width", width);
$("edges").setAttribute("height", height);
let selected, index;
cols.forEach((col, i) =>
  col.forEach((n, j) => {
    const x = i * 222 + 28,
      y = height / 2 + (j - (col.length - 1) / 2) * 136 - 47;
    pos.set(n.id, [x, y + 47]);
    const b = document.createElement("button");
    b.className = "node";
    b.style.left = x + "px";
    b.style.top = y + "px";
    b.innerHTML = "<small></small><b></b><small></small>";
    b.firstChild.textContent = n.activity;
    b.children[1].textContent = n.id;
    b.onclick = () => {
      selected = n.id;
      inspect();
    };
    buttons.set(n.id, b);
    $("map").append(b);
  }),
);
const wires = [];
for (const n of nodes)
  for (const p of n.after || []) {
    const [x, y] = pos.get(p),
      [u, v] = pos.get(n.id),
      line = document.createElementNS("http://www.w3.org/2000/svg", "path");
    const by = y < height / 2 ? 22 : height - 22;
    line.setAttribute(
      "d",
      u - x < 230
        ? `M${x + 162} ${y} C${x + 202} ${y} ${u - 40} ${v} ${u} ${v}`
        : `M${x + 162} ${y} Q${x + 188} ${y} ${x + 188} ${by} H${u - 24} Q${u - 24} ${v} ${u} ${v}`,
    );
    line.setAttribute("fill", "none");
    line.setAttribute("stroke-width", 2);
    $("edges").append(line);
    wires.push([line, p, n.id]);
  }
const titles = {
  Claim: "Work claimed",
  Commit: "Result accepted",
  Signal: "Signal received",
  Retry: "Retry scheduled",
  Stop: "Attempts exhausted",
  Wait: "Late reply rejected",
  Cancelled: "Run cancelled",
};
const name = (e) => titles[e.decision] || "Run started";
const ticks = events.map((e, i) => {
  const b = document.createElement("button");
  b.innerHTML = "<small></small><div></div><small></small>";
  b.firstChild.textContent = "#" + i + "  +" + (e.at - events[0].at) + "s";
  b.children[1].textContent = e.decision || "Start";
  b.lastChild.textContent = e.node || "workflow";
  if (e.decision === "Wait") b.className = "warn";
  b.onclick = () => show(i);
  $("events").append(b);
  return b;
});
let state;
function inspect() {
  for (const [key, b] of buttons)
    b.setAttribute("aria-pressed", key === selected);
  write("detail", selected);
  write("state", JSON.stringify(state[selected], null, 2));
}
function show(i) {
  index = i;
  const e = events[i];
  state = Object.assign({}, ...events.slice(0, i + 1).map((e) => e.changes));
  selected = e.node || nodes[0].id;
  for (const [key, b] of buttons) {
    const s = state[key];
    b.dataset.s = s.status;
    b.lastChild.textContent =
      s.status + (s.attempt ? " · try " + s.attempt : "");
  }
  for (const [line, p, n] of wires)
    line.setAttribute(
      "stroke",
      state[p].status === "done" && state[n].status !== "skipped"
        ? "#65c39f"
        : "#44505f",
    );
  write("headline", name(e) + (e.node ? " · " + selected : ""));
  const s = state[selected];
  write(
    "reason",
    e.decision === "Wait"
      ? "Ticket " +
          e.ticket +
          " cannot commit. Attempt " +
          s.attempt +
          " is " +
          s.status +
          ". The recorded output stays unchanged."
      : e.decision === "Claim"
        ? "Attempt " +
          s.attempt +
          " has " +
          (s.deadline - e.at) +
          " seconds to return a result."
        : "At +" +
          (e.at - events[0].at) +
          " seconds · " +
          Object.values(state).filter((n) => n.status === "done").length +
          " of " +
          nodes.length +
          " nodes completed",
  );
  $("time").value = i;
  write("step", i + " / " + (events.length - 1));
  $("prev").disabled = !i;
  $("next").disabled = i === events.length - 1;
  ticks.forEach((b, j) => b.setAttribute("aria-pressed", i === j));
  $("events").scrollLeft = ticks[i].offsetLeft - $("events").clientWidth / 2;
  const [x, y] = pos.get(selected);
  $("canvas").scrollLeft = x + 80 - $("canvas").clientWidth / 2;
  $("canvas").scrollTop = y - $("canvas").clientHeight / 2;
  inspect();
}
$("time").max = events.length - 1;
$("time").oninput = (e) => show(Number(e.target.value));
$("prev").onclick = () => show(index - 1);
$("next").onclick = () => show(index + 1);
const rejected = events.findIndex((e) => e.decision === "Wait");
show(rejected < 0 ? events.length - 1 : rejected);
