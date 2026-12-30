"""Reduce a changed approval summary to a replayable pair of pure table paths."""

import csv
import io
import json
from contextlib import closing
from pathlib import Path
import sys

from activities import read_csv
from approval_impact import review, scope
from impact import summary
from runtime import Runtime, require, validate

FORMAT = "flow-summary-v1"


def path(graph, target):
    nodes = {n["id"]: n for n in graph}
    chain = []
    node = nodes[target]
    while True:
        chain.append(node)
        if node["activity"] == "csv":
            return chain[::-1]
        require(
            node["activity"] in ("summary", "filter")
            and len(node["after"]) == 1
            and len(chain) < len(graph),
            "Expected a pure table path.",
        )
        node = nodes[node["after"][0]]


def observation(table, key):
    return dict(
        columns=table["columns"],
        units=table.get("units", {}),
        row=next((r for r in table["rows"] if r[: len(key)] == key), None),
    )


def observe(runtime, case, text):
    results = []
    for side in ("approved", "draft"):
        keys, table = summary(runtime, dict(graph=case[side], csv=text), case["node"])
        require(list(keys) == case["groups"], "Grouping changed during replay.")
        results.append(observation(table, case["key"]))
    return results


def replay(runtime, case):
    require(
        case["format"] == FORMAT and len(case["groups"]) == len(case["key"]) > 0,
        "Invalid case.",
    )
    for side in ("approved", "draft"):
        graph = case[side]
        validate(graph)
        require(path(graph, case["node"]) == graph, "Only table steps can be replayed.")
    results = observe(runtime, case, case["csv"])
    require(
        results == case["expected"] and results[0] != results[1],
        "Recorded difference did not reproduce.",
    )
    return results


def witness(runtime, original, draft, report, text):
    for section in report["sections"]:
        target = section["name"]
        if not all(
            any(n["id"] == target and n["activity"] == "summary" for n in graph)
            for graph in (original, draft)
        ):
            continue
        old = path(original, target)
        new = path(draft, target)
        groups, before = summary(runtime, dict(graph=old, csv=text), target)
        other, after = summary(runtime, dict(graph=new, csv=text), target)
        require(
            dict(name=target, **before) == section,
            "The approved summary no longer reproduces on the original input.",
        )
        if groups != other or any(
            before.get("units", {}).get(k) != after.get("units", {}).get(k)
            for k in groups
        ):
            continue
        width = len(groups)
        left = {tuple(r[:width]): r for r in before["rows"]}
        right = {tuple(r[:width]): r for r in after["rows"]}
        # Prefer a changed group present on both sides over additions/removals.
        for group in sorted(left.keys() & right.keys()) + sorted(
            left.keys() ^ right.keys()
        ):
            key = list(group)
            if left.get(group) == right.get(group) and before.get("units") == after.get(
                "units"
            ):
                continue
            return dict(
                format=FORMAT,
                node=target,
                groups=list(groups),
                key=key,
                approved=old,
                draft=new,
                expected=[observation(t, key) for t in (before, after)],
            )
    raise ValueError("No changed summary group with compatible keys to reduce.")


def extract(runtime, draft, target, key, budget=32):
    run, events = runtime.replay(key, probe=lambda state, _: state["graph"])
    require(run["data"]["workspace"]["id"] == draft["id"], "Different workflow.")
    checked = review(runtime, draft, target, run, events)
    require(
        checked.get("comparison", {}).get("different"),
        "Choose a changed, approved report.",
    )
    original = next(
        e["preview"] for e in events if e["op"] == "signal" and e["node"] == target
    )
    old, _ = scope(original, target)
    current, _ = scope(draft["graph"], target)
    report = run["nodes"][old["id"]]["output"]
    common = [s for s in report["sections"] if s["name"] in current["after"]]
    text = run["data"]["csv"]
    case = witness(runtime, original, draft["graph"], dict(sections=common), text)
    table = read_csv(run)
    rows = table["rows"]
    ids = list(range(len(rows)))
    size = max(1, (len(ids) + 1) // 2)
    attempts = 0
    while size and ids and attempts < budget:
        start = 0
        while start < len(ids) and attempts < budget:
            end = min(start + size, len(ids))
            trial = runtime.table_query("omit", [start, end, *ids])
            require(trial == ids[:start] + ids[end:], "Invalid reduction candidate.")
            buf = io.StringIO(newline="")
            writer = csv.writer(buf)
            writer.writerow(table["columns"])
            writer.writerows(rows[i] for i in trial)
            candidate = buf.getvalue()
            attempts += 1
            if (
                len(candidate.encode()) <= 100000
                and observe(runtime, case, candidate) == case["expected"]
            ):
                ids, text = trial, candidate
                start = 0
            else:
                start = end
        size //= 2
    case["csv"] = text
    replay(runtime, case)
    return dict(case=case, original=len(rows), retained=len(ids), attempts=attempts)


if __name__ == "__main__":
    try:
        if len(sys.argv) != 2:
            raise ValueError("Usage: python3 flow/reduce_case.py case.json")
        with closing(Runtime(":memory:")) as runtime:
            expected = replay(runtime, json.loads(Path(sys.argv[1]).read_text()))
            print("Reproduced summary difference", json.dumps(expected))
    except (ValueError, TypeError, KeyError, IndexError, OSError) as exc:
        sys.exit(f"Replay failed: {exc}")
