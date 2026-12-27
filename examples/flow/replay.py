"""Recompute a recorded run against the installed rules, with an isolated outbox."""

import json
from contextlib import closing
from itertools import zip_longest

from engine import Engine, SCHEDULER_UPGRADE, TERMINAL, require, validate


def same(left, right):
    # JSON equality must distinguish false from 0 and true from 1.
    return json.dumps(left, sort_keys=True) == json.dumps(right, sort_keys=True)


def check(record, *, allow_initial=False):
    return _replay(record, allow_initial, forecast=False)


def _replay(record, allow_initial, *, forecast):
    require(type(record) is dict, "Expected an exported Flow run")
    events = record.get("events")
    require(type(events) is list and (events or allow_initial), "No events to replay")
    with closing(Engine(":memory:")) as engine:
        result = engine.start(
            record.get("template"), record.get("input"), record.get("nodes")
        )
        require(record.keys() == result.keys(), "Incomplete or unexpected run fields")
        if record["version"] != engine.version:
            require(
                (record["version"], engine.version) == SCHEDULER_UPGRADE,
                "Flow source differs",
            )
            record = dict(record, version=engine.version)
        require(same(record["policy"], result["policy"]), "Template policy differs")
        require(type(record["id"]) is str and record["id"], "Missing run ID")
        for revision, entry in enumerate(events, 1):
            require(
                type(entry) is dict and "command" in entry,
                f"Missing command at event {revision}",
            )
            try:
                result = engine.advance(result["id"], revision - 1, entry["command"])
            except ValueError as exc:
                raise ValueError(f"Event {revision}: {exc}") from exc
            actual = result["events"][-1]
            if not same(entry, actual):
                return dict(
                    status="mismatch",
                    revision=revision,
                    field="event",
                    recorded=entry,
                    replayed=actual,
                )
        # A new database assigns a new run ID. All other fields must match.
        for field, value in result.items():
            if field not in ("events", "id") and not same(record[field], value):
                return dict(
                    status="mismatch",
                    revision=len(events),
                    field=field,
                    recorded=record[field],
                    replayed=value,
                )
        report = dict(
            status="matched", events=len(events), receipts=len(result["outbox"])
        )
        if forecast:
            report["future"] = continuation(engine, result)
        return report


def continuation(engine, state):
    """Follow one scenario in memory, granting each future review."""
    decisions = []
    # One visit per node plus a possible approval and retries for each action.
    limit = (
        len(state["nodes"])
        + len(state["policy"]["sequence"]) * state["policy"]["attempts"]
    )
    while state["status"] not in TERMINAL:
        require(state["revision"] < limit, "Continuation exceeded the workflow bound")
        node = state["nodes"][state["index"]]
        command = "approve" if state["status"] == "Waiting" else "advance"
        state = engine.advance(state["id"], state["revision"], command)
        if node["kind"] == "action":
            event = state["events"][-1]
            decisions.append(
                dict(
                    action=node["id"],
                    command=command,
                    status=event["status"],
                    attempt=event["attempt"],
                    remaining=state["remaining"],
                    approved=state["approved"],
                )
            )
    return dict(decisions=decisions, status=state["status"], receipts=state["outbox"])


def compare(record, nodes):
    """Keep visited nodes fixed, including a waiting action or approved retry."""
    baseline = _replay(record, True, forecast=True)
    require(
        baseline["status"] == "matched",
        "Saved history differs at " + baseline.get("field", "replay"),
    )
    validate(record["input"], nodes, record["policy"])
    for event in record["events"]:
        index = next(
            i for i, n in enumerate(record["nodes"]) if n["id"] == event["node"]
        )
        if index >= len(nodes) or not same(record["nodes"][index], nodes[index]):
            return dict(
                status="changed",
                field="history",
                node=event["node"],
                revision=event["revision"],
            )

    proposed = _replay(dict(record, nodes=nodes), True, forecast=True)
    require(
        proposed["status"] == "matched", "Proposed graph cannot reproduce saved history"
    )
    before, after = baseline["future"], proposed["future"]
    if not same(before, after):
        for old, new in zip_longest(before["decisions"], after["decisions"]):
            if not same(old, new):
                return dict(status="changed", field="decision", before=old, after=new)
        return dict(status="changed", field="outcome", before=before, after=after)
    return dict(baseline, status="compatible")
