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
  for (const [key, name] of choices) select.add(new Option(name, key));
  if (!choices.some(([k]) => k === current))
    select.add(
      new Option(
        current ? "Missing · " + current : "Choose a column",
        current || "",
      ),
    );
  select.value = current || "";
  select.onchange = () => change(select.value);
  return select;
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
  box.append(field("Input table", input), controls, preview);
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
    const columns = schema.columns.map((k) => [k, k]);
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
            if (!policy[v].value) rule.value = "";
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
          value.oninput = () => {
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
