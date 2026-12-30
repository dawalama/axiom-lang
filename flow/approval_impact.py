"""Compare the report and export settings shown at a recorded approval."""

from activities import checked_csv, report
from runtime import require
from tableops import transform


def scope(graph, target):
    nodes = {n["id"]: n for n in graph}
    gate = nodes.get(target)
    require(
        gate and gate["activity"] == "signal" and len(gate.get("after", [])) == 1,
        "This version has no matching approval step.",
    )
    parent = nodes[gate["after"][0]]
    require(parent["activity"] == "report", "Approval needs one report.")
    exports = {
        n["id"]: n.get("destination", "download")
        for n in graph
        if n["activity"] == "publish" and n.get("when") == [target, "approve"]
    }
    return parent, exports


def draft_report(runtime, graph, parent, csv):
    nodes = {n["id"]: n for n in graph}
    tables = {}

    def table(key):
        if key not in tables:
            spec = nodes[key]
            kind = spec["activity"]
            if kind == "csv":
                tables[key] = checked_csv(runtime, dict(spec, data=dict(csv=csv)))
            else:
                require(kind in ("filter", "summary"), "Expected a table input.")
                tables[key] = transform(
                    runtime, kind, spec["payload"], table(spec["after"][0])
                )
        return tables[key]

    return report(
        dict(payload=parent["payload"], inputs={k: table(k) for k in parent["after"]})
    )


def review(runtime, draft, target, run, events):
    state = run["nodes"].get(target)
    require(state, "No matching approval step in this run.")
    if state["status"] != "done":
        return dict(excluded="No decision")
    signal = next(
        (e for e in events if e["op"] == "signal" and e["node"] == target), None
    )
    require(
        signal and signal["value"] in ("approve", "deny"), "Missing approval evidence."
    )
    if signal["value"] == "deny":
        return dict(excluded="Denied")
    original = signal["preview"]
    old, prior = scope(original, target)
    reviewed = run["nodes"][old["id"]]
    require(reviewed["status"] == "done", "No completed report.")
    before = reviewed["output"]
    require(
        isinstance(before, dict)
        and isinstance(before.get("title"), str)
        and isinstance(before.get("sections"), list)
        and [s["name"] for s in before["sections"]] == old["after"],
        "Incomplete recorded report.",
    )
    current, exports = scope(draft["graph"], target)
    after = draft_report(runtime, draft["graph"], current, run["data"]["csv"])
    left = {s["name"]: s for s in before["sections"]}
    right = {s["name"]: s for s in after["sections"]}
    reasons = []
    if old["id"] != current["id"]:
        reasons.append(f'Report source changed from {old["id"]} to {current["id"]}.')
    if before["title"] != after["title"]:
        reasons.append(f'Title changed from “{before["title"]}” to “{after["title"]}”.')
    if list(left) != list(right):
        reasons.append(
            f'Sections changed from {", ".join(left)} to {", ".join(right)}.'
        )
    for name, section in left.items():
        if name not in right:
            continue
        other = right[name]
        if section["columns"] != other["columns"]:
            reasons.append(f"{name} · Columns changed.")
        if section.get("units", {}) != other.get("units", {}):
            reasons.append(f"{name} · Units changed.")
        rows, updated = section["rows"], other["rows"]
        if len(rows) != len(updated):
            reasons.append(
                f"{name} · Row count changed from {len(rows)} to {len(updated)}."
            )
        for i, (a, b) in enumerate(zip(rows, updated), 1):
            if a != b:
                if section["columns"] == other["columns"]:
                    col = next(j for j, (x, y) in enumerate(zip(a, b)) if x != y)
                    reasons.append(
                        f'{name} · First difference at row {i}, {section["columns"][col]} (“{a[col]}” → “{b[col]}”).'
                    )
                break
    for key in sorted(prior.keys() | exports.keys()):
        if prior.get(key) != exports.get(key):
            reasons.append(
                f'{key} · Export changed from {prior.get(key,"none")} to {exports.get(key,"none")}.'
            )
    if before != after and not reasons:
        reasons.append("The report content changed.")
    summaries = {n["id"] for n in original if n["activity"] == "summary"} & {
        n["id"] for n in draft["graph"] if n["activity"] == "summary"
    }
    reducible = any(left[k] != right[k] for k in summaries & left.keys() & right.keys())
    return dict(
        comparison=dict(different=bool(reasons), reasons=reasons, reducible=reducible)
    )
