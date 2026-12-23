(() => {
  const el = id => document.getElementById(id);
  const names = ["", "A", "B"];
  const verbs = ["claim", "finish", "timeout"];
  // Same order as the graph generator. All business logic lives in job.ax.
  const next = (state, event, worker, ticket) =>
    dispatchStates[state][3][event * 8 + (worker - 1) * 4 + ticket];
  let state, step;
  let expired;

  const history = [];
  function describe(index) {
    const [owner, attempt, done] = dispatchStates[index];
    if (done) return "Done · #" + attempt;
    if (owner) return names[owner] + " · #" + attempt;
    return attempt === 3 ? "Exhausted" : "Ready · " + attempt + "/3 used";
  }

  function inspect(index) {
    const [before, event, worker, ticket, after] = history[index];
    const [owner, attempt, done] = dispatchStates[before];
    for (const [i, item] of Array.from(el("history").children).entries()) {
      item.setAttribute("aria-pressed", String(i === index));
    }
    el("before").textContent = describe(before);
    el("after").textContent = describe(after);
    el("after").classList.toggle("active", before !== after);
    el("decision").textContent = before === after ? "Ignored" : "Accepted";
    let reason;
    if (before !== after) {
      reason = event === 0 ? "The worker receives a new ticket."
        : event === 1 ? "Both the worker and ticket match. The job is complete."
        : "The current lease expires. The attempt still counts.";
    } else if (done) reason = "A finished job cannot change.";
    else if (event === 0) reason = ticket !== 0 ? "Claims require ticket 0."
      : owner ? "Another claim cannot replace a live lease." : "All three attempts are used.";
    else if (!owner) reason = "No worker has a live lease.";
    else reason = "Expected " + names[owner] + " with ticket " + attempt +
      ". Received " + names[worker] + " with ticket " + ticket + ".";
    el("reason").textContent = reason;

    const form = el("alternate");
    const controls = Array.from(form.querySelectorAll("select"));
    const values = [owner || worker, owner ? 1 : 0, owner ? attempt : 0];
    controls.forEach((control, i) => { control.value = values[i]; });
    form.onchange = () => {
      const [w, e, t] = controls.map(c => +c.value);
      const alternate = next(before, e, w, t);
      el("alternative").textContent = (alternate === before ? "Ignored" : "Accepted") +
        " → " + describe(alternate);
    };
    form.onchange();
  }

  function renderHistory(source) {
    el("alternate").parentElement.hidden = false;
    el("source").textContent = source + " · " + history.length + (history.length === 1 ? " message" : " messages");
    if (source !== "Local run") el("import-status").textContent = "";
    el("history").replaceChildren(...history.map(([, e, w, t, after], i) => {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = (i + 1) + "   " + names[w] + " / " + verbs[e] + " #" + t;
      const label = document.createElement("span");
      label.textContent = describe(after);
      button.append(label);
      button.onclick = () => inspect(i);
      return button;
    }));
    inspect(history.length - 1);
    el("history").scrollTop = el("history").scrollHeight;
  }

  for (const label of el("message").querySelectorAll("label")) {
    const copy = label.cloneNode(true);
    copy.querySelector("select").removeAttribute("id");
    el("alternate").append(copy);
  }

  el("upload").onchange = async e => {
    const file = e.target.files[0];
    if (!file) return;
    const status = el("import-status");
    try {
      if (file.size > 32768) throw Error("Select a trace under 32 KB.");
      const [header, ...lines] = (await file.text()).trim().split(/\r?\n/);
      if (header !== "dispatch-v1" || !lines.length || lines.length > 256)
        throw Error("Expected a dispatch-v1 trace with 1–256 messages.");
      let from = 0;
      const rows = lines.map((line, i) => {
        const match = /^(claim|finish|timeout) ([12]) ([0-3]) ([0-2]) ([0-3]) (true|false)$/.exec(line);
        if (!match) throw Error("Invalid message at step " + (i + 1));
        const [, verb, worker, ticket, owner, attempt, done] = match;
        const event = verbs.indexOf(verb);
        const to = next(from, event, +worker, +ticket);
        const [w, t, d] = dispatchStates[to];
        if (w !== +owner || t !== +attempt || String(d) !== done)
          throw Error("State differs at step " + (i + 1) + ". Expected " + describe(to) + ".");
        const row = [from, event, +worker, +ticket, to];
        from = to;
        return row;
      });
      history.splice(0, history.length, ...rows);
      state = from;
      step = 2;
      expired.clear();
      renderHistory("Local run");
      show("Local run loaded. Reset to replay the demo.");
      status.textContent = "All recorded states match. Inspect a step above.";
    } catch (error) {
      status.textContent = "Trace not loaded. " + error.message;
    }
    e.target.value = "";
  };

  function show(feedback) {
    const [owner, attempt, done] = dispatchStates[state];
    for (const w of [1, 2]) {
      const box = el("worker-" + w);
      box.classList.toggle("active", owner === w);
      box.querySelector("span").textContent =
        owner === w ? "Working" : expired.has(w) ? "Timed out" : "Idle";
    }
    el("phase").textContent = done ? "Complete" : owner ? "Assigned to " + names[owner]
      : attempt === 3 ? "Retries exhausted" : "Ready";
    el("attempt").textContent = "Attempt " + attempt + " / 3";
    el("feedback").textContent = feedback;
    el("advance").textContent = step === 0 ? "Send A’s late reply →" : "Send B’s reply →";
    el("advance").hidden = step === 2;
  }

  function send(event, worker, ticket, guided = false) {
    const old = state;
    state = next(old, event, worker, ticket);
    if (old !== state && event === 2) expired.add(worker);
    if (old !== state && event === 0) expired.delete(worker);
    history.push([old, event, worker, ticket, state]);
    renderHistory("Interactive run");
    const outcome = state === old ? "Ignored" : "Accepted";
    show(guided ? (step === 1 ? outcome + ". A’s ticket expired. B still owns the job."
      : outcome + ". B’s ticket matches the current attempt.")
      : outcome + " · Worker " + names[worker] + " · " + verbs[event] + " · ticket " + ticket);
  }

  function reset() {
    expired = new Set([1]);
    step = 0;
    history.length = 0;
    state = 0;
    for (const [event, worker, ticket] of [[0,1,0], [2,1,1], [0,2,0]]) {
      const old = state;
      state = next(state, event, worker, ticket);
      history.push([old, event, worker, ticket, state]);
    }
    renderHistory("Demo");
    el("message").reset();
    el("manual").open = false;
    show("Only the worker holding the current ticket can finish.");
  }

  el("advance").onclick = () => {
    step++;
    send(1, step, step, true);
  };
  el("reset").onclick = reset;
  el("empty").onclick = () => {
    step = 2;
    state = 0;
    expired = new Set();
    history.length = 0;
    el("import-status").textContent = "";
    el("source").textContent = "Waiting for the first message";
    el("history").replaceChildren();
    el("alternate").parentElement.hidden = true;
    el("message").reset();
    show("Choose a worker and claim the job with ticket 0.");
  };
  el("message").onsubmit = e => {
    e.preventDefault();
    step = 2;
    send(+el("event").value, +el("worker").value, +el("ticket").value);
  };
  reset();
  el("actions").hidden = false;
})();
