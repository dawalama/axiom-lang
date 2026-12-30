"use strict";
const operatorLabels = {
  eq: "Equals",
  ne: "Does not equal",
  contains: "Contains",
  missing: "Does not contain",
  starts: "Starts with",
  ends: "Ends with",
  empty: "Is empty",
  filled: "Is not empty",
  gt: "Greater than",
  gte: "At least",
  lt: "Less than",
  lte: "At most",
};
const typeNames = { text: "Text", number: "Number", date: "Date" };
const calendarLabels = {
  lt: "Before",
  lte: "On or before",
  gt: "After",
  gte: "On or after",
};
function describeStep(n) {
  const p = n.payload;
  if (n.activity === "filter") {
    const rules = p.rules || [{ column: p.column, op: "eq", value: p.equals }];
    const r = rules[0];
    if (rules.length > 1)
      return (
        (p.mode === "any" ? "Any of " : "All of ") +
        rules.length +
        " conditions"
      );
    const label =
      (/^\d{4}-\d{2}-\d{2}$/.test(r.value) && calendarLabels[r.op]) ||
      operatorLabels[r.op];
    return r.column
      ? [r.column, label.toLowerCase(), r.value].join(" ")
      : "Choose a column";
  }
  if (n.activity === "summary")
    return p.groups?.[0] || p.group
      ? "By " + (p.groups || [p.group]).join(" + ")
      : "Choose a column";
  return n.id;
}

function picker(title, choices, current, change) {
  const select = el("select");
  select.setAttribute("aria-label", title);
  fillPicker(select, choices, current);
  select.onchange = () => change(select.value);
  return select;
}
function fillPicker(select, choices, current) {
  select.replaceChildren();
  for (const [key, name] of choices) select.add(new Option(name, key));
  if (!choices.some(([k]) => k === current))
    select.add(
      new Option(
        current ? "Missing · " + current : "Choose a column",
        current || "",
      ),
    );
  select.value = current || "";
}
function field(name, control) {
  const l = el("label", name);
  l.append(control);
  return l;
}
function tableEditor(box, n, candidates) {
  const filtering = n.activity === "filter",
    p = n.payload;
  const model = structuredClone(
    filtering
      ? {
          mode: p.mode || "all",
          rules: p.rules || [{ column: p.column, op: "eq", value: p.equals }],
        }
      : {
          groups: p.groups || [p.group],
          metrics: p.metrics || ["Count", "Total"],
          amount: p.amount || "",
          sort: p.sort || "",
          desc: p.desc || false,
        },
  );
  const controls = el("div", null, "table-settings"),
    preview = el("section", null, "sample");
  preview.setAttribute("aria-live", "polite");
  const input = picker(
    "Input table",
    candidates.map((v) => [v.id, v.id + " · " + kinds[v.activity][0]]),
    n.after[0],
    (id) => {
      parents(n, [id]);
      edit();
      map(false);
      panel();
    },
  );
  box.append(field("Input table", input), controls);
  if (!filtering && flow.version) {
    const compare = button(
      "Compare with saved",
      () => compareImpact(n.id),
      "compare",
    );
    box.append(compare);
  }
  box.append(preview);
  if (!n.after.length) {
    preview.textContent = "Connect an earlier table to configure this step.";
    return;
  }
  let seq = 0,
    timer,
    schema;
  function changed(redraw = true, delay = 0) {
    n.payload = model;
    edit();
    map(false);
    if (redraw) render();
    refresh(delay);
  }
  function refresh(delay, cursor = 0) {
    const request = ++seq;
    clearTimeout(timer);
    preview.textContent = "Updating preview…";
    timer = setTimeout(async () => {
      if (!preview.isConnected) return;
      try {
        const data = await api({ op: "preview", flow, node: n.id, cursor });
        if (request !== seq || !preview.isConnected) return;
        if (!schema) {
          schema = data;
          if (filtering)
            model.rules.forEach((r, i) => {
              r.type ??= data.rule_types[i];
            });
          render();
        }
        const title = el("div", "Preview", "eyebrow");
        preview.replaceChildren(title);
        if (data.problem) {
          preview.append(el("p", data.problem, "danger"));
          return;
        }
        const count = filtering
          ? data.count + " of " + data.total + " rows match"
          : data.count +
            (data.count === 1 ? " group from " : " groups from ") +
            data.total +
            " rows";
        preview.append(el("h3", count));
        if (data.count) preview.append(table(data.sample));
        const page = data.page;
        if (page && (page.more || page.first)) {
          const nav = el("div", null, "heading paging");
          const back = button("Previous", () => refresh(0, page.previous));
          const next = button("Next", () => refresh(0, page.end));
          back.disabled = page.first === 0;
          next.disabled = !page.more;
          nav.append(
            back,
            el("small", page.first + 1 + "–" + page.end + " of " + data.count),
            next,
          );
          preview.append(nav);
        }
      } catch (err) {
        if (request === seq && preview.isConnected)
          preview.replaceChildren(el("p", err.message, "danger"));
      }
    }, delay);
  }
  function render() {
    controls.replaceChildren();
    const columns = schema.columns.map((k) => [k, columnTitle(schema, k)]);
    if (filtering) {
      const mode = el("div", null, "match-mode");
      mode.append(el("strong", "Match"));
      for (const [id, label] of [
        ["all", "All conditions"],
        ["any", "Any condition"],
      ]) {
        const b = button(label, () => {
          model.mode = id;
          changed();
        });
        b.setAttribute("aria-pressed", model.mode === id);
        mode.append(b);
      }
      controls.append(mode);
      model.rules.forEach((rule, i) => {
        const card = el("div", null, "condition"),
          head = el("div", null, "heading");
        head.append(
          el("strong", i ? (model.mode === "all" ? "AND" : "OR") : "Where"),
        );
        function setType(kind) {
          rule.type = kind;
          delete rule.unit;
          rule.value = "";
          if (!library.controls[kind][rule.op].allowed) rule.op = "eq";
          changed();
        }
        const type = picker(
          "Compare as",
          Object.entries(typeNames),
          rule.type,
          setType,
        );
        type.title = "Compare as";
        head.append(type);
        if (model.rules.length > 1)
          head.append(
            button(
              "Remove",
              () => {
                model.rules.splice(i, 1);
                changed();
              },
              "danger",
            ),
          );
        const dates = rule.type === "date";
        const policy = library.controls[rule.type];
        const labels = dates
          ? { ...operatorLabels, ...calendarLabels }
          : operatorLabels;
        const operators = Object.entries(labels).filter(
          ([op]) => policy[op].allowed,
        );
        card.append(
          head,
          picker("Column", columns, rule.column, (v) => {
            rule.column = v;
            setType(schema.profiles[schema.columns.indexOf(v)].kind);
          }),
          picker("Operator", operators, rule.op, (v) => {
            rule.op = v;
            if (!policy[v].value) {
              rule.value = "";
              delete rule.unit;
            }
            changed();
          }),
        );
        const options = policy[rule.op];
        if (options.value) {
          const value = el("input");
          value.setAttribute("aria-label", "Value");
          value.value = rule.value || "";
          value.placeholder =
            rule.type === "number"
              ? "Enter a number"
              : "Choose or type a value";
          if (dates) {
            value.type = "date";
            value.max = "9999-12-31";
            value.min = "0001-01-01";
          } else if (rule.type === "number") value.inputMode = "decimal";
          const list = el("datalist");
          list.id = "values-" + i;
          for (const sample of schema.examples[
            schema.columns.indexOf(rule.column)
          ] || [])
            list.append(new Option(sample, sample));
          value.setAttribute("list", list.id);
          const unit =
            rule.type === "number" &&
            Object.hasOwn(schema.units || {}, rule.column)
              ? schema.units[rule.column]
              : null;
          if (unit) value.placeholder = "Enter a value in " + unit;
          value.oninput = () => {
            if (unit) rule.unit = unit;
            else delete rule.unit;
            rule.value = value.value;
            changed(false, 160);
          };
          card.append(value, list);
        }
        if (options.case_option) {
          const check = el("input");
          check.type = "checkbox";
          check.checked = rule.match !== false;
          check.onchange = () => {
            rule.match = check.checked;
            changed(false);
          };
          const l = el("label", null, "option");
          l.append(check, "Match case");
          card.append(l);
        }
        const profile = schema.profiles[schema.columns.indexOf(rule.column)];
        if (profile?.blanks && rule.type !== "text" && options.value)
          card.append(
            el(
              "small",
              profile.blanks +
                " blank " +
                (profile.blanks === 1 ? "cell is" : "cells are") +
                " excluded.",
            ),
          );
        controls.append(card);
      });
      if (model.rules.length < 8)
        controls.append(
          button(
            "+ Add condition",
            () => {
              model.rules.push({
                column: schema.columns[0],
                type: schema.profiles[0].kind,
                op: "eq",
                value: "",
              });
              changed();
            },
            "plus",
          ),
        );
      return;
    }
    controls.append(el("h3", "Group by"));
    model.groups.forEach((g, i) => {
      const row = el("div", null, "group-field");
      row.append(
        picker(
          "Group by",
          columns.filter(([k]) => k === g || !model.groups.includes(k)),
          g,
          (v) => {
            model.groups[i] = v;
            changed();
          },
        ),
      );
      if (model.groups.length > 1)
        row.append(
          button(
            "Remove",
            () => {
              model.groups.splice(i, 1);
              changed();
            },
            "danger",
          ),
        );
      controls.append(row);
    });
    const next = schema.columns.find((k) => !model.groups.includes(k));
    if (next && model.groups.length < 3)
      controls.append(
        button(
          "+ Add grouping column",
          () => {
            model.groups.push(next);
            changed();
          },
          "plus",
        ),
      );
    const buttons = el("div", null, "measures");
    controls.append(el("h3", "Measures"), buttons);
    for (const metric of library.metrics) {
      const active = model.metrics.includes(metric);
      const b = button(metric, () => {
        model.metrics = active
          ? model.metrics.filter((m) => m !== metric)
          : [...model.metrics, metric];
        if (!model.metrics.includes(model.sort)) model.sort = "";
        changed();
      });
      b.setAttribute("aria-pressed", active);
      b.disabled = active && model.metrics.length === 1;
      buttons.append(b);
    }
    if (model.metrics.some((m) => m !== "Count"))
      controls.append(
        field(
          "Numeric column",
          picker(
            "Numeric column",
            columns.filter(([k]) => schema.numeric.includes(k)),
            model.amount,
            (v) => {
              model.amount = v;
              changed();
            },
          ),
        ),
      );
    if (!schema.numeric.length && model.metrics.some((m) => m !== "Count"))
      controls.append(
        el(
          "p",
          "No complete numeric column. Check for blank or nonnumeric cells, or use Count.",
          "danger",
        ),
      );
    if (model.metrics.includes("Average"))
      controls.append(el("small", "Average rounds to two decimal places."));
    const sort = el("div", null, "group-field");
    sort.append(
      picker(
        "Sort by",
        [["", "Group name"], ...model.metrics.map((m) => [m, m])],
        model.sort,
        (v) => {
          model.sort = v;
          changed();
        },
      ),
      picker(
        "Direction",
        [
          ["asc", "Ascending"],
          ["desc", "Descending"],
        ],
        model.desc ? "desc" : "asc",
        (v) => {
          model.desc = v === "desc";
          changed();
        },
      ),
    );
    controls.append(el("h3", "Sort by"), sort);
  }
  refresh(0);
}

function unitEditor(box, node) {
  const panel = el("div", null, "table-settings");
  box.append(panel);
  const rules = node.payload?.units || [];
  let columns = [],
    request = 0,
    timer;
  function changed() {
    if (rules.length) (node.payload ??= {}).units = rules;
    else if (node.payload) {
      delete node.payload.units;
      if (!Object.keys(node.payload).length) delete node.payload;
    }
    edit();
  }
  function render() {
    panel.replaceChildren();
    if (rules.length)
      panel.append(
        el("h3", "Unit checks"),
        el(
          "p",
          "Every row must carry the exact label, even rows filtered out later. Flow never converts values.",
        ),
      );
    for (const r of rules) {
      const card = el("div", null, "condition");
      for (const [key, title] of [
        ["column", "Value column"],
        ["label", "Unit column"],
      ]) {
        card.append(
          field(
            title,
            picker(title, columns, r[key], (v) => {
              r[key] = v;
              changed();
            }),
          ),
        );
      }
      const expected = el("input");
      expected.value = r.expected;
      expected.placeholder = "e.g. USD";
      expected.maxLength = 32;
      expected.oninput = () => {
        r.expected = expected.value;
        changed();
      };
      card.append(
        field("Expected unit", expected),
        button(
          "Remove check",
          () => {
            rules.splice(rules.indexOf(r), 1);
            changed();
            render();
          },
          "danger",
        ),
      );
      panel.append(card);
    }
    panel.append(
      button(
        "+ Add unit check",
        () => {
          rules.push({ column: "", label: "", expected: "" });
          changed();
          render();
          refresh();
          panel.querySelector(".condition:last-of-type select")?.focus();
        },
        "plus",
      ),
    );
  }
  function refresh() {
    clearTimeout(timer);
    const id = ++request;
    if (!rules.length) return;
    timer = setTimeout(async () => {
      if (!panel.isConnected) return;
      let choices = [];
      try {
        const result = await api({ op: "headers", csv: flow.csv });
        choices = result.columns.map((k) => [k, k]);
      } catch {
        /* Draft inspection reports malformed input. */
      }
      if (id !== request || !panel.isConnected) return;
      columns = choices;
      for (const select of panel.querySelectorAll("select"))
        fillPicker(select, columns, select.value);
    }, 120);
  }
  render();
  refresh();
  return refresh;
}

async function compareImpact(node, approvals = false) {
  const dialog = el("dialog", null, "impact");
  const heading = el("div", null, "heading");
  const close = button("Close", () => dialog.close());
  heading.append(
    el("h2", approvals ? "Approval impact · " + node : "Changes to " + node),
    close,
  );

  const tabs = el("div", null, "impact-tabs");
  const saved = button("Saved CSV", () => load(false));
  const past = button("Past runs", () => load(true));
  if (!approvals) tabs.append(saved, past);
  const content = el("div");
  content.setAttribute("aria-live", "polite");
  dialog.append(heading, tabs, content);
  dialog.onclose = () => dialog.remove();
  document.body.append(dialog);
  dialog.showModal();
  let request = 0;
  const pages = [null];
  async function load(history, page = 0) {
    const ticket = ++request;
    saved.setAttribute("aria-pressed", !history);
    past.setAttribute("aria-pressed", history);
    content.replaceChildren(
      el("p", approvals ? "Checking past approvals…" : "Comparing summaries…"),
    );
    try {
      const data = await api({
        op: approvals
          ? "approval_impact"
          : history
            ? "compare_history"
            : "compare",
        node,
        flow,
        cursor: pages[page],
      });
      if (ticket !== request || !dialog.open) return;
      content.replaceChildren();
      if (!history) {
        content.append(
          el(
            "p",
            "Saved v" +
              data.version +
              " and draft on the saved CSV. " +
              (data.draft_csv_ignored ? "Draft CSV edits are excluded. " : "") +
              "Only this summary and its inputs were evaluated.",
          ),
        );
        renderDifference(content, data, "Saved");
        return;
      }
      if (!data.items.length) {
        content.append(el("p", "No runs for this workflow yet."));
        return;
      }
      const changed = data.items.filter(
        (item) => item.comparison?.different,
      ).length;
      const unavailable = data.items.filter((item) => item.problem).length;
      const excluded = data.items.filter((item) => item.excluded).length;
      content.append(
        el(
          "p",
          approvals
            ? "The draft uses each run’s original CSV. Changed reports or exports need fresh review. Every new run still requires its own approval."
            : "Each draft result uses the original CSV for that run. Expand a run to compare it with the recorded summary. Approvals and exports stay untouched.",
        ),
        el(
          "h3",
          changed +
            " changed · " +
            (data.items.length - changed - unavailable - excluded) +
            " matched · " +
            unavailable +
            " unavailable" +
            (excluded ? " · " + excluded + " without approval" : ""),
        ),
      );
      for (const item of data.items) {
        const row = el("details");
        const title = el("summary");
        const status =
          item.excluded ||
          (item.problem
            ? "Unavailable"
            : item.comparison.different
              ? "Changed"
              : "Matched");
        row.dataset.status = status;
        title.append(
          el("strong", status),
          document.createTextNode(
            " · " +
              (item.version ? "v" + item.version + " · " : "") +
              (item.event ? item.event + " · " : "") +
              item.id.slice(0, 8),
          ),
        );
        row.append(title);
        if (item.excluded)
          row.append(el("p", "No approval was granted in this run."));
        else if (item.problem) row.append(el("p", item.problem, "danger"));
        else if (approvals) {
          if (!item.comparison.different)
            row.append(
              el(
                "p",
                "The draft report and export settings match this approval on this input.",
              ),
            );
          else {
            const list = el("ul");
            for (const reason of item.comparison.reasons)
              list.append(el("li", reason));
            row.append(list);
            if (item.comparison.reducible) reductionControl(row, node, item.id);
          }
        } else renderDifference(row, item.comparison, "Recorded");
        content.append(row);
      }
      if (page || data.next) {
        const nav = el("div", null, "paging");
        const newer = button("Newer", () => load(true, page - 1));
        const older = button("Older", () => {
          pages[page + 1] = data.next;
          load(true, page + 1);
        });
        newer.disabled = !page;
        older.disabled = !data.next;
        nav.append(
          newer,
          el("small", "Page " + (page + 1) + " · Counts on this page"),
          older,
        );
        content.append(nav);
      }
    } catch (error) {
      if (ticket === request)
        content.replaceChildren(el("p", error.message, "danger"));
    }
  }
  await load(approvals);
}

function renderDifference(content, data, label) {
  const { before, after, counts, examples, groups } = data;
  const fields = (t) => t.columns.map((k) => columnTitle(t, k));
  const schemaChange =
    JSON.stringify(fields(before)) !== JSON.stringify(fields(after));
  const total = counts.added + counts.removed + counts.changed;
  content.append(
    el(
      "h3",
      counts.changed +
        " changed · " +
        counts.added +
        " added · " +
        counts.removed +
        " removed",
    ),
    el(
      "p",
      before.count +
        " " +
        label.toLowerCase() +
        " groups → " +
        after.count +
        " draft groups." +
        (data.order_changed ? " The order of matching groups changed." : ""),
    ),
  );
  if (schemaChange)
    content.append(
      el("p", label + " columns · " + fields(before).join(", ")),
      el("p", "Draft columns · " + fields(after).join(", ")),
    );
  if (!data.different)
    content.append(
      el(
        "p",
        "The outputs match for this input. Other inputs may give different results.",
      ),
    );
  const describe = (t, row) =>
    row
      ? Object.entries(row)
          .map(([key, value]) => columnTitle(t, key) + " " + value)
          .join(" · ")
      : "—";
  if (total)
    content.append(
      table({
        columns: [
          ...groups.map((k) => columnTitle(before, k)),
          "Change",
          label,
          "Draft",
        ],
        rows: examples.map((e) => [
          ...e.key,
          e.status,
          describe(before, e.before),
          describe(after, e.after),
        ]),
      }),
    );
  if (total > examples.length)
    content.append(
      el(
        "p",
        "Showing the first " +
          examples.length +
          " of " +
          total +
          " affected groups.",
      ),
    );
}

function reductionControl(row, node, run) {
  const result = el("div");
  result.setAttribute("aria-live", "polite");
  const reduce = button("Reduce example", async () => {
    reduce.disabled = true;
    result.textContent = "Checking smaller inputs…";
    try {
      const data = await api({ op: "reduce_case", node, flow, run });
      const sample = data.case;
      const filename = "flow-" + sample.node + ".json";
      const download = button("Download replay case", () => {
        const link = el("a");
        link.download = filename;
        link.href = URL.createObjectURL(
          new Blob([JSON.stringify(sample, null, 2)], {
            type: "application/json",
          }),
        );
        link.click();
        setTimeout(() => URL.revokeObjectURL(link.href), 1000);
      });
      result.replaceChildren(
        el("h3", sample.node + " · " + sample.key.join(" / ")),
        el(
          "p",
          data.retained +
            " of " +
            data.original +
            " input rows reproduce this group difference. Tested " +
            data.attempts +
            " smaller inputs.",
        ),
        table({
          columns: ["Version", "Group result"],
          rows: sample.expected.map((t, i) => [
            i ? "Draft" : "Approved",
            t.row
              ? t.row
                  .map((v, j) => columnTitle(t, t.columns[j]) + " " + v)
                  .join(" · ")
              : "Group absent",
          ]),
        }),
        el(
          "p",
          "The file contains the retained CSV rows and both table definitions. Keep it private if the data is sensitive.",
        ),
        download,
        el("pre", "python3 flow/reduce_case.py " + filename),
      );
      reduce.remove();
    } catch (error) {
      result.textContent = error.message;
      reduce.disabled = false;
    }
  });
  row.append(reduce, result);
}
